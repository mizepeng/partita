//! 资源管理器右键菜单里的「格律」子菜单，规则与 WPF 版 `Core/DesktopMenuServer.cs` 一致。
//!
//! Windows 按扩展包的清单启动 `--shell-extension` 进程，向资源管理器提供桌面空白处和文件夹上的两个子菜单，点了哪一项就转交给正在运行的格律。
//! 不建窗口、不加载界面；格律在运行时一直留着，之后的菜单可以马上出来。包的注册和注销在 [`register`]。

pub mod check;
pub mod register;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{
	CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject, IBindCtx, IClassFactory, IClassFactory_Impl, IServiceProvider, REGCLS_MULTIPLEUSE,
};
use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl};
use windows::Win32::UI::Shell::{
	ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECF_ISSEPARATOR, ECF_SEPARATORBEFORE, ECS_CHECKED, ECS_DISABLED, ECS_ENABLED, ECS_HIDDEN, ECS_RADIOCHECK, IEnumExplorerCommand, IEnumExplorerCommand_Impl, IExplorerCommand,
	IExplorerCommand_Impl, IFolderView, IShellItem, IShellItemArray, SHStrDupW, SIGDN_FILESYSPATH,
};
use windows::core::{AgileReference, BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PWSTR, Ref, Result, implement};

use crate::desktop::view::{desktop_folders, take};
use crate::launch::{self, Program};
use crate::metrics::log;
use crate::settings::HideTarget;
use crate::single::{self, Order, Task};
use crate::text::{self, Language};
use crate::{autostart, metrics};

/// Windows 启动这个进程时给的参数，和扩展包清单里写的一样。
pub const ARGUMENT: &str = "--shell-extension";

/// 桌面空白处和文件夹上的两个子菜单，和扩展包清单里的 `com:Class` 一样。
pub const DESKTOP: GUID = GUID::from_u128(0x54873389_EF3D_41F1_8659_877D58CE2CBD);
pub const FOLDER: GUID = GUID::from_u128(0x8E0A5C1D_3B7F_4C29_9D61_2F4A7B8C5E13);

/// 文件夹子菜单里两项的规范名称，不登记成 COM 类。
const MAP: GUID = GUID::from_u128(0xEAA4F2F7_65FD_4A14_895C_DF61C5BA0A9F);
const SMART: GUID = GUID::from_u128(0x7E9F5D03_2963_4291_9613_1FE0CF25A081);

/// 启动后至少留这么久，给引起这次启动的那个菜单用，之后隔这么久看一次格律还在不在。
const GRACE: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(5);

/// 菜单要知道的主程序的情况。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
	pub target: HideTarget,
	pub double_click: bool,
	/// 设置里要不要在桌面右键菜单中显示。
	pub shown: bool,
	pub privacy: bool,
	pub language: Language,
}

const TARGETS: [HideTarget; 3] = [HideTarget::All, HideTarget::Icons, HideTarget::Fences];

const VALID: usize = 0x100;
const ENGLISH: usize = 0x80;
const PRIVACY: usize = 0x40;
const SHOWN: usize = 0x20;
const DOUBLE_CLICK: usize = 0x10;

impl Standing {
	/// 压成一个数，放在消息的回答里。
	pub fn encode(self) -> usize {
		let flags = [(self.language == Language::English, ENGLISH), (self.privacy, PRIVACY), (self.shown, SHOWN), (self.double_click, DOUBLE_CLICK)];
		VALID | flags.iter().filter(|f| f.0).map(|f| f.1).sum::<usize>() | TARGETS.iter().position(|t| *t == self.target).expect("都列了")
	}

	pub fn decode(value: usize) -> Option<Self> {
		let on = |flag| value & flag != 0;
		let target = *TARGETS.get(value & 0xF)?;
		on(VALID).then_some(Self { target, double_click: on(DOUBLE_CLICK), shown: on(SHOWN), privacy: on(PRIVACY), language: if on(ENGLISH) { Language::English } else { Language::Chinese } })
	}
}

/// 没有运行着的格律可问时用哪种语言：看配置里写的，没写或者跟随系统就按系统的。
fn own_language() -> Language {
	let read = |home: PathBuf| serde_json::from_str::<serde_json::Value>(std::fs::read_to_string(home.join("settings.json")).ok()?.trim_start_matches('\u{feff}')).ok();
	match single::home().and_then(read).as_ref().and_then(|settings| settings.get("Language")?.as_str()) {
		Some("Chinese") => Language::Chinese,
		Some("English") => Language::English,
		_ => text::system_language(),
	}
}

/// 问正在运行的格律。没在运行，或者一时没回答时是空的。
fn ask() -> Option<Standing> {
	single::running().and_then(single::state).and_then(Standing::decode)
}

/// 这次的菜单按格律当时的语言写。本进程可能一直开着，它换了语言重启后菜单要跟着换。问不到时按本进程启动时定的。
fn speak(standing: Option<Standing>) {
	if let Some(standing) = standing {
		text::set_language(standing.language);
	}
}

/// 点了一项以后做什么。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Deed {
	Nothing,
	Order(Order),
	/// 把选中的文件夹映射成分区，为真时建智能分区。
	Folders(bool),
}

/// 子菜单里的一项。
#[derive(Clone, Debug, PartialEq)]
struct Entry {
	title: String,
	state: i32,
	flags: i32,
	deed: Deed,
	/// 下一级的几项。
	below: Vec<Entry>,
}

impl Entry {
	fn new(title: impl Into<String>, deed: Deed) -> Self {
		Self { title: title.into(), state: ECS_ENABLED.0, flags: ECF_DEFAULT.0, deed, below: Vec::new() }
	}

	fn order(title: impl Into<String>, order: Order) -> Self {
		Self::new(title, Deed::Order(order))
	}

	fn separator() -> Self {
		Self { flags: ECF_ISSEPARATOR.0, ..Self::new("", Deed::Nothing) }
	}

	/// 上面加一条分隔线。
	fn apart(mut self) -> Self {
		self.flags |= ECF_SEPARATORBEFORE.0;
		self
	}
}

/// 桌面子菜单里的各项。
///
/// 新版右键菜单不显示扩展的第二级子菜单，也不认「上面加分隔线」的标记，`flat` 时把「双击桌面隐藏」的三项直接展开，分隔线单独占一项。
fn desktop_entries(standing: Option<Standing>, flat: bool) -> Vec<Entry> {
	let enabled = standing.is_some_and(|s| s.double_click);
	let choices = |name: fn(HideTarget) -> String, enabled: bool| {
		TARGETS.map(|target| {
			// 资源管理器把带单选标记的项一律画成选中，只给当前的一项加。
			let chosen = if standing.is_some_and(|s| s.target == target) { ECS_RADIOCHECK.0 | ECS_CHECKED.0 } else { ECS_ENABLED.0 };
			let order = match target {
				HideTarget::All => Order::HideAll,
				HideTarget::Icons => Order::HideIcons,
				HideTarget::Fences => Order::HideFences,
			};
			Entry { state: chosen | if enabled { ECS_ENABLED.0 } else { ECS_DISABLED.0 }, ..Entry::order(name(target), order) }
		})
	};
	let privacy = Entry { state: if standing.is_some_and(|s| s.privacy) { ECS_CHECKED.0 } else { ECS_ENABLED.0 }, ..Entry::order(text::settings::menu_privacy_mode_label(), Order::Privacy) };
	let settings = Entry::order(text::menu_settings(), Order::Settings);
	let mut all = vec![
		Entry::order(text::tray_new_fence(), Order::NewFence),
		Entry::order(text::tray_new_portal_fence(), Order::NewPortal),
		Entry::order(text::menu_new_smart_zone(), Order::NewSmart),
		Entry::order(text::menu_tidy_up(), Order::Organize),
	];
	if flat {
		all.push(Entry::separator());
		all.extend(choices(text::menu_double_click_choice, enabled));
		all.extend([Entry::separator(), privacy, settings]);
	} else {
		let below = choices(|t| text::hide_target(t).to_owned(), true).into();
		let state = if enabled { ECS_ENABLED.0 } else { ECS_DISABLED.0 };
		all.push(Entry { state, flags: ECF_HASSUBCOMMANDS.0, below, ..Entry::new(text::menu_double_click(), Deed::Nothing) }.apart());
		all.extend([privacy, settings.apart()]);
	}
	all
}

fn folder_entries() -> Vec<Entry> {
	vec![Entry::new(text::map_to_zone(), Deed::Folders(false)), Entry::new(text::menu_smart_from_folder(), Deed::Folders(true))]
}

/// 交给对方的字符串，由对方释放。
fn give(text: &str) -> Result<PWSTR> {
	unsafe { SHStrDupW(&HSTRING::from(text)) }
}

/// 本程序的图标。
fn icon() -> Result<PWSTR> {
	give(&format!("{},0", std::env::current_exe()?.display()))
}

/// 在硬盘上的路径。此电脑、库等虚拟文件夹没有。
fn path_of(item: &IShellItem) -> Option<PathBuf> {
	unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok().map(|path| take(path).into())
}

fn is_desktop(path: &std::path::Path) -> bool {
	let plain = |p: &std::path::Path| p.to_string_lossy().trim_end_matches('\\').to_owned();
	desktop_folders().first().is_some_and(|desktop| text::same(&plain(desktop), &plain(path)))
}

/// 选中项里在硬盘上的文件夹。
fn folders(items: &IShellItemArray) -> Vec<PathBuf> {
	let count = unsafe { items.GetCount() }.unwrap_or(0);
	(0..count).filter_map(|i| unsafe { items.GetItemAt(i) }.ok().and_then(|item| path_of(&item))).filter(|path| path.is_dir()).collect()
}

/// 两个子菜单本身。
#[implement(IExplorerCommand, IObjectWithSite)]
struct Root {
	folder: bool,
	title: &'static str,
	/// 新版 Windows 11 问状态时不给选中项，只能从这里找到文件夹视图，看是不是桌面。
	site: Mutex<Option<AgileReference<IUnknown>>>,
	flat: AtomicBool,
}

impl Root {
	fn new(folder: bool) -> Self {
		speak(ask());
		Self { folder, title: text::product(), site: Mutex::new(None), flat: AtomicBool::new(false) }
	}

	fn site(&self) -> Option<IUnknown> {
		let site = self.site.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
		site.and_then(|site| site.resolve().ok())
	}

	/// 从站点看当前的文件夹是不是桌面。
	fn at_desktop(&self) -> bool {
		static FAILED: AtomicBool = AtomicBool::new(false);
		let folder = self.site().ok_or_else(|| "没有站点".to_owned()).and_then(|site| {
			let find = || unsafe { site.cast::<IServiceProvider>()?.QueryService::<IFolderView>(&IFolderView::IID)?.GetFolder::<IShellItem>() };
			find().map_err(|error| error.to_string())
		});
		match folder {
			Ok(item) => path_of(&item).is_some_and(|path| is_desktop(&path)),
			Err(reason) => {
				// 每次右键都会问，只记一次。
				if !FAILED.swap(true, Ordering::Relaxed) {
					log(format_args!("桌面右键菜单：没有选中项，也没能从站点找到当前的文件夹（{reason}），不显示"));
				}
				false
			}
		}
	}
}

impl IExplorerCommand_Impl for Root_Impl {
	fn GetTitle(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
		give(self.title)
	}

	fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
		icon()
	}

	fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
		Err(E_NOTIMPL.into())
	}

	fn GetCanonicalName(&self) -> Result<GUID> {
		Ok(if self.folder { FOLDER } else { DESKTOP })
	}

	/// 桌面的扩展登记在「文件夹空白处」上，别的文件夹里右键也会来问，这里只放行桌面。
	/// 设置里关掉以后马上藏起来：后台注销扩展包要好几秒，这个进程也可能还在用。格律一时没回答就照常显示。
	fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
		let items = items.as_ref();
		let shown = if self.folder {
			items.is_none_or(|items| !folders(items).is_empty())
		} else {
			self.flat.store(items.is_none(), Ordering::Relaxed);
			let here = match items {
				Some(items) => unsafe { items.GetCount() }.is_ok_and(|count| count == 1) && folders(items).first().is_some_and(|path| is_desktop(path)),
				None => self.at_desktop(),
			};
			here && single::running().is_some() && ask().is_none_or(|standing| standing.shown)
		};
		Ok(if shown { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32)
	}

	fn Invoke(&self, _: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
		Ok(())
	}

	fn GetFlags(&self) -> Result<u32> {
		Ok(ECF_HASSUBCOMMANDS.0 as u32)
	}

	fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
		let standing = ask();
		speak(standing);
		Ok(List::of(if self.folder { folder_entries() } else { desktop_entries(standing, self.flat.load(Ordering::Relaxed)) }))
	}
}

impl IObjectWithSite_Impl for Root_Impl {
	fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
		*self.site.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = site.as_ref().map(AgileReference::new).transpose()?;
		Ok(())
	}

	fn GetSite(&self, wanted: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
		if wanted.is_null() || to.is_null() {
			return Err(E_POINTER.into());
		}
		unsafe { *to = std::ptr::null_mut() };
		unsafe { self.site().ok_or(E_FAIL)?.query(wanted, to) }.ok()
	}
}

/// 子菜单里的一项。
#[implement(IExplorerCommand)]
struct Item(Entry);

impl IExplorerCommand_Impl for Item_Impl {
	fn GetTitle(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
		give(&self.0.title)
	}

	fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
		if matches!(self.0.deed, Deed::Folders(_)) { icon() } else { Err(E_NOTIMPL.into()) }
	}

	fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
		Err(E_NOTIMPL.into())
	}

	fn GetCanonicalName(&self) -> Result<GUID> {
		match self.0.deed {
			Deed::Folders(smart) => Ok(if smart { SMART } else { MAP }),
			_ => Err(E_NOTIMPL.into()),
		}
	}

	fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
		// 新版 Windows 11 问状态时可能不给选中项，照常显示，点的时候再看选中的是不是文件夹。
		let hidden = matches!(self.0.deed, Deed::Folders(_)) && items.as_ref().is_some_and(|items| folders(items).is_empty());
		Ok(if hidden { ECS_HIDDEN.0 } else { self.0.state } as u32)
	}

	fn Invoke(&self, items: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
		match self.0.deed {
			Deed::Nothing => {}
			Deed::Order(order) => {
				if single::running().is_none_or(|window| !single::post(window, order)) {
					log(format_args!("右键菜单「{}」：格律没在运行", self.0.title));
				}
			}
			Deed::Folders(smart) => {
				let folders = items.as_ref().map(folders).unwrap_or_default();
				if folders.is_empty() {
					log(format_args!("文件夹右键菜单「{}」：选中项里没有文件夹", self.0.title));
				} else {
					// 交给格律最多要等几秒，启动它还要经过资源管理器，不能占着资源管理器来调用的线程。
					std::thread::spawn(move || send(smart, folders));
				}
			}
		}
		Ok(())
	}

	fn GetFlags(&self) -> Result<u32> {
		Ok(self.0.flags as u32)
	}

	fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
		if self.0.below.is_empty() { Err(E_NOTIMPL.into()) } else { Ok(List::of(self.0.below.clone())) }
	}
}

/// 把文件夹交给正在运行的格律，没在运行时带着它们启动。
fn send(smart: bool, folders: Vec<PathBuf>) {
	let task = Task::Folders(smart, folders);
	if single::running().is_some_and(|window| single::pass(window, &task)) {
		return;
	}
	let Task::Folders(_, folders) = task else { unreachable!("刚做的") };
	if !crate::desktop::host::on_real_desktop() {
		return log("隔离桌面上不启动格律");
	}
	// 经资源管理器启动，不带上本进程的包身份。
	let result = std::env::current_exe().map_err(Into::into).and_then(|path| {
		let folder = path.parent().map(Into::into).unwrap_or_default();
		launch::start(&Program { path, arguments: arguments(smart, &folders), folder, alone: true })
	});
	if let Err(error) = result {
		log(format_args!("带着文件夹启动格律失败：{error}"));
	}
}

fn arguments(smart: bool, folders: &[PathBuf]) -> String {
	let mut all = vec![if smart { "--smart-folder" } else { "--map-folder" }.to_owned()];
	all.extend(folders.iter().map(|f| autostart::enclosed(&f.to_string_lossy())));
	all.join(" ")
}

#[implement(IEnumExplorerCommand)]
struct List {
	all: Vec<Entry>,
	next: AtomicUsize,
}

impl List {
	fn of(entries: Vec<Entry>) -> IEnumExplorerCommand {
		Self { all: entries, next: AtomicUsize::new(0) }.into()
	}
}

impl IEnumExplorerCommand_Impl for List_Impl {
	fn Next(&self, count: u32, to: *mut Option<IExplorerCommand>, fetched: *mut u32) -> HRESULT {
		if to.is_null() {
			return E_POINTER;
		}
		let start = self.next.fetch_add(count as usize, Ordering::Relaxed).min(self.all.len());
		let given = &self.all[start..(start + count as usize).min(self.all.len())];
		for (i, entry) in given.iter().enumerate() {
			// 对方给的地方没有初始化过，不能当作里面有东西来覆盖。
			unsafe { to.add(i).write(Some(Item(entry.clone()).into())) };
		}
		if !fetched.is_null() {
			unsafe { *fetched = given.len() as u32 };
		}
		if given.len() == count as usize { S_OK } else { S_FALSE }
	}

	fn Skip(&self, count: u32) -> Result<()> {
		self.next.fetch_add(count as usize, Ordering::Relaxed);
		Ok(())
	}

	fn Reset(&self) -> Result<()> {
		self.next.store(0, Ordering::Relaxed);
		Ok(())
	}

	fn Clone(&self) -> Result<IEnumExplorerCommand> {
		Err(E_NOTIMPL.into())
	}
}

/// 资源管理器每次要菜单时来建一个。
#[implement(IClassFactory)]
struct Factory {
	folder: bool,
}

impl IClassFactory_Impl for Factory_Impl {
	fn CreateInstance(&self, outer: Ref<IUnknown>, wanted: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
		if wanted.is_null() || to.is_null() {
			return Err(E_POINTER.into());
		}
		unsafe { *to = std::ptr::null_mut() };
		if outer.is_some() {
			return Err(CLASS_E_NOAGGREGATION.into());
		}
		unsafe { IExplorerCommand::from(Root::new(self.folder)).query(wanted, to) }.ok()
	}

	fn LockServer(&self, _: BOOL) -> Result<()> {
		Ok(())
	}
}

/// 桌面和文件夹的两个类工厂。
fn factories() -> [IClassFactory; 2] {
	[false, true].map(|folder| Factory { folder }.into())
}

/// 这个进程的入口。资源管理器的调用由 COM 的线程处理，不用消息循环。
pub fn serve() -> Result<()> {
	text::set_language(own_language());
	unsafe {
		CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
		let [desktop, folder] = factories();
		let desktop = CoRegisterClassObject(&DESKTOP, &desktop, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE)?;
		let folder = CoRegisterClassObject(&FOLDER, &folder, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE).inspect_err(|error| log(format_args!("登记文件夹右键菜单失败：{error}")));
		log(format_args!("右键菜单的服务已开始，启动用了 {:.0} 毫秒", metrics::process_age() * 1000.0));
		std::thread::sleep(GRACE);
		while single::running().is_some() {
			std::thread::sleep(EVERY);
		}
		CoRevokeClassObject(desktop)?;
		folder.and_then(|folder| CoRevokeClassObject(folder))
	}
}

/// 自动检查用：不登记，把两个类工厂的引用写到标准输出，由检查的那个进程直接来调用，走的跨进程的路和资源管理器一样。
/// 登记以后同一个会话里的资源管理器也会找到这里，会换掉用户正在用的菜单。
pub fn offer() -> Result<()> {
	use std::io::Read;

	text::set_language(own_language());
	unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
	for factory in factories() {
		println!("{}", check::pack(&factory)?);
	}
	let _ = std::io::stdin().lock().read(&mut [0]);
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn standing(target: HideTarget, double_click: bool, privacy: bool) -> Standing {
		Standing { target, double_click, shown: true, privacy, language: Language::Chinese }
	}

	#[test]
	fn the_state_survives_the_trip() {
		for target in TARGETS {
			for bits in 0..16 {
				let on = |bit: u32| bits >> bit & 1 == 1;
				let one = Standing { target, double_click: on(0), shown: on(1), privacy: on(2), language: if on(3) { Language::English } else { Language::Chinese } };
				assert_eq!(Standing::decode(one.encode()), Some(one));
			}
		}
		// 没有回答，或者是看不懂的回答。
		assert_eq!((Standing::decode(0), Standing::decode(0x20), Standing::decode(0x105)), (None, None, None));
	}

	/// 每项的标题、状态和标记，和 WPF 版的一样。
	#[test]
	fn the_desktop_menu_is_the_same() {
		let short = |all: &[Entry]| all.iter().map(|e| (e.title.clone(), e.state, e.flags)).collect::<Vec<_>>();
		let row = |title: &str, state, flags| (title.to_owned(), state, flags);
		let top = [row("新建分区", 0, 0), row("新建文件夹映射分区…", 0, 0), row("新建智能分区…", 0, 0), row("一键整理桌面…", 0, 0)];
		let nested = desktop_entries(Some(standing(HideTarget::Icons, true, true)), false);
		assert_eq!(short(&nested), [&top[..], &[row("双击桌面隐藏", 0, 0x21), row("隐私模式", 8, 0), row("设置…", 0, 0x20)]].concat());
		assert_eq!(short(&nested[4].below), [row("图标和分区", 0, 0), row("只有桌面图标", 0x18, 0), row("只有分区", 0, 0)]);
		let flat = desktop_entries(Some(standing(HideTarget::Fences, false, false)), true);
		let choices = [row("双击桌面隐藏：图标和分区", 1, 0), row("双击桌面隐藏：只有桌面图标", 1, 0), row("双击桌面隐藏：只有分区", 0x19, 0)];
		assert_eq!(short(&flat), [&top[..], &[row("", 0, 8)], &choices, &[row("", 0, 8), row("隐私模式", 0, 0), row("设置…", 0, 0)]].concat());
		// 问不到主程序时双击隐藏是灰的，哪项都不勾。
		let unknown = desktop_entries(None, false);
		assert_eq!((unknown[4].state, short(&unknown[4].below)[0].1, unknown[5].state), (1, 0, 0));
	}

	#[test]
	fn folders_are_quoted_for_the_command_line() {
		assert_eq!(arguments(true, &["D:\\一 个".into(), "E:\\".into()]), "--smart-folder \"D:\\一 个\" \"E:\\\\\"");
	}

	#[test]
	fn the_list_hands_out_everything_once() {
		let list = List::of(folder_entries());
		let next = |count: u32| {
			let mut got = vec![None; count as usize];
			let mut fetched = 9;
			let code = unsafe { list.Next(&mut got, Some(&mut fetched)) };
			(code, fetched, got.iter().filter(|g| g.is_some()).count())
		};
		assert_eq!((next(1), next(1), next(1)), ((S_OK, 1, 1), (S_OK, 1, 1), (S_FALSE, 0, 0)));
		unsafe { list.Reset() }.expect("总能重来");
		assert_eq!(next(5), (S_FALSE, 2, 2));
	}
}
