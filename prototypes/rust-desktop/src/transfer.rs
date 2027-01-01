//! 拖进、拖出文件。真正的移动和复制在子进程里做，见 [`crate::operate`]。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{COLORREF, GlobalFree, HWND, LPARAM, POINT, POINTL, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Shell::{
	BHID_DataObject, CLSID_DragDropHelper, DROPDESCRIPTION, DROPIMAGE_INVALID, DROPIMAGE_NOIMAGE, DROPIMAGETYPE, DSH_ALLOWDROPDESCRIPTIONTEXT, DragQueryFileW, HDROP, IDragSourceHelper2,
	IDropTargetHelper, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDRAGIMAGE, SHCreateDataObject, SHDoDragDrop, SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::{
	DispatchMessageW, KillTimer, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjects, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT, SetTimer, TranslateMessage,
	WM_APP, WindowFromPoint,
};
use windows::core::{Error, HSTRING, Ref, Result, implement, w};

use crate::disk;
use crate::app::{App, Drop, Offer};
use crate::clock;
use crate::forward::Forward;
use crate::metrics::{log, now};
use crate::model::Point;
use crate::text::fold;

/// 从本程序拖出时系统占着消息循环，靠 [`Pacer`] 发的这个消息让界面照常更新。
pub const TICKED: u32 = WM_APP + 8;

/// 以防系统不转交那个消息，另外用这个定时器兜底。定时器最快只有每秒 60 次左右。
pub const TICK: usize = 1;
const TICK_MS: u32 = 10;

/// 发出去的还没有处理。处理完才发下一个，不会积压。
static PENDING: AtomicBool = AtomicBool::new(false);
/// 有动画，每次屏幕刷新都要更新。没有的话隔一会儿看一次就够了。
static EAGER: AtomicBool = AtomicBool::new(false);

/// 拖放时按着 Alt，元数据里没有这个常量。
const MK_ALT: MODIFIERKEYS_FLAGS = MODIFIERKEYS_FLAGS(0x20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
	Move,
	Copy,
	/// 建快捷方式。
	Link,
}

#[derive(Clone, Copy, Default)]
pub struct Keys {
	pub control: bool,
	pub shift: bool,
	pub alt: bool,
}

impl Keys {
	fn of(flags: MODIFIERKEYS_FLAGS) -> Self {
		Self { control: flags.contains(MK_CONTROL), shift: flags.contains(MK_SHIFT), alt: flags.contains(MK_ALT) }
	}

	fn flags(self) -> MODIFIERKEYS_FLAGS {
		let none = MODIFIERKEYS_FLAGS(0);
		(if self.control { MK_CONTROL } else { none }) | (if self.shift { MK_SHIFT } else { none }) | (if self.alt { MK_ALT } else { none })
	}
}

/// 拖着的东西允许怎么放。
#[derive(Clone, Copy)]
pub struct Allowed {
	pub moves: bool,
	pub copies: bool,
	pub links: bool,
}

/// 松手后做什么，和资源管理器一致：同盘移动、不同盘复制，Ctrl 复制、Shift 移动，Alt 或 Ctrl+Shift 建快捷方式。
pub fn choose(keys: Keys, allowed: Allowed, same_volume: bool) -> Option<Action> {
	let can = |action: &Action| match action {
		Action::Move => allowed.moves,
		Action::Copy => allowed.copies,
		Action::Link => allowed.links,
	};
	// 说了要复制或者建快捷方式，对方只许移动时不能擅自移动。
	if keys.alt || (keys.control && keys.shift) {
		return Some(Action::Link).filter(can);
	}
	if keys.control {
		return Some(Action::Copy).filter(can);
	}
	let wanted = if keys.shift || same_volume { Action::Move } else { Action::Copy };
	[wanted, Action::Move, Action::Copy, Action::Link].into_iter().find(can)
}

/// 能放进 `folder` 的那些：已经在里面的不动，文件夹也不能放进自己里面。
pub fn accepted(folder: &Path, sources: &[PathBuf]) -> Vec<PathBuf> {
	let plain = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
	let target = plain(folder);
	let fits = |s: &&PathBuf| {
		let source = plain(s);
		s.is_absolute() && source.parent().is_some_and(|parent| parent != target) && !target.starts_with(&source)
	};
	sources.iter().filter(fits).cloned().collect()
}

pub fn same_volume(folder: &Path, sources: &[PathBuf]) -> bool {
	let volume = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
	sources.iter().all(|s| volume(s) == volume(folder))
}

thread_local! {
	/// 放置目标只在界面线程上被调用。库要求 COM 对象能跨线程共享，所以状态不放在对象里。
	static APP: RefCell<Option<Rc<RefCell<App>>>> = const { RefCell::new(None) };
	/// 正在拖的文件。拖的不是文件时为空，不接受。同一时间只会有一次拖放。
	static PATHS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
	/// 正拖到本程序上面的数据，要转给图标自己的放置目标。
	static DATA: RefCell<Option<IDataObject>> = const { RefCell::new(None) };
	/// 拖到图标上时替它们转达的子进程。
	static FORWARD: RefCell<Option<Forward>> = const { RefCell::new(None) };
	/// 在数据里写过的放置说明，没有写过就没有。
	static DESCRIBED: Cell<Option<DROPIMAGETYPE>> = const { Cell::new(None) };
	/// 让拖动时跟着鼠标的预览图在分区上面也能显示。第一次用到才创建。
	static HELPER: RefCell<Option<IDropTargetHelper>> = const { RefCell::new(None) };
}

/// 窗口的放置目标。系统会在消息循环里、也会在本程序自己拖出文件的过程中调用它。
#[implement(IDropTarget, Agile = false)]
pub struct Target {
	/// 窗口句柄的数值。
	window: isize,
}

/// 拖进来的文件都交给它处理。
pub fn attach(app: &Rc<RefCell<App>>) {
	APP.set(Some(app.clone()));
}

pub fn detach() {
	FORWARD.take();
	HELPER.take();
	APP.take();
}

/// 让这个窗口接受拖进来的文件。
pub fn accept(window: HWND) -> Result<()> {
	let target: IDropTarget = Target { window: window.0 as isize }.into();
	unsafe { RegisterDragDrop(window, &target) }
}

/// 窗口关掉之前不再接受。没有接受过的不受影响。
pub fn refuse(window: HWND) {
	let _ = unsafe { RevokeDragDrop(window) };
}

fn helper() -> Option<IDropTargetHelper> {
	let known = HELPER.with_borrow(Clone::clone);
	known.or_else(|| {
		let created: IDropTargetHelper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok()?;
		HELPER.set(Some(created.clone()));
		Some(created)
	})
}

/// 问是在拖动的哪个时候。
#[derive(Clone, Copy, PartialEq)]
enum Stage {
	Enter,
	Over,
	/// 正要松手。
	Drop,
}

/// 松手会怎样。
enum Plan {
	/// 停在图标上，由它自己处理。
	Icon(DROPEFFECT),
	Own(Drop),
	Nothing,
}

impl Plan {
	fn effect(&self) -> DROPEFFECT {
		match self {
			Self::Icon(effect) => *effect,
			Self::Own(drop) => match drop.action {
				Action::Move => DROPEFFECT_MOVE,
				Action::Copy => DROPEFFECT_COPY,
				Action::Link => DROPEFFECT_LINK,
			},
			Self::Nothing => DROPEFFECT_NONE,
		}
	}
}

/// 借用界面做一件事。它正忙着就不做。
fn with_app<T>(act: impl FnOnce(&mut App) -> T) -> Option<T> {
	let shared = APP.with_borrow(Clone::clone)?;
	let mut app = shared.try_borrow_mut().ok()?;
	Some(act(&mut app))
}

/// 马上收拾好：存下配置，把桌面还给系统。正忙着没法收拾时返回假。
pub fn leave() -> bool {
	with_app(App::leave).is_some()
}

/// 按屏幕刷新的节拍叫醒界面，扔掉就停。
///
/// 界面自己在消息里等下一次刷新的话，鼠标和键盘的消息就一直轮不到。
struct Pacer(Arc<AtomicBool>);

impl Pacer {
	fn start(window: HWND) -> Self {
		let stopped = Arc::new(AtomicBool::new(false));
		let (window, stop) = (window.0 as isize, stopped.clone());
		PENDING.store(false, Ordering::Release);
		std::thread::spawn(move || {
			let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
			let mut last = 0.0;
			while !stop.load(Ordering::Relaxed) {
				clock::wait();
				let due = EAGER.load(Ordering::Relaxed) || now() - last >= f64::from(TICK_MS) / 1000.0;
				if due && !PENDING.swap(true, Ordering::AcqRel) {
					last = now();
					if unsafe { PostMessageW(Some(HWND(window as *mut _)), TICKED, WPARAM(0), LPARAM(0)) }.is_err() {
						PENDING.store(false, Ordering::Release);
					}
				}
			}
		});
		Self(stopped)
	}
}

impl std::ops::Drop for Pacer {
	fn drop(&mut self) {
		self.0.store(true, Ordering::Relaxed);
	}
}

/// 系统占着消息循环的时候，界面在这里更新。
pub fn tick() {
	LAST.set(now());
	PENDING.store(false, Ordering::Release);
	match with_app(|app| (app.tick(), app.animating())) {
		Some((done, moving)) => {
			EAGER.store(moving, Ordering::Relaxed);
			if let Err(error) = done {
				log(format_args!("拖动时更新界面失败：{error}"));
			}
		}
		None => EAGER.store(false, Ordering::Relaxed),
	}
}

/// 兜底的定时器响了。
pub fn timed() {
	if now() - LAST.get() > 2.0 * f64::from(TICK_MS) / 1000.0 {
		tick();
	}
}

/// 不用了的子进程放它走。返回下次什么时候再看。
pub fn tend() -> Option<f64> {
	FORWARD.with_borrow_mut(|forward| {
		let due = forward.as_ref()?.expires()?;
		if now() < due {
			return Some(due);
		}
		*forward = None;
		None
	})
}

impl Target {
	fn window(&self) -> HWND {
		HWND(self.window as *mut _)
	}

	/// 放在这个位置会做什么，并更新高亮。
	fn plan(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, allowed: DROPEFFECT, stage: Stage) -> Plan {
		let (window, point) = (self.window(), Point { x: at.x, y: at.y });
		// 界面正忙时这一次不处理，鼠标一动又会再问。
		let Some((own, icon)) = with_app(|app| {
			if stage != Stage::Drop {
				app.carry_over(Some((window, point)));
			}
			if stage == Stage::Over {
				app.linger_on_tab(window, point);
			}
			let allowed = Allowed { moves: allowed.contains(DROPEFFECT_MOVE), copies: allowed.contains(DROPEFFECT_COPY), links: allowed.contains(DROPEFFECT_LINK) };
			PATHS.with_borrow(|paths| {
				let own = app.plan_drop(window, point, Offer { keys: Keys::of(keys), allowed }, paths);
				let icon = app.icon_for_drop(window, point, own.is_some(), paths);
				// 磁盘图标不接收拖放，也不能当成放进它所在的分区。拖着磁盘图标时别的图标也不接收。
				if icon.as_deref().is_some_and(is_disk) { (None, None) } else { (own, icon.filter(|_| !paths.iter().any(|p| is_disk(p)))) }
			})
		}) else {
			return Plan::Nothing;
		};
		// 调用别的进程的时候，它可能反过来读本程序拖着的数据，不能占着界面。
		let accepted = icon.as_deref().and_then(|icon| forward(icon, keys, at, allowed, stage == Stage::Drop));
		if icon.is_none() {
			FORWARD.with_borrow_mut(|forward| forward.as_mut().map(Forward::leave));
		}
		let plan = accepted.map(Plan::Icon).or(own.map(Plan::Own)).unwrap_or(Plan::Nothing);
		match &plan {
			// 图标自己会写放到它上面会怎样，离开时又擦掉。
			Plan::Icon(_) => DESCRIBED.set(None),
			Plan::Own(drop) => describe(if drop.quiet() { DROPIMAGE_NOIMAGE } else { DROPIMAGE_INVALID }),
			Plan::Nothing => {}
		}
		if stage == Stage::Over && matches!(&plan, Plan::Own(drop) if drop.inserts()) {
			with_app(|app| app.scroll_at_edge(window, point));
		}
		let updated = with_app(|app| {
			let (target, icon) = match &plan {
				Plan::Icon(_) => (app.edge(window, point, true), icon),
				Plan::Own(drop) => (drop.target, None),
				Plan::Nothing => (app.edge(window, point, false), None),
			};
			app.aim_at(icon).and_then(|()| app.highlight(target))
		});
		if let Some(Err(error)) = updated {
			log(format_args!("更新放置高亮失败：{error}"));
		}
		plan
	}

	/// 拖动离开了，或者放下了。
	fn finish(&self) {
		PATHS.take();
		DATA.take();
		DESCRIBED.set(None);
		FORWARD.with_borrow_mut(|forward| forward.as_mut().map(Forward::leave));
		with_app(|app| {
			app.carry_over(None);
			_ = app.aim_at(None).and_then(|()| app.highlight(None));
		});
	}
}

/// 问图标愿不愿意接收。第一次用到时才启动子进程，它还没回答就当作不愿意，拖动期间系统会不停地再问。
fn forward(icon: &Path, keys: MODIFIERKEYS_FLAGS, at: &POINTL, allowed: DROPEFFECT, wait: bool) -> Option<DROPEFFECT> {
	let data = DATA.with_borrow(Clone::clone)?;
	let mut forward = FORWARD.take().unwrap_or_else(Forward::start);
	let accepted = forward.over(icon, &data, keys, at, allowed, wait);
	FORWARD.set(Some(forward));
	accepted
}

/// 在数据里写明放置说明用哪种图标。分区里调整次序、在桌面上挪图标都不动文件，不写的话系统会在鼠标处画一个移动的箭头。
///
/// 拖来的数据不一定接受写入，那样就照旧显示系统默认的样子。
fn describe(image: DROPIMAGETYPE) {
	if DESCRIBED.replace(Some(image)) == Some(image) {
		return;
	}
	let Some(data) = DATA.with_borrow(Clone::clone) else {
		return;
	};
	unsafe {
		let format = FORMATETC {
			cfFormat: RegisterClipboardFormatW(w!("DropDescription")) as u16,
			ptd: std::ptr::null_mut(),
			dwAspect: DVASPECT_CONTENT.0,
			lindex: -1,
			tymed: TYMED_HGLOBAL.0 as u32,
		};
		let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, size_of::<DROPDESCRIPTION>()) else {
			return;
		};
		GlobalLock(memory).cast::<DROPDESCRIPTION>().write_unaligned(DROPDESCRIPTION { r#type: image, ..Default::default() });
		let _ = GlobalUnlock(memory);
		let mut medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
		medium.u.hGlobal = memory;
		// 写成以后内存归数据对象所有。
		if data.SetData(&format, &medium, true).is_err() {
			let _ = GlobalFree(Some(memory));
		}
	}
}

/// 在临时文件夹里。压缩软件拖出来的解压在那里，拖放一结束就删掉。
fn temporary(paths: &[PathBuf]) -> bool {
	let temporary = PathBuf::from(fold(&std::env::temp_dir().to_string_lossy()));
	paths.iter().any(|p| Path::new(&fold(&p.to_string_lossy())).starts_with(&temporary))
}

/// 等一件文件操作做完再返回，中间界面照常更新。
fn wait_for(window: HWND, number: u64) {
	let _pacer = Pacer::start(window);
	while with_app(|app| app.busy_with(number)) == Some(true) {
		unsafe {
			MsgWaitForMultipleObjectsEx(None, 10 * TICK_MS, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
			let mut message = MSG::default();
			while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
				let _ = TranslateMessage(&message);
				DispatchMessageW(&message);
			}
		}
	}
}

impl IDropTarget_Impl for Target_Impl {
	fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, result: *mut DROPEFFECT) -> Result<()> {
		PATHS.set(data.as_ref().map(dropped_items).unwrap_or_default());
		DATA.set(data.as_ref().cloned());
		DESCRIBED.set(None);
		FORWARD.with_borrow_mut(|forward| forward.as_mut().map(Forward::leave));
		let shown = self.plan(keys, at, unsafe { *result }, Stage::Enter).effect();
		unsafe { *result = shown };
		if let Some(helper) = helper() {
			let _ = unsafe { helper.DragEnter(self.window(), data.as_ref(), &POINT { x: at.x, y: at.y }, shown) };
		}
		Ok(())
	}

	fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, result: *mut DROPEFFECT) -> Result<()> {
		let shown = self.plan(keys, at, unsafe { *result }, Stage::Over).effect();
		unsafe { *result = shown };
		if let Some(helper) = helper() {
			let _ = unsafe { helper.DragOver(&POINT { x: at.x, y: at.y }, shown) };
		}
		Ok(())
	}

	fn DragLeave(&self) -> Result<()> {
		self.finish();
		if let Some(helper) = helper() {
			let _ = unsafe { helper.DragLeave() };
		}
		Ok(())
	}

	fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, result: *mut DROPEFFECT) -> Result<()> {
		// 有的压缩软件拖动期间只给一个空的占位文件夹，松手后解压好了才换成真的，要重新读一遍。
		PATHS.set(data.as_ref().map(dropped_items).unwrap_or_default());
		DATA.set(data.as_ref().cloned());
		let allowed = unsafe { *result };
		let plan = self.plan(keys, at, allowed, Stage::Drop);
		let mut done = plan.effect();
		if let (Plan::Icon(_), Some(data)) = (&plan, data.as_ref())
			&& let Some(mut forward) = FORWARD.take()
		{
			done = forward.finish(data, keys, at, allowed);
			FORWARD.set(Some(forward));
		}
		if let Some(helper) = helper() {
			let _ = unsafe { helper.Drop(data.as_ref(), &POINT { x: at.x, y: at.y }, done) };
		}
		self.finish();
		let point = Point { x: at.x, y: at.y };
		match plan {
			// 它做了什么原样告诉来源。
			Plan::Icon(_) => {
				unsafe { *result = done };
				if done != DROPEFFECT_NONE {
					with_app(|app| app.ripple(self.window(), point));
				}
			}
			// 文件由本程序移动。告诉来源「移动」的话，它可能会再删一次原文件，所以返回「没有放」。
			Plan::Own(drop) => {
				unsafe { *result = if done == DROPEFFECT_MOVE { DROPEFFECT_NONE } else { done } };
				let brief = temporary(drop.files());
				if let Some(Some(number)) = with_app(|app| app.finish_drop(self.window(), point, drop))
					&& brief
				{
					wait_for(self.window(), number);
				}
			}
			Plan::Nothing => unsafe { *result = DROPEFFECT_NONE },
		}
		Ok(())
	}
}

/// 正在拖的东西。从本程序的桌面图标拖出来的可能有系统图标，它们没有文件路径，用自己记着的。
fn dropped_items(data: &IDataObject) -> Vec<PathBuf> {
	let own = APP.with_borrow(Clone::clone).and_then(|app| app.try_borrow().ok().and_then(|app| app.carried()));
	own.unwrap_or_else(|| dropped_files(data))
}

/// 数据里的文件路径。邮件附件、压缩包里的内容没有路径，读出来是空的。
pub fn dropped_files(data: &IDataObject) -> Vec<PathBuf> {
	let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
	unsafe {
		let Ok(mut medium) = data.GetData(&format) else {
			return Vec::new();
		};
		let files = HDROP(medium.u.hGlobal.0);
		let paths = (0..DragQueryFileW(files, u32::MAX, None))
			.map(|i| {
				let mut text = vec![0; DragQueryFileW(files, i, None) as usize + 1];
				let length = DragQueryFileW(files, i, Some(&mut text)) as usize;
				PathBuf::from(HSTRING::from_wide(&text[..length]).to_os_string())
			})
			.collect();
		ReleaseStgMedium(&mut medium);
		paths
	}
}

/// 一组文件的 Shell 对象，右键菜单和拖放都从它来。
pub fn items(paths: &[PathBuf]) -> Result<IShellItemArray> {
	let mut lists = Vec::new();
	let mut parsed = Ok(());
	for path in paths {
		let mut list = std::ptr::null_mut();
		parsed = unsafe { SHParseDisplayName(&HSTRING::from(path.as_path()), None, &mut list, 0, None) };
		if parsed.is_err() {
			break;
		}
		lists.push(list.cast_const());
	}
	let result = parsed.and_then(|()| unsafe { SHCreateShellItemArrayFromIDLists(&lists) });
	for list in lists {
		unsafe { CoTaskMemFree(Some(list.cast())) };
	}
	result
}

fn is_disk(path: &Path) -> bool {
	disk::letter(&path.to_string_lossy()).is_some()
}

pub fn data_object(paths: &[PathBuf]) -> Result<IDataObject> {
	if paths.iter().any(|p| is_disk(p)) {
		return layout_only();
	}
	unsafe { items(paths)?.BindToHandler(None, &BHID_DataObject) }
}

/// 只在本程序里换位置时拖着的数据：一个记号，没有文件，别的程序放不了。拖的是哪些由本程序自己记着。
fn layout_only() -> Result<IDataObject> {
	unsafe {
		let data: IDataObject = SHCreateDataObject(None, None, None)?;
		let format = FORMATETC { cfFormat: RegisterClipboardFormatW(w!("Partita.DesktopLayout")) as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
		let memory = GlobalAlloc(GMEM_MOVEABLE, 1)?;
		GlobalLock(memory).cast::<u8>().write(1);
		let _ = GlobalUnlock(memory);
		let mut medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
		medium.u.hGlobal = memory;
		data.SetData(&format, &medium, true).inspect_err(|_| _ = GlobalFree(Some(memory)))?;
		Ok(data)
	}
}

/// 拖着走的样子。
pub struct Preview {
	/// 预乘透明度，每个四字节，从上往下排。
	pub pixels: Vec<u8>,
	pub width: i32,
	pub height: i32,
	/// 鼠标在画面里的位置。
	pub grip: Point,
}

impl Preview {
	fn bitmap(&self) -> Result<HBITMAP> {
		let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: self.width, biHeight: -self.height, biPlanes: 1, biBitCount: 32, ..Default::default() };
		let mut bits = std::ptr::null_mut();
		unsafe {
			let bitmap = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
			std::ptr::copy_nonoverlapping(self.pixels.as_ptr(), bits.cast(), self.pixels.len());
			Ok(bitmap)
		}
	}

	/// 放进数据里，拖动时由系统画出来。
	fn attach(&self, data: &IDataObject) -> Result<()> {
		unsafe {
			let helper: IDragSourceHelper2 = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
			// 允许对方在下面写说明，比如「移动到 文档」。
			helper.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32)?;
			let bitmap = self.bitmap()?;
			let image = SHDRAGIMAGE { sizeDragImage: SIZE { cx: self.width, cy: self.height }, ptOffset: POINT { x: self.grip.x, y: self.grip.y }, hbmpDragImage: bitmap, crColorKey: COLORREF(u32::MAX) };
			// 成功以后位图归系统所有。
			helper.InitializeFromBitmap(&image, data).inspect_err(|_| _ = DeleteObject(bitmap.into()))
		}
	}
}

/// 从窗口拖出文件，直到松手才返回。没有预览图时用系统默认的。
///
/// 不看返回的结果：对方要移动的话由它自己移动，这里不删除任何文件。
pub fn drag_out(window: HWND, paths: &[PathBuf], preview: Option<&Preview>) -> Result<()> {
	let data = data_object(paths)?;
	if let Some(Err(error)) = preview.map(|p| p.attach(&data)) {
		log(format_args!("放不进拖动的预览图：{error}"));
	}
	unsafe {
		let _pacer = Pacer::start(window);
		let timer = SetTimer(Some(window), TICK, TICK_MS, None);
		if timer == 0 {
			log(format_args!("拖动期间界面不会更新：{}", Error::from_thread()));
		}
		let allowed = if paths.iter().any(|p| is_disk(p)) { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK };
		let result = SHDoDragDrop(Some(window), &data, None, allowed);
		let _ = KillTimer(Some(window), TICK);
		result.map(|_| ())
	}
}

/// 自动测试用的一次拖放。
#[derive(Clone, Default)]
pub struct Rehearsal {
	pub paths: Vec<PathBuf>,
	pub at: Point,
	pub keys: Keys,
	/// 停多少秒再松手，中间和系统一样不停地问。
	pub hold: f64,
	/// 为假时停在上面不松手，也不离开。
	pub release: bool,
	/// 不松手就走了，和按 Esc 取消一样。
	pub leave: bool,
}

thread_local! {
	/// 上次更新界面的时刻。
	static LAST: Cell<f64> = const { Cell::new(0.0) };
	/// 自动测试用：最近一次模拟拖放停在上面时显示什么、松手后告诉来源什么。
	pub static SHOWN: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

/// 自动测试用：转达的子进程还在。
pub fn forwarding() -> bool {
	FORWARD.with_borrow(Option::is_some)
}

/// 自动测试用：数据里现在写着哪种放置说明。
pub fn described() -> Option<i32> {
	DESCRIBED.get().map(|d| d.0)
}

/// 自动测试用：不经过鼠标，直接按系统的顺序调用放置目标。
///
/// 分区展开以后换到盖着应用的窗口里，系统会让原来的窗口离开、再进新的，这里照着做。
pub fn simulate(window: HWND, rehearsal: &Rehearsal) -> Result<()> {
	let under = || {
		let found = unsafe { WindowFromPoint(POINT { x: rehearsal.at.x, y: rehearsal.at.y }) };
		if with_app(|app| app.owns(found)) == Some(true) { found } else { window }
	};
	let mut over = under();
	let mut target: IDropTarget = Target { window: over.0 as isize }.into();
	let data = data_object(&rehearsal.paths)?;
	let (keys, at) = (rehearsal.keys.flags(), POINTL { x: rehearsal.at.x, y: rehearsal.at.y });
	let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
	let mut effect = allowed;
	let _pacer = Pacer::start(window);
	unsafe {
		target.DragEnter(&data, keys, at, &mut effect)?;
		let end = now() + rehearsal.hold;
		loop {
			let next = under();
			if next != over {
				target.DragLeave()?;
				(over, target) = (next, Target { window: next.0 as isize }.into());
				effect = allowed;
				target.DragEnter(&data, keys, at, &mut effect)?;
			}
			effect = allowed;
			target.DragOver(keys, at, &mut effect)?;
			if now() >= end {
				break;
			}
			let again = now() + f64::from(TICK_MS) / 1000.0;
			while now() < again {
				MsgWaitForMultipleObjects(None, false, 1, QS_ALLINPUT);
				let mut message = MSG::default();
				// 真的拖放时别的消息由系统处理，这里只管更新界面的。
				while PeekMessageW(&mut message, None, TICKED, TICKED, PM_REMOVE).as_bool() {
					DispatchMessageW(&message);
				}
			}
		}
		let shown = effect;
		if rehearsal.release {
			effect = allowed;
			target.Drop(&data, keys, at, &mut effect)?;
		} else if rehearsal.leave {
			target.DragLeave()?;
		}
		SHOWN.set((shown.0, if rehearsal.release { effect.0 } else { 0 }));
		log(format_args!("模拟拖放：悬停时显示 {}，松手后告诉来源 {}（0 没有放，1 复制，2 移动，4 建快捷方式）", shown.0, SHOWN.get().1));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	const NONE: Keys = Keys { control: false, shift: false, alt: false };
	const ALL: Allowed = Allowed { moves: true, copies: true, links: true };

	#[test]
	fn default_action_follows_the_volume() {
		assert_eq!(choose(NONE, ALL, true), Some(Action::Move));
		assert_eq!(choose(NONE, ALL, false), Some(Action::Copy));
		assert_eq!(choose(Keys { control: true, ..NONE }, ALL, true), Some(Action::Copy));
		assert_eq!(choose(Keys { shift: true, ..NONE }, ALL, false), Some(Action::Move));
	}

	#[test]
	fn alt_or_both_keys_make_a_shortcut() {
		for keys in [Keys { alt: true, ..NONE }, Keys { control: true, shift: true, alt: false }] {
			assert_eq!(choose(keys, ALL, true), Some(Action::Link));
			assert_eq!(choose(keys, Allowed { links: false, ..ALL }, true), None);
		}
	}

	#[test]
	fn keys_survive_the_flags() {
		for bits in 0..8 {
			let keys = Keys { control: bits & 1 != 0, shift: bits & 2 != 0, alt: bits & 4 != 0 };
			let back = Keys::of(keys.flags());
			assert_eq!((back.control, back.shift, back.alt), (keys.control, keys.shift, keys.alt));
		}
	}

	#[test]
	fn only_files_in_the_temporary_folder_are_urgent() {
		let inside = std::env::temp_dir().join("解压").join("文件.txt");
		assert!(temporary(&[PathBuf::from("C:\\别处\\文件.txt"), inside]));
		assert!(!temporary(&[PathBuf::from("C:\\别处\\文件.txt")]));
	}

	#[test]
	fn the_source_can_refuse_an_action() {
		assert_eq!(choose(NONE, Allowed { moves: false, ..ALL }, true), Some(Action::Copy));
		assert_eq!(choose(NONE, Allowed { copies: false, ..ALL }, false), Some(Action::Move));
		assert_eq!(choose(NONE, Allowed { moves: false, copies: false, links: true }, false), Some(Action::Link));
		// 按着 Ctrl 要复制，不能变成移动。
		assert_eq!(choose(Keys { control: true, ..NONE }, Allowed { copies: false, ..ALL }, true), None);
		assert_eq!(choose(NONE, Allowed { moves: false, copies: false, links: false }, true), None);
	}

	#[test]
	fn files_already_there_are_left_alone() {
		let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
		let folder = Path::new("C:\\A\\B");
		assert_eq!(accepted(folder, &paths(&["c:\\a\\b\\x.txt", "C:\\A\\y.txt"])), paths(&["C:\\A\\y.txt"]));
		// 文件夹不能放进自己，也不能放进自己的下级。名称只是开头相同的不算。
		assert_eq!(accepted(folder, &paths(&["C:\\A", "C:\\A\\B", "C:\\A\\Bc"])), paths(&["C:\\A\\Bc"]));
	}

	#[test]
	fn volumes_ignore_case() {
		assert!(same_volume(Path::new("c:\\a"), &[PathBuf::from("C:\\b")]));
		assert!(!same_volume(Path::new("C:\\a"), &[PathBuf::from("C:\\b"), PathBuf::from("D:\\b")]));
		assert!(!same_volume(Path::new("\\\\server\\one"), &[PathBuf::from("\\\\server\\two\\b")]));
	}
}
