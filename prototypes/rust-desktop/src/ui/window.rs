//! 一个进程一个的窗口：把鼠标、键盘和输入法的消息交给 [`layout`](super::layout) 排好的控件。

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1Device};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice2, IDCompositionClip, IDCompositionDesktopDevice, IDCompositionTarget, IDCompositionVisual2};
use windows::Win32::Graphics::Dwm::{
	DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_ENABLED, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
	DWMWA_WINDOW_CORNER_PREFERENCE, DWMWINDOWATTRIBUTE, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow, ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{INFINITE, RegisterWaitForSingleObject, SetEvent, UnregisterWaitEx, WT_EXECUTEINWAITTHREAD, WT_EXECUTEONLYONCE};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::Ime::{CFS_POINT, COMPOSITIONFORM, HIMC, IACE_DEFAULT, ImmAssociateContext, ImmAssociateContextEx, ImmGetContext, ImmReleaseContext, ImmSetCompositionFontW, ImmSetCompositionWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HSTRING, Interface, PCWSTR, Result, w};

use super::backdrop::{Backdrop, Fill, Shown};
use super::coat::{BAR as COAT_BAR, Coat};
use super::edit::{Editor, Go};
use super::layout::{Layout, Measure, Placed, Scrolled, Shape, lay, natural, slid, stepped};
use super::paint::{Attention, Canvas, boxes, field_room, field_size, field_words, secret};
use super::theme::Palette;
use super::{Align, Area, Field, Node, Phase, Picture, Role, Sort, Touch, Words};
use crate::clock::pretend_old;
use crate::gpu::{DeviceOptions, Removal, create_device};
use crate::hotkey::Hotkey;
use crate::metrics::{log, now};
use crate::model::Rect;
use crate::reader;

/// 一个窗口的状态和界面。
pub trait App: Sized + 'static {
	/// 按现在的状态搭出整个窗口。
	fn view(&self) -> Node<Self>;

	fn title(&self) -> String;

	/// 别的线程用 [`Poster`] 交来一件事。
	fn heard(&mut self, _what: Box<dyn Any + Send>) {}

	/// 自动检查问的结果。
	fn probed(&mut self, _answer: String) {}

	/// 用户要关窗口，返回假就不关。
	fn closing(&mut self) -> bool {
		true
	}

	/// 按了控件都不要的键，返回有没有用上。
	fn key(&mut self, _stroke: Stroke) -> bool {
		false
	}

	/// 过几秒叫一次 [`Self::tick`]。
	fn due(&self) -> Option<f64> {
		None
	}

	fn tick(&mut self) {}

	/// 画面一直在动，每次刷新都要重画。
	fn moving(&self) -> bool {
		false
	}

	/// 一直在动的时候，这次刷新要不要重画。
	fn fresh(&mut self) -> Fresh {
		Fresh::Draw
	}

	/// 切回这个窗口，或者刚打开。
	fn activated(&mut self) {}

	/// 切到了别的窗口。
	fn deactivated(&mut self) {}

	/// 控件处理以前先看一眼按键，返回真就不再往下送。
	fn intercept(&mut self, _stroke: Stroke) -> bool {
		false
	}

	/// 开始或者结束录入快捷键。
	fn recording(&mut self, _on: bool) {}

	/// 真的鼠标在窗口里动了。
	fn hovered(&mut self) {}

	/// 焦点到了叫这个名字的控件上。返回真就重新搭界面。
	fn focused(&mut self, _name: &str) -> bool {
		false
	}

	/// 屏幕阅读器选中了叫这个名字的一项，焦点不在它上面。返回真就重新搭界面。
	fn selected(&mut self, _name: &str) -> bool {
		false
	}

	/// 主要的滚动区里，圈起来给用户看的控件叫什么。
	fn ringed(&self) -> Option<&str> {
		None
	}

	fn palette(&self) -> Palette {
		Palette::read()
	}

	/// 滚轮。返回真就不再滚界面里的滚动区。
	fn wheel(&mut self, _turn: &Turn) -> bool {
		false
	}

	/// 显卡设备丢了，换了一个新的。界面会自己重画，自己拿着设备的东西要重新来。
	fn renewed(&mut self) {}

	/// 在自己处理鼠标的控件上按了右键。
	fn menu(&mut self, _at: (f32, f32)) {}

	/// 鼠标换成什么形状，`over` 是它下面的控件。空的是按控件来。
	fn cursor(&self, _at: (f32, f32), _over: Option<Sort>) -> Option<PCWSTR> {
		None
	}

	/// 上面多高的一条能拖着窗口走，没有系统标题栏的窗口才用。
	fn caption(&self) -> f32 {
		0.0
	}

	/// 没有系统标题栏的窗口底下垫什么。
	fn under(&self) -> Under {
		Under::default()
	}

	/// 用户在拖窗口，或者拖它的边。
	fn sizing(&mut self, _step: Sizing) {}

	/// 自动检查列出控件时，再说说自己画的那些。
	fn describe(&self) -> String {
		String::new()
	}
}

/// 一直在动的窗口这次刷新要做什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
	/// 和上次一样，先不画。
	Same,
	Draw,
	/// 连界面一起重新搭。
	Layout,
}

/// 没有系统标题栏的窗口底下垫什么。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Under {
	pub fill: Fill,
	/// 圆角多大，DIP。
	pub corner: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizing {
	Start,
	/// 拖的是边，不是整个窗口。
	Edge,
	End,
}

/// 滚了一下滚轮。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
	/// 鼠标在窗口里的位置。
	pub at: (f32, f32),
	/// 滚了几格，往上和往右是正的。触摸板一次不到一格。
	pub notches: f32,
	/// 左右滚。
	pub across: bool,
	pub control: bool,
	pub shift: bool,
	/// 什么时候，毫秒。
	pub time: i32,
}

impl Turn {
	/// 一格滚多远，`page` 是一屏多高。系统可以设成一次滚一屏。
	pub fn step(page: f32) -> f32 {
		let mut lines = 3u32;
		let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some((&raw mut lines).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
		if lines == u32::MAX { page } else { lines as f32 * 16.0 }
	}
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
	/// 窗口连标题栏多大，DIP。高是 0 时按内容来，也不能拉大小。
	pub size: (f32, f32),
	pub least: (f32, f32),
	/// 一直在最前面。
	pub topmost: bool,
	/// 不出现在任务栏里。
	pub quiet: bool,
	/// 没有标题栏、浮在最前面的一块，和主程序共用消息循环。`size` 不用填。
	pub popup: Option<Popup>,
	/// 没有系统标题栏、四边能拉大小、一直在最前面的窗口，放在屏幕上的这里。`size` 不用填。
	pub frame: Option<Rect>,
	/// 显卡设备要能解码视频。
	pub video: bool,
}

/// 浮在最前面的一块放在哪里。窗口的大小一直不变，内容多高就画多高，画不到的地方是透明的，鼠标能穿过去。
#[derive(Clone, Copy, Debug)]
pub struct Popup {
	/// 窗口占的范围，屏幕上的像素。
	pub area: Rect,
	pub scale: f32,
	/// 内容的上边离窗口上边多远，DIP。下面放不下时往上挪。
	pub top: f32,
	/// 内容四周留给影子的宽度，鼠标也能穿过去。
	pub edge: f32,
}

/// 和主程序的画面共用的设备。
#[derive(Clone)]
pub struct Shared {
	pub device: ID3D11Device,
	pub composition: IDCompositionDesktopDevice,
	pub drawing: ID2D1Device,
}

/// 一次按键。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stroke {
	pub code: u16,
	pub control: bool,
	pub shift: bool,
	pub alt: bool,
	pub win: bool,
}

/// 从别的线程把东西交给窗口。
#[derive(Clone, Copy)]
pub struct Poster(isize);

mod aloud;

const POSTED: u32 = WM_APP + 1;
/// 窗口后面的画面送来了新的一帧。
pub(super) const MIRRORED: u32 = WM_APP + 2;
/// 显卡设备丢了。
const LOST: u32 = WM_APP + 3;

/// 交给窗口，让它重新算一遍外衣和底下垫的东西。
pub struct Restyle;

impl Poster {
	/// 单元测试用，没有窗口在听。
	#[cfg(test)]
	pub const fn nobody() -> Self {
		Self(-1)
	}

	pub fn send(&self, what: impl Any + Send) {
		let what: Box<dyn Any + Send> = Box::new(what);
		let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut c_void)), POSTED, WPARAM(0), LPARAM(Box::into_raw(Box::new(what)) as isize)) };
	}
}

/// 自动检查时代替真的鼠标和键盘。控件用名字找。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Probe {
	Click(String),
	/// 在下拉框里选一项。
	Choose(String, String),
	Slide(String, f64),
	/// 按住一块往下拖多少 DIP，负数是往上。
	Drag(String, f32),
	/// 点进文本框，换成这些字。
	Write(String, String),
	/// 对着焦点打字。
	Type(String),
	Press(Stroke),
	/// 往下滚多少 DIP。
	Roll(f32),
	Turn(Turn),
	/// 在窗口里的一个位置连着点几下。
	Tap((f32, f32), u32),
	/// 从一个位置按住拖到另一个位置。
	Haul((f32, f32), (f32, f32)),
	/// 鼠标移到一个位置。
	Move((f32, f32)),
	/// 鼠标移到一个控件上。
	Over(String),
	/// 在一个位置按住不放，空的是松开。
	Hold(Option<(f32, f32)>),
	/// 把画面存成图片。
	Sketch(PathBuf),
	/// 当作显卡设备丢了，真是没有在画的时候丢的，假是画到一半丢的。
	Lose(bool),
	/// 列出全部控件。
	Look,
}

thread_local! {
	static WINDOW: Cell<isize> = const { Cell::new(0) };
	/// 关掉窗口就退出进程。和主程序共用消息循环的不是这样。
	static QUITS: Cell<bool> = const { Cell::new(false) };
	/// 正在拖的时候，各个有名字的控件在哪。
	static PLACES: RefCell<Vec<(String, Area)>> = const { RefCell::new(Vec::new()) };
	static WISHES: RefCell<Vec<Wish>> = const { RefCell::new(Vec::new()) };
	/// 客户区多大，DIP。
	static SIZE: Cell<(f32, f32)> = const { Cell::new((0.0, 0.0)) };
	static DEVICE: RefCell<Option<ID3D11Device>> = const { RefCell::new(None) };
	/// 正在处理的按键是按住不放重复来的。
	static REPEATED: Cell<bool> = const { Cell::new(false) };
	/// 正忙着没有理会 [`MIRRORED`] 的窗口。
	static MISSED: Cell<isize> = const { Cell::new(0) };
	static COAT: RefCell<Option<Rc<Wardrobe>>> = const { RefCell::new(None) };
	/// 窗口底下垫着什么，圆角多大，卡片的圆角多大。
	static SHOWN: Cell<Shown> = const { Cell::new(Shown::Nothing) };
	static CORNER: Cell<f32> = const { Cell::new(0.0) };
	static CARD: Cell<f32> = const { Cell::new(6.0) };
}

/// 这个进程的窗口都穿同一种外衣：怎么算，标题栏里放什么图标。
struct Wardrobe {
	cut: Box<dyn Fn() -> Coat>,
	icon: Option<Rc<Picture>>,
}

/// 从现在起开的窗口都自己画标题栏和底。系统的主题变了，或者有人叫了 [`restyle`]，就再算一遍。
pub fn wear(cut: impl Fn() -> Coat + 'static, icon: Option<Rc<Picture>>) {
	COAT.set(Some(Rc::new(Wardrobe { cut: Box::new(cut), icon })));
}

/// 窗口都关了。图标里有显卡上的东西，留到进程退出时才放会出错。
pub fn undress() {
	COAT.set(None);
}

fn coat() -> Option<Coat> {
	let coat = COAT.with_borrow(|coat| coat.as_ref().map(|c| (c.cut)()));
	if let Some(coat) = &coat {
		CARD.set(coat.card_corner());
	}
	coat
}

/// 卡片和导航里各项的圆角。
pub fn card_corner() -> f32 {
	CARD.get()
}

/// 没有系统标题栏的窗口现在的圆角，DIP。
pub fn corner() -> f32 {
	CORNER.get()
}

/// 窗口底下现在垫着什么。
pub fn shown() -> Shown {
	SHOWN.get()
}

/// 控件的动作里想对窗口做的事，做完动作再办。
enum Wish {
	Close,
	/// 用户点了关闭按钮，先问一声。
	Ask,
	/// 最小化、最大化或者还原。
	Show(SHOW_WINDOW_CMD),
	Focus(String),
	/// 主要的滚动区回到最上面。
	Top,
	/// 滚到这个名字的控件或者文字。
	Reveal(String),
	/// 主要的滚动区滚一下，让这个名字的控件在中间。
	Center(String),
	/// 颜色和底变了。
	Restyle,
	/// 放到屏幕上的这里。
	Put(Rect),
	/// 把前台交给别的窗口，然后关掉。
	Leave(isize),
}

/// 当前窗口，系统对话框用它当主人。
pub fn handle() -> HWND {
	HWND(WINDOW.get() as *mut c_void)
}

fn wish(wish: Wish) {
	WISHES.with_borrow_mut(|w| w.push(wish));
}

/// 这个名字的控件现在在哪，只在拖动时有。
pub fn place(name: &str) -> Option<Area> {
	PLACES.with_borrow(|places| places.iter().find(|(n, _)| n == name).map(|(_, area)| *area))
}

/// 关掉窗口，不再问 [`App::closing`]。
pub fn close() {
	wish(Wish::Close);
}

/// 和点系统标题栏的关闭按钮一样，要问 [`App::closing`]。
pub(super) fn ask_to_close() {
	wish(Wish::Ask);
}

pub(super) fn minimize() {
	wish(Wish::Show(SW_MINIMIZE));
}

pub(super) fn maximize() {
	wish(Wish::Show(SW_MAXIMIZE));
}

pub(super) fn restore() {
	wish(Wish::Show(SW_RESTORE));
}

/// 重新算一遍颜色、外衣和底下垫的东西。
pub fn restyle() {
	wish(Wish::Restyle);
}

/// 窗口挪到屏幕上的这里。
pub fn put(area: Rect) {
	wish(Wish::Put(area));
}

/// 窗口画画用的显卡设备。
pub fn device() -> Option<ID3D11Device> {
	DEVICE.with_borrow(Clone::clone)
}

/// 正在处理的按键是按住不放重复来的。
pub fn repeated() -> bool {
	REPEATED.get()
}

/// 关掉窗口，先把前台交给 `to`，0 是不管。现在在最前面才交得出去，关掉以后就晚了。
pub fn leave(to: isize) {
	wish(Wish::Leave(to));
}

/// 客户区多大，DIP。
pub fn size() -> (f32, f32) {
	SIZE.get()
}

/// 窗口在屏幕上哪里。
pub fn area() -> Rect {
	area_of(handle())
}

pub(super) fn area_of(window: HWND) -> Rect {
	let mut area = RECT::default();
	let _ = unsafe { GetWindowRect(window, &mut area) };
	Rect { left: area.left, top: area.top, right: area.right, bottom: area.bottom }
}

/// 窗口所在屏幕的工作区和缩放比例。
pub fn screen() -> (Rect, f32) {
	unsafe {
		let monitor = MonitorFromWindow(handle(), MONITOR_DEFAULTTONEAREST);
		let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
		let _ = GetMonitorInfoW(monitor, &mut info);
		let work = info.rcWork;
		(Rect { left: work.left, top: work.top, right: work.right, bottom: work.bottom }, GetDpiForWindow(handle()) as f32 / 96.0)
	}
}

/// 最大化着。
pub fn maximized() -> bool {
	unsafe { IsZoomed(handle()).as_bool() }
}

/// 在鼠标的位置弹出菜单，返回选了第几项。后一项是能不能选。
pub fn menu(items: &[(&str, bool)]) -> Option<usize> {
	unsafe {
		let menu = CreatePopupMenu().ok()?;
		for (i, &(text, on)) in items.iter().enumerate() {
			let _ = AppendMenuW(menu, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, i + 1, &HSTRING::from(text));
		}
		let mut point = POINT::default();
		let _ = GetCursorPos(&mut point);
		let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, point.x, point.y, None, handle(), None).0;
		let _ = DestroyMenu(menu);
		(picked as usize).checked_sub(1)
	}
}

/// 到前面来，最小化了就还原。
pub fn come_forward() {
	unsafe {
		if IsIconic(handle()).as_bool() {
			let _ = ShowWindow(handle(), SW_RESTORE);
		}
		let _ = SetForegroundWindow(handle());
	}
}

/// 焦点移到叫这个名字的控件上，是文本框就选中全部文字。
pub fn focus_on(name: impl Into<String>) {
	wish(Wish::Focus(name.into()));
}

pub fn to_top() {
	wish(Wish::Top);
}

pub fn reveal(name: impl Into<String>) {
	wish(Wish::Reveal(name.into()));
}

/// 主要的滚动区滚到让叫这个名字的控件在中间。
pub fn center(name: impl Into<String>) {
	wish(Wish::Center(name.into()));
}

/// 盯着显卡设备，丢了就告诉窗口。
struct Watch {
	removal: Removal,
	wait: HANDLE,
}

impl Watch {
	fn over(device: &ID3D11Device, window: HWND) -> Option<Self> {
		unsafe extern "system" fn tell(window: *mut c_void, _: u8) {
			let _ = unsafe { PostMessageW(Some(HWND(window)), LOST, WPARAM(0), LPARAM(0)) };
		}
		let removal = Removal::watch(device)?;
		let mut wait = HANDLE::default();
		unsafe { RegisterWaitForSingleObject(&mut wait, removal.event, Some(tell), Some(window.0), INFINITE, WT_EXECUTEONLYONCE | WT_EXECUTEINWAITTHREAD) }.ok()?;
		Some(Self { removal, wait })
	}
}

impl Drop for Watch {
	fn drop(&mut self) {
		// 等正在送的那一次送完，之后事件才能关。
		let _ = unsafe { UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE)) };
	}
}

/// 窗口的画面。
struct Surface {
	/// 用自己的设备才盯，共用的由主程序盯着。
	watch: Option<Watch>,
	device: ID3D11Device,
	composition: IDCompositionDesktopDevice,
	chain: IDXGISwapChain1,
	target: Option<IDCompositionTarget>,
	/// 下面两层都挂在它上面，圆角也裁在它上面。
	root: IDCompositionVisual2,
	face: IDCompositionVisual2,
	/// 窗口底下的一层，用到才有。
	back: Option<Backdrop>,
	size: (u32, u32),
	/// 圆角，像素。
	corner: f32,
}

/// 透明的画面，界面和它底下的一层各一个。
pub(super) fn swap_chain(device: &ID3D11Device, size: (u32, u32)) -> Result<IDXGISwapChain1> {
	unsafe {
		let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
		let desc = DXGI_SWAP_CHAIN_DESC1 {
			Width: size.0,
			Height: size.1,
			Format: DXGI_FORMAT_B8G8R8A8_UNORM,
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
			BufferCount: 2,
			Scaling: DXGI_SCALING_STRETCH,
			SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
			AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
			..Default::default()
		};
		factory.CreateSwapChainForComposition(device, &desc, None)
	}
}

impl Surface {
	fn new(window: HWND, size: (u32, u32), shared: Option<&Shared>, video: bool) -> Result<Self> {
		// 显卡用不了时换系统自带的软件渲染。
		let device = match shared {
			Some(shared) => shared.device.clone(),
			None => {
				let full = create_device(&DeviceOptions { video, ..Default::default() });
				full.or_else(|_| create_device(&DeviceOptions::default())).or_else(|_| create_device(&DeviceOptions { warp: true, ..Default::default() }))?.0
			}
		};
		DEVICE.set(Some(device.clone()));
		unsafe {
			let chain = swap_chain(&device, size)?;
			let composition: IDCompositionDesktopDevice = match shared {
				Some(shared) => shared.composition.clone(),
				None => DCompositionCreateDevice2(&device.cast::<IDXGIDevice>()?)?,
			};
			let target = composition.CreateTargetForHwnd(window, true)?;
			let (root, face) = (composition.CreateVisual()?, composition.CreateVisual()?);
			face.SetContent(&chain)?;
			root.AddVisual(&face, false, None)?;
			target.SetRoot(&root)?;
			composition.Commit()?;
			let watch = if shared.is_none() { Watch::over(&device, window) } else { None };
			Ok(Self { watch, device, composition, chain, target: Some(target), root, face, back: None, size, corner: 0.0 })
		}
	}

	/// 从窗口上拿下来。一个窗口只能挂一份画面，不拿下来换不了新的。
	fn take_down(&mut self) {
		self.watch = None;
		self.unhang();
		if let Some(target) = self.target.take() {
			unsafe {
				let _ = target.SetRoot(None);
				drop(target);
				let _ = self.composition.Commit();
			}
		}
	}

	fn resize(&mut self, size: (u32, u32)) -> Result<()> {
		if size != self.size {
			unsafe { self.chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))? };
			self.size = size;
			if let Some(back) = &mut self.back {
				back.resize(size)?;
			}
			self.clip()?;
		}
		Ok(())
	}

	/// 圆角多大，像素。系统的圆角最大是 8 DIP，再大的要自己裁。
	fn round(&mut self, corner: f32) -> Result<()> {
		if self.corner != corner {
			self.corner = corner;
			self.clip()?;
		}
		Ok(())
	}

	fn clip(&self) -> Result<()> {
		unsafe {
			if self.corner <= 0.0 {
				return self.root.SetClip(None::<&IDCompositionClip>);
			}
			let clip = self.composition.CreateRectangleClip()?;
			clip.SetRight2(self.size.0 as f32)?;
			clip.SetBottom2(self.size.1 as f32)?;
			clip.SetTopLeftRadiusX2(self.corner)?;
			clip.SetTopLeftRadiusY2(self.corner)?;
			clip.SetTopRightRadiusX2(self.corner)?;
			clip.SetTopRightRadiusY2(self.corner)?;
			clip.SetBottomLeftRadiusX2(self.corner)?;
			clip.SetBottomLeftRadiusY2(self.corner)?;
			clip.SetBottomRightRadiusX2(self.corner)?;
			clip.SetBottomRightRadiusY2(self.corner)?;
			self.root.SetClip(&clip)
		}
	}

	/// 在界面下面挂上一层，已经有了就用它。
	fn hang(&mut self) -> Result<&mut Backdrop> {
		if self.back.is_none() {
			let back = Backdrop::new(&self.device, &self.composition, self.size)?;
			unsafe { self.root.AddVisual(&back.visual, false, &self.face)? };
			self.back = Some(back);
		}
		Ok(self.back.as_mut().expect("刚挂上"))
	}

	fn unhang(&mut self) {
		if let Some(back) = self.back.take() {
			let _ = unsafe { self.root.RemoveVisual(&back.visual) };
		}
	}
}

/// 按着鼠标时在做什么。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
	None,
	/// 按着能点的，松手还在上面才算点了。
	Press(u64),
	Slide(u64),
	/// 在文本框里拖着选。
	Select(u64),
	Touch(u64),
	/// 拖着滚动条，后一项是按下时鼠标离滑块顶部多远。
	Bar(u64, f32),
}

struct Editing {
	id: u64,
	editor: Editor,
	/// 单行的往左、多行的往上滚了多少。
	scroll: f32,
	/// 光标这时亮着。
	lit: bool,
}

/// 展开的下拉列表。
struct Open {
	id: u64,
	/// 键盘或者鼠标停在第几项。
	at: Option<usize>,
	area: Area,
	offset: f32,
}

const ROW: f32 = 33.0;
const LIST_EDGE: f32 = 4.0;
const BAR: f32 = 12.0;

const BLINK: usize = 1;
const TIP: usize = 2;
const TICK: usize = 3;
const FLOW: usize = 4;
const REVIVE: usize = 5;
/// 建不出新的画面，或者刚建好又坏了，过多少毫秒再试。
const TRY_AGAIN: u32 = 500;
/// 鼠标停多久出提示，毫秒。
const TIP_DELAY: u32 = 600;

struct Host<T: App> {
	app: T,
	window: HWND,
	options: Options,
	surface: Surface,
	/// 画面坏了，等着重建。
	dead: bool,
	/// 重建过几次，和上一次的时刻。
	revived: (u32, f64),
	/// 自动检查：下一次画的时候出错。
	fail: bool,
	/// 变过了，还没告诉屏幕阅读器。
	unsaid: Cell<bool>,
	shared: Option<Shared>,
	canvas: Canvas,
	/// 正在录入快捷键。
	recording: bool,
	/// 内容画到了哪里，外面的鼠标能穿过去。只有浮在最前面的一块才用。
	covered: Area,
	/// 客户区多大，DIP。
	size: (f32, f32),
	layout: Layout<T>,
	/// 状态变了，下次用到之前重新排。
	stale: bool,
	offsets: HashMap<u64, f32>,
	at: Attention,
	/// 鼠标在客户区的位置，不在窗口里时为空。
	mouse: Option<(f32, f32)>,
	/// 现在换上的指针。
	pointer: PCWSTR,
	/// 鼠标停在哪个自己处理鼠标的控件上，没有是 0。
	over: u64,
	/// 焦点是键盘走过来的，要画出框。
	ring: bool,
	grab: Grab,
	editing: Option<Editing>,
	open: Option<Open>,
	tip: Option<(String, (f32, f32))>,
	/// 自己画的一块现在的提示。
	hint: Option<String>,
	title: String,
	/// 滚轮不满一格的部分。
	wheel: f32,
	/// 连着点了几下、在哪里、什么时候。
	clicks: (u32, (f32, f32), i32),
	/// 底下有系统的云母背景，或者自己垫了东西。
	mica: bool,
	coat: Option<Coat>,
	/// 这种垫法画不出来，换一种以前不再试。
	broken: Option<Fill>,
	/// 界面要重画，不只是底下的一层。
	fresh: Cell<bool>,
	ready: bool,
}

/// 开着的窗口。扔掉就关上。
pub struct Window<T: App> {
	closer: Closer,
	host: Box<RefCell<Host<T>>>,
}

struct Closer(HWND);

impl Drop for Closer {
	fn drop(&mut self) {
		// 用户已经关掉的不用再关。
		if WINDOW.replace(0) != 0 {
			let _ = unsafe { DestroyWindow(self.0) };
		}
	}
}

impl<T: App> Window<T> {
	pub const fn handle(&self) -> HWND {
		self.closer.0
	}

	/// 改窗口的状态，界面跟着重新搭。
	pub fn change<R>(&self, act: impl FnOnce(&mut T) -> R) -> R {
		let mut host = self.host.borrow_mut();
		let done = act(&mut host.app);
		host.changed();
		done
	}

	pub fn look<R>(&self, act: impl FnOnce(&T) -> R) -> R {
		act(&self.host.borrow().app)
	}

	/// 代替真的鼠标和键盘操作一次，返回看到的。
	pub fn probe(&self, probe: &Probe) -> String {
		let mut host = self.host.borrow_mut();
		let answer = host.probe(probe);
		host.changed();
		answer
	}

	pub fn show(&self) {
		unsafe {
			let _ = ShowWindow(self.handle(), SW_SHOW);
			let _ = SetForegroundWindow(self.handle());
		}
	}
}

/// 开一个窗口，关掉以后把状态还回来。`started` 在窗口显示以前调用。
pub fn run<T: App>(app: T, options: Options, started: impl FnOnce(Poster)) -> Result<T> {
	let window = open(app, options, None)?;
	QUITS.set(true);
	started(Poster(window.handle().0 as isize));
	window.show();
	let mut message = MSG::default();
	unsafe {
		while GetMessageW(&mut message, None, 0, 0).as_bool() {
			let _ = TranslateMessage(&message);
			DispatchMessageW(&message);
		}
	}
	WINDOW.set(0);
	// 留到进程退出时才放掉的话，显卡的线程已经没有了，进程会异常结束。
	DEVICE.set(None);
	let Window { host, .. } = window;
	Ok(host.into_inner().app)
}

/// 开一个窗口，先不显示。
pub fn open<T: App>(app: T, options: Options, shared: Option<Shared>) -> Result<Window<T>> {
	unsafe {
		let instance = GetModuleHandleW(None)?;
		let class = WNDCLASSW {
			lpfnWndProc: Some(procedure::<T>),
			hInstance: instance.into(),
			hCursor: LoadCursorW(None, IDC_ARROW)?,
			// 图标在资源里的编号是 1。
			hIcon: LoadIconW(Some(instance.into()), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default(),
			lpszClassName: w!("PartitaRustWindow"),
			style: CS_DBLCLKS,
			..Default::default()
		};
		// 同一个进程里再开一次时已经登记过了。
		RegisterClassW(&class);
		let mut mouse = POINT::default();
		let _ = GetCursorPos(&mut mouse);
		let monitor = MonitorFromPoint(mouse, MONITOR_DEFAULTTOPRIMARY);
		let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
		GetMonitorInfoW(monitor, &mut info).ok()?;
		let (mut dpi, mut other) = (96, 96);
		let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
		let scale = dpi as f32 / 96.0;
		let fitted = options.size.1 == 0.0 && options.frame.is_none();
		let coat = if options.popup.is_some() || options.frame.is_some() { None } else { coat() };
		let px = |v: f32| (v * scale).round() as i32;
		let (width, height) = (px(options.size.0).min(info.rcWork.right - info.rcWork.left), px(if fitted { 200.0 } else { options.size.1 }).min(info.rcWork.bottom - info.rcWork.top));
		let (x, y) = ((info.rcWork.left + info.rcWork.right - width) / 2, (info.rcWork.top + info.rcWork.bottom - height) / 2);
		let (x, y, width, height) = options.popup.map(|p| p.area).or(options.frame).map_or((x, y, width, height), |a| (a.left, a.top, a.width(), a.height()));
		let style = match options.popup {
			Some(_) => WS_POPUP,
			None if options.frame.is_some() => WS_POPUP | WS_THICKFRAME | WS_MAXIMIZEBOX,
			// 带着系统标题栏的样式，底是透明的时候会看到系统画的按钮。
			None if coat.is_some() && fitted => WS_POPUP | WS_SYSMENU,
			None if coat.is_some() => WS_POPUP | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
			None if fitted => WS_CAPTION | WS_SYSMENU | WS_POPUP,
			None => WS_OVERLAPPEDWINDOW,
		};
		let extended = WS_EX_NOREDIRECTIONBITMAP | if options.popup.is_some() || options.frame.is_some() { WS_EX_TOPMOST | WS_EX_TOOLWINDOW } else if options.topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
		let title = app.title();
		// 有主人的窗口不出现在任务栏里。主人是自己的、看不见的窗口。
		let owner = if options.quiet { Some(CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?) } else { None };
		let window = CreateWindowExW(extended, w!("PartitaRustWindow"), &HSTRING::from(&title), style, x, y, width, height, owner, None, Some(instance.into()), None)?;
		WINDOW.set(window.0 as isize);
		let scale = options.popup.map_or_else(|| GetDpiForWindow(window) as f32 / 96.0, |p| p.scale);
		let client = client(window);
		SIZE.set((client.0 as f32 / scale, client.1 as f32 / scale));
		let surface = Surface::new(window, client, shared.as_ref(), options.video)?;
		let canvas = canvas_on(&surface, shared.as_ref(), palette_of(&app, coat.as_ref()), scale)?;
		let host = Host {
			app,
			window,
			options,
			surface,
			dead: false,
			revived: (0, 0.0),
			fail: false,
			unsaid: Cell::new(true),
			shared,
			canvas,
			recording: false,
			covered: Area::default(),
			size: (client.0 as f32 / scale, client.1 as f32 / scale),
			layout: Layout::default(),
			stale: true,
			offsets: HashMap::new(),
			at: Attention::default(),
			mouse: None,
			pointer: IDC_ARROW,
			over: 0,
			ring: false,
			grab: Grab::None,
			editing: None,
			open: None,
			tip: None,
			hint: None,
			title,
			wheel: 0.0,
			clicks: (0, (0.0, 0.0), 0),
			mica: false,
			coat,
			broken: None,
			fresh: Cell::new(true),
			ready: false,
		};
		let host = Box::new(RefCell::new(host));
		SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *host) as isize);
		{
			let mut host = host.borrow_mut();
			host.dress();
			host.ime(false);
			host.changed();
			host.fit(true);
			host.paint();
			host.ready = true;
		}
		Ok(Window { closer: Closer(window), host })
	}
}

/// 外衣定深浅，没有外衣的由窗口自己定。
fn palette_of(app: &impl App, coat: Option<&Coat>) -> Palette {
	let Some(coat) = coat else {
		return app.palette();
	};
	let mut palette = Palette::read_as(!coat.light);
	if let Some(card) = coat.card {
		palette.card = card;
	}
	palette
}

fn canvas_on(surface: &Surface, shared: Option<&Shared>, palette: Palette, scale: f32) -> Result<Canvas> {
	match shared {
		Some(shared) => Canvas::on(&shared.drawing, palette, scale),
		None => Canvas::new(&surface.device, palette, scale),
	}
}

/// 有系统的标题栏和边框。
fn framed(window: HWND) -> bool {
	WINDOW_STYLE(unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32).contains(WS_CAPTION)
}

fn client(window: HWND) -> (u32, u32) {
	let mut area = RECT::default();
	let _ = unsafe { GetClientRect(window, &mut area) };
	(area.right.max(1) as u32, area.bottom.max(1) as u32)
}

unsafe extern "system" fn procedure<T: App>(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	unsafe {
		if message == WM_NCCALCSIZE && !framed(window) {
			// 整个窗口都是客户区，边和标题栏自己画。建窗口的时候，还有正忙着自己改大小的时候也要这样算，按默认的算顶上会空出一条黑的。
			if IsZoomed(window).as_bool() {
				// 最大化时系统给的范围比屏幕大一圈。
				let (work, _) = around(window);
				*(lparam.0 as *mut RECT) = RECT { left: work.left, top: work.top, right: work.right, bottom: work.bottom };
			}
			return LRESULT(0);
		}
		let host = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<Host<T>>;
		if message == WM_GETOBJECT && !host.is_null() && reader::asks(lparam) {
			let page = (*host).try_borrow_mut().ok().map(|mut h| h.spell());
			return reader::answer(window, wparam, lparam, page).unwrap_or_default();
		}
		// 系统对话框开着时，动作还没有做完，这时来的消息按默认的处理。
		let mut answer = None;
		if !host.is_null()
			&& let Ok(mut host) = (*host).try_borrow_mut()
		{
			answer = host.message(message, wparam, lparam);
			let page = (reader::is_read(window) && message != WM_DESTROY && host.unsaid.get()).then(|| host.spell());
			drop(host);
			if let Some(page) = page {
				reader::publish(window, page);
			}
			let missed = MISSED.take();
			if missed != 0 {
				let _ = PostMessageW(Some(HWND(missed as *mut c_void)), MIRRORED, WPARAM(0), LPARAM(0));
			}
		} else if message == MIRRORED && !host.is_null() {
			// 忙完再叫一次。这条丢了的话，取景等着它，不会再送新的来。
			MISSED.set(window.0 as isize);
			return LRESULT(0);
		} else if message == reader::ASKED && !host.is_null() {
			let _ = PostMessageW(Some(window), message, wparam, lparam);
			return LRESULT(0);
		}
		if let Some(result) = answer {
			return LRESULT(result);
		}
		if message == POSTED && !host.is_null() {
			// 正忙，等会儿再来。
			let _ = PostMessageW(Some(window), message, wparam, lparam);
			return LRESULT(0);
		}
		if message == WM_DESTROY {
			reader::forget(window);
			SetWindowLongPtrW(window, GWLP_USERDATA, 0);
			if QUITS.get() {
				PostQuitMessage(0);
			}
		}
		DefWindowProcW(window, message, wparam, lparam)
	}
}

/// 消息里的坐标，低位是横的，都带符号。
fn spot(lparam: LPARAM) -> (i32, i32) {
	(i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16))
}

fn down(code: VIRTUAL_KEY) -> bool {
	unsafe { GetKeyState(i32::from(code.0)) < 0 }
}

impl Stroke {
	fn now(code: u16) -> Self {
		Self { code, control: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU), win: down(VK_LWIN) || down(VK_RWIN) }
	}

	pub fn is(&self, code: VIRTUAL_KEY) -> bool {
		self.code == code.0 && !self.control && !self.alt && !self.win
	}
}

impl<T: App> Host<T> {
	fn message(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
		let scale = self.canvas.scale();
		let place = |(x, y): (i32, i32)| (x as f32 / scale, y as f32 / scale);
		match message {
			WM_PAINT => {
				let _ = unsafe { ValidateRect(Some(self.window), None) };
				self.flow();
				self.catch_up();
			}
			reader::ASKED => {
				let ask = unsafe { reader::Ask::take(lparam) };
				self.obey(&ask);
				ask.finish();
			}
			LOST => {
				if self.fail || unsafe { self.surface.device.GetDeviceRemovedReason() }.is_err() {
					self.fail = false;
					self.revive("显卡设备丢了");
				}
			}
			MIRRORED => {
				let window = self.window;
				let changed = self.surface.back.as_mut().is_some_and(|b| b.arrived(window));
				if self.doubt() || changed {
					self.fit_under();
					self.changed();
				}
				self.stir();
			}
			WM_WINDOWPOSCHANGED => {
				let window = self.window;
				if let Some(back) = &mut self.surface.back {
					back.moved(window);
					self.stir();
				}
				return None;
			}
			// 一直当作在前台，不然切走以后系统的亚克力会变成实色。
			WM_NCACTIVATE if self.bare() => return Some(unsafe { DefWindowProcW(self.window, message, WPARAM(1), LPARAM(-1)) }.0),
			WM_SIZE if wparam.0 == SIZE_MINIMIZED as usize => self.rest(true),
			WM_ERASEBKGND => return Some(1),
			WM_SIZE => {
				self.rest(false);
				self.resized();
				if self.bare() && self.ready {
					self.dress();
					self.changed();
				}
				self.paint();
			}
			WM_GETMINMAXINFO => {
				if self.options.size.1 > 0.0 || self.options.frame.is_some() {
					let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
					let px = |v: f32| (v * scale).round() as i32;
					info.ptMinTrackSize = POINT { x: px(self.options.least.0), y: px(self.options.least.1) };
					if self.bare() {
						// 没有系统标题栏的窗口，最大化默认会盖住任务栏。
						let (work, whole) = around(self.window);
						info.ptMaxPosition = POINT { x: work.left - whole.left, y: work.top - whole.top };
						info.ptMaxSize = POINT { x: work.width(), y: work.height() };
					}
				}
			}
			WM_DPICHANGED => {
				let to = unsafe { *(lparam.0 as *const RECT) };
				let palette = self.canvas.palette.clone();
				self.canvas.renew(palette, (wparam.0 & 0xFFFF) as f32 / 96.0);
				let _ = unsafe { SetWindowPos(self.window, None, to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE) };
				self.resized();
				self.fit(false);
				self.redraw();
			}
			WM_NCHITTEST if self.bare() => {
				let (x, y) = spot(lparam);
				let mut point = POINT { x, y };
				let _ = unsafe { ScreenToClient(self.window, &mut point) };
				let at = place((point.x, point.y));
				if !maximized()
					&& self.sizable()
					&& let Some(edge) = edge(at, self.size)
				{
					return Some(edge as isize);
				}
				self.settle();
				let free = !self.under(at).is_some_and(|i| !matches!(self.layout.items[i].role, Role::None));
				return Some(if at.1 < self.caption() && free { HTCAPTION } else { HTCLIENT } as isize);
			}
			WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE | WM_SIZING => {
				if let Some(back) = &mut self.surface.back {
					back.moving = message != WM_EXITSIZEMOVE;
					back.dirty = true;
				}
				self.app.sizing(match message {
					WM_ENTERSIZEMOVE => Sizing::Start,
					WM_SIZING => Sizing::Edge,
					_ => Sizing::End,
				});
				self.changed();
				return None;
			}
			WM_NCHITTEST if self.options.popup.is_some() => {
				let (x, y) = spot(lparam);
				let mut point = POINT { x, y };
				let _ = unsafe { ScreenToClient(self.window, &mut point) };
				let (x, y) = place((point.x, point.y));
				return Some(if self.covered.contains(x, y) { HTCLIENT as isize } else { HTTRANSPARENT as isize });
			}
			WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
				self.restyle();
				self.changed();
				return None;
			}
			WM_MOUSEMOVE => {
				if self.mouse.is_none() {
					let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.window, dwHoverTime: 0 };
					let _ = unsafe { TrackMouseEvent(&mut track) };
				}
				let to = place(spot(lparam));
				self.glide(Some(spot(lparam)));
				if self.mouse != Some(to) {
					self.app.hovered();
					self.moved(to);
				}
			}
			WM_MOUSELEAVE => {
				self.mouse = None;
				self.glide(None);
				self.hide_tip();
				if self.grab == Grab::None {
					self.hover(0);
					self.pass_over(0, (0.0, 0.0));
				}
				self.redraw();
			}
			WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
				unsafe { SetCapture(self.window) };
				let (x, y) = spot(lparam);
				if let Some(back) = &mut self.surface.back {
					back.press((x as f32, y as f32), scale);
					self.stir();
				}
				self.pressed(place(spot(lparam)), down(VK_SHIFT));
			}
			WM_LBUTTONUP => {
				self.released(place(spot(lparam)));
				let _ = unsafe { ReleaseCapture() };
			}
			WM_CAPTURECHANGED => self.let_go(),
			WM_RBUTTONUP => {
				let at = place(spot(lparam));
				if self.under(at).is_some_and(|i| matches!(self.layout.items[i].role, Role::Touch(_))) {
					self.app.menu(at);
					self.changed();
				} else {
					self.edit_menu(at);
				}
			}
			WM_XBUTTONUP => {
				let button = if (wparam.0 >> 16) & 0xFFFF == 1 { VK_XBUTTON1 } else { VK_XBUTTON2 };
				self.key(Stroke::now(button.0));
				return Some(1);
			}
			WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
				let (x, y) = spot(lparam);
				let mut point = POINT { x, y };
				let _ = unsafe { ScreenToClient(self.window, &mut point) };
				let notches = f32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as f32;
				self.turn(&Turn { at: place((point.x, point.y)), notches, across: message == WM_MOUSEHWHEEL, control: down(VK_CONTROL), shift: down(VK_SHIFT), time: unsafe { GetMessageTime() } });
			}
			WM_KEYDOWN | WM_SYSKEYDOWN => {
				REPEATED.set(lparam.0 >> 30 & 1 == 1);
				let used = self.key(Stroke::now(wparam.0 as u16));
				REPEATED.set(false);
				// Alt+F4 这类没有用上的要交给系统。
				return used.then_some(0);
			}
			WM_CHAR => {
				if let Some(c) = char::from_u32(wparam.0 as u32).filter(|c| !c.is_control()) {
					self.typed(&c.to_string());
				} else if (0xD800..0xE000).contains(&wparam.0) {
					self.half(wparam.0 as u16);
				}
			}
			WM_IME_STARTCOMPOSITION => {
				self.place_composition();
				return None;
			}
			WM_SETFOCUS => {
				self.blink(true);
				self.redraw();
			}
			WM_ACTIVATE => {
				if wparam.0 & 0xFFFF != WA_INACTIVE as usize {
					self.app.activated();
				} else {
					self.app.deactivated();
				}
				self.note_recording(wparam.0 & 0xFFFF != WA_INACTIVE as usize);
				self.changed();
				return None;
			}
			WM_KILLFOCUS => {
				self.close_list();
				self.blink(false);
				self.redraw();
			}
			WM_SETCURSOR if lparam.0 & 0xFFFF == HTCLIENT as isize => {
				self.point();
				return Some(1);
			}
			WM_TIMER => match wparam.0 {
				BLINK => {
					if let Some(editing) = &mut self.editing {
						editing.lit = !editing.lit;
						self.redraw();
					}
				}
				TIP => {
					let _ = unsafe { KillTimer(Some(self.window), TIP) };
					self.show_tip();
				}
				FLOW => {
					let _ = unsafe { KillTimer(Some(self.window), FLOW) };
					if self.app.moving() { self.redraw() } else { self.stir() }
				}
				REVIVE => {
					let _ = unsafe { KillTimer(Some(self.window), REVIVE) };
					self.revive("再试一次");
				}
				TICK => {
					let _ = unsafe { KillTimer(Some(self.window), TICK) };
					self.app.tick();
					self.changed();
				}
				_ => return None,
			},
			WM_CLOSE => self.leave(),
			POSTED => {
				let what = unsafe { *Box::from_raw(lparam.0 as *mut Box<dyn Any + Send>) };
				match what.downcast::<Probe>().map_err(|what| what.downcast::<Restyle>()) {
					Ok(probe) => {
						let answer = self.probe(&probe);
						self.app.probed(answer);
					}
					Err(Ok(_)) => self.restyle(),
					Err(Err(what)) => self.app.heard(what),
				}
				self.changed();
			}
			_ => return None,
		}
		Some(0)
	}

	/// 用户要关窗口。
	fn leave(&mut self) {
		if self.app.closing() {
			let _ = unsafe { DestroyWindow(self.window) };
		} else {
			self.changed();
		}
	}

	/// 标题栏和边框都自己画，整个窗口都是客户区。
	const fn bare(&self) -> bool {
		self.options.frame.is_some() || self.coat.is_some()
	}

	fn sizable(&self) -> bool {
		self.options.frame.is_some() || self.options.size.1 > 0.0
	}

	/// 上面多高的一条能拖着窗口走。
	fn caption(&self) -> f32 {
		if self.coat.is_some() { COAT_BAR } else { self.app.caption() }
	}

	/// 底下垫什么，圆角多大。最大化时是直角。
	fn under_all(&self) -> Under {
		match &self.coat {
			Some(coat) => Under { fill: coat.fill, corner: if maximized() || coat.contrast { 0.0 } else { coat.corner } },
			None => self.app.under(),
		}
	}

	/// 重新算颜色和外衣，变了才换。
	fn restyle(&mut self) {
		if self.coat.is_some() {
			self.coat = coat();
		}
		let palette = palette_of(&self.app, self.coat.as_ref());
		if palette != self.canvas.palette {
			self.canvas.renew(palette, self.canvas.scale());
		}
		self.dress();
		self.stale = true;
	}

	/// 窗口看不见了，或者又看得见了。
	fn rest(&mut self, asleep: bool) {
		let window = self.window;
		if let Some(back) = &mut self.surface.back {
			back.sleep(asleep, window);
		}
	}

	/// 鼠标到了客户区的这个像素上，玻璃的光跟着走。
	fn glide(&mut self, to: Option<(i32, i32)>) {
		if let Some(back) = &mut self.surface.back {
			back.point(to.map(|(x, y)| (x as f32, y as f32)));
			self.stir();
		}
	}

	/// 核对取来的屏幕画面里有没有自己。有的话玻璃会把界面又折射一遍，字旁边有重影。返回底下的一层变了没有。
	fn doubt(&mut self) -> bool {
		if self.stale || !self.surface.back.as_ref().is_some_and(Backdrop::doubtful) {
			return false;
		}
		let Some(mut back) = self.surface.back.take() else {
			return false;
		};
		let changed = back.check(self.window, |face| {
			let face = face.cast()?;
			self.canvas.frame(&face, || self.draw_face(true))
		});
		self.surface.back = Some(back);
		changed
	}

	/// 只重画底下的一层。
	fn stir(&self) {
		if self.surface.back.as_ref().is_some_and(|b| b.dirty) {
			let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
		}
	}

	/// 画这一次刷新，还在动就接着要下一次。
	fn flow(&mut self) {
		let below = self.surface.back.as_ref().is_some_and(|b| b.dirty);
		// 玻璃的下拉列表折射着底下的一层，要一起画。
		let mut face = self.fresh.replace(false) || !below || self.open.is_some() && self.coat.as_ref().is_some_and(|c| c.fading);
		let moving = self.ready && self.app.moving();
		if moving && !self.stale {
			match self.app.fresh() {
				Fresh::Same if below => face = false,
				Fresh::Same => {
					crate::clock::wait();
					return self.redraw();
				}
				Fresh::Draw => {}
				Fresh::Layout => self.stale = true,
			}
		}
		let start = now();
		if face {
			self.paint();
		} else {
			self.paint_below();
			crate::clock::wait();
		}
		if self.app.moving() {
			// 交画面时会等到下一次刷新。看不见的窗口不等，那时用定时器，免得空转。
			if now() - start > 0.002 {
				self.redraw();
			} else {
				unsafe { SetTimer(Some(self.window), FLOW, 10, None) };
			}
		} else if let Some(back) = self.surface.back.as_ref().filter(|b| b.dirty) {
			match back.wait() {
				Some(left) => {
					unsafe { SetTimer(Some(self.window), FLOW, (left * 1000.0).ceil() as u32, None) };
				}
				None => self.stir(),
			}
		}
	}

	/// 一直在画的时候系统不送定时器，到点的在这里办。
	fn catch_up(&mut self) {
		let mut message = MSG::default();
		if unsafe { PeekMessageW(&mut message, Some(self.window), WM_TIMER, WM_TIMER, PM_REMOVE) }.as_bool() {
			self.message(WM_TIMER, message.wParam, message.lParam);
		}
	}

	/// 画底下的一层。
	fn paint_below(&mut self) {
		let (window, scale) = (self.window, self.canvas.scale());
		let Some(back) = self.surface.back.as_mut().filter(|b| b.dirty && b.wait().is_none()) else {
			return;
		};
		match back.draw(window, scale) {
			Ok(running) => back.dirty |= running,
			Err(error) => {
				log(format_args!("画不出窗口底下的一层，改用半透明：{error}"));
				self.broken = Some(self.under_all().fill);
				self.dress();
				self.stale = true;
				self.redraw();
			}
		}
	}

	/// 状态变了，要重新搭界面。
	fn changed(&mut self) {
		self.stale = true;
		let title = self.app.title();
		if title != self.title {
			let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(&title)) };
			self.title = title;
		}
		if let Some(due) = self.app.due() {
			unsafe { SetTimer(Some(self.window), TICK, (due * 1000.0).clamp(1.0, 1e9) as u32, None) };
		}
		for wish in WISHES.take() {
			match wish {
				Wish::Close => {
					let _ = unsafe { DestroyWindow(self.window) };
					return;
				}
				Wish::Ask => return self.leave(),
				Wish::Show(how) => {
					let _ = unsafe { PostMessageW(Some(self.window), WM_SYSCOMMAND, WPARAM(match how { SW_MINIMIZE => SC_MINIMIZE, SW_MAXIMIZE => SC_MAXIMIZE, _ => SC_RESTORE } as usize), LPARAM(0)) };
				}
				Wish::Leave(to) => {
					let to = HWND(to as *mut c_void);
					unsafe {
						if IsWindow(Some(to)).as_bool() {
							let _ = SetForegroundWindow(to);
						}
						let _ = DestroyWindow(self.window);
					}
					return;
				}
				Wish::Focus(name) => {
					self.settle();
					if let Some(id) = self.layout.items.iter().find(|i| i.name == name && i.focusable()).map(|i| i.id) {
						self.focus(id, false);
						if let Some(editing) = &mut self.editing {
							editing.editor.select_all();
						}
					}
				}
				Wish::Top => {
					self.settle();
					if let Some(id) = self.main_scroll().map(|s| s.id) {
						self.offsets.insert(id, 0.0);
						self.stale = true;
					}
				}
				Wish::Restyle => self.restyle(),
				Wish::Put(area) => {
					let _ = unsafe { SetWindowPos(self.window, None, area.left, area.top, area.width(), area.height(), SWP_NOZORDER | SWP_NOACTIVATE) };
					self.resized();
				}
				Wish::Reveal(name) => {
					self.settle();
					let wanted = |i: &&Placed<T>| i.name == name || matches!(&i.shape, Shape::Text(w) if w.text == name);
					if let Some((area, clip)) = self.layout.items.iter().find(wanted).map(|i| (i.area, i.clip)) {
						self.bring(area, clip);
					}
				}
				Wish::Center(name) => {
					self.settle();
					if let Some((scroll, area)) = self.main_scroll().zip(self.aimed(&name).map(|i| i.area)) {
						self.scroll_to(scroll.id, scroll.offset + area.middle().1 - scroll.view.middle().1);
					}
				}
			}
		}
		self.fit(false);
		self.redraw();
	}

	/// 搭出整个窗口，穿着外衣的连标题栏。
	fn built(&self) -> Node<T> {
		let view = self.app.view();
		let Some(coat) = &self.coat else {
			return view;
		};
		let icon = COAT.with_borrow(|c| c.as_ref().and_then(|c| c.icon.clone()));
		let p = &self.canvas.palette;
		super::column(vec![coat.bar(&self.title, icon, self.sizable(), maximized(), [p.accent, p.on_accent]), view.growing()])
	}

	fn redraw(&self) {
		self.unsaid.set(true);
		self.fresh.set(true);
		let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
	}

	/// 按最新的状态排好。
	fn settle(&mut self) {
		if !self.stale {
			return;
		}
		self.stale = false;
		let mut view = self.built();
		if let Some(popup) = self.options.popup {
			let (_, height) = natural(&view, self.size.0, &self.canvas);
			let top = popup.top.min(self.size.1 - height).max(0.0);
			self.covered = Area::new(0.0, top, self.size.0, height).shrink([popup.edge; 4]);
			view = super::column(vec![super::space(0.0, top), view]);
		}
		self.layout = lay(view, self.size, &self.canvas, &self.offsets);
		for s in &self.layout.scrolls {
			self.offsets.insert(s.id, s.offset);
		}
		if self.at.focus != 0 && !self.layout.items.iter().any(|i| i.id == self.at.focus && i.focusable()) {
			self.at.focus = 0;
			self.editing = None;
			self.ime(false);
		}
		if let Some(editing) = &mut self.editing
			&& let Some(Shape::Edit(field)) = self.layout.items.iter().find(|i| i.id == editing.id).map(|i| &i.shape)
		{
			editing.editor.replace(&field.text);
		}
		if let Some(open) = &self.open
			&& !self.layout.items.iter().any(|i| i.id == open.id && matches!(i.role, Role::Choose { .. }))
		{
			self.open = None;
		}
		if let Some(mouse) = self.mouse
			&& self.grab == Grab::None
		{
			self.at.hover = self.under(mouse).map_or(0, |i| self.layout.items[i].id);
		}
	}

	/// 高度按内容来的窗口，内容变了跟着变。`center` 是放到屏幕中间。
	fn fit(&mut self, center: bool) {
		if self.options.size.1 > 0.0 || self.options.popup.is_some() || self.options.frame.is_some() {
			return;
		}
		let (_, height) = natural(&self.built(), self.size.0, &self.canvas);
		let wanted = (height * self.canvas.scale()).ceil() as i32;
		let inside = client(self.window);
		if wanted == inside.1 as i32 && !center {
			return;
		}
		unsafe {
			let mut outer = RECT::default();
			let _ = GetWindowRect(self.window, &mut outer);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			let _ = GetMonitorInfoW(MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST), &mut info);
			let most = info.rcWork.bottom - info.rcWork.top;
			// 屏幕矮的时候里面的内容自己滚动，按钮一直看得到。
			let tall = (outer.bottom - outer.top - inside.1 as i32 + wanted).min(if most > 0 { most } else { i32::MAX });
			let top = if center { (outer.top + outer.bottom - tall) / 2 } else { outer.top };
			let _ = SetWindowPos(self.window, None, outer.left, top, outer.right - outer.left, tall, SWP_NOZORDER | SWP_NOACTIVATE);
		}
		self.resized();
	}

	fn resized(&mut self) {
		let size = client(self.window);
		if let Err(error) = self.surface.resize(size) {
			log(format_args!("改窗口画面的大小失败：{error}"));
		}
		let scale = self.canvas.scale();
		self.size = (size.0 as f32 / scale, size.1 as f32 / scale);
		SIZE.set(self.size);
		self.open = None;
		self.stale = true;
	}

	/// 标题栏的深浅和云母背景。
	fn dress(&mut self) {
		if self.options.popup.is_some() {
			return;
		}
		let set = |what: DWMWINDOWATTRIBUTE, value: i32| unsafe { DwmSetWindowAttribute(self.window, what, (&raw const value).cast(), 4) }.is_ok();
		set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(self.canvas.palette.dark));
		if self.bare() {
			set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE as i32);
			self.mica = true;
			let Under { fill, corner } = self.under_all();
			let (window, caption) = (self.window, self.caption());
			if matches!(fill, Fill::Bare | Fill::Acrylic) || self.broken == Some(fill) {
				self.surface.unhang();
			} else {
				self.broken = None;
				match self.surface.hang() {
					Ok(back) => {
						back.caption = caption;
						back.wear(fill, corner, window);
					}
					Err(error) => {
						log(format_args!("建不了窗口底下的一层：{error}"));
						self.broken = Some(fill);
					}
				}
			}
			self.fit_under();
			return;
		}
		// 2 是云母，1 是不要背景。
		let wanted = !self.canvas.palette.contrast;
		// Windows 10 没有云母，画普通的底色。
		let set = !pretend_old() && set(DWMWA_SYSTEMBACKDROP_TYPE, if wanted { 2 } else { 1 });
		let edges = if wanted && set { MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 } } else { MARGINS::default() };
		self.mica = wanted && set && unsafe { DwmExtendFrameIntoClientArea(self.window, &edges) }.is_ok();
	}

	/// 系统的圆角和亚克力，跟着底下现在有没有画面。
	fn fit_under(&mut self) {
		let Under { fill, corner } = self.under_all();
		let shown = self.surface.back.as_ref().map(Backdrop::shown).unwrap_or_default();
		let acrylic = match fill {
			_ if self.broken == Some(fill) => false,
			Fill::Bare | Fill::Paper(_) => false,
			Fill::Acrylic => true,
			Fill::Frost(..) => shown == Shown::Nothing,
			// 玻璃拖动时会变形，边上露出来的是亚克力。
			Fill::Glass(_) => true,
		};
		let set = |what: DWMWINDOWATTRIBUTE, value: i32| unsafe { DwmSetWindowAttribute(self.window, what, (&raw const value).cast(), 4) }.is_ok();
		// 1 是直角，2 是大圆角，3 是小圆角，大的是 8，自己裁的不能比它大。边线自己画。
		set(DWMWA_WINDOW_CORNER_PREFERENCE, if corner <= 0.0 { 1 } else if corner <= 4.0 { 3 } else { 2 });
		// 3 是亚克力。没有这个接口的系统上，透过自己画的半透明底色直接看到后面。
		let set = !pretend_old() && set(DWMWA_SYSTEMBACKDROP_TYPE, if acrylic { 3 } else { 1 });
		let edge = if acrylic && set { -1 } else { 0 };
		let _ = unsafe { DwmExtendFrameIntoClientArea(self.window, &MARGINS { cxLeftWidth: edge, cxRightWidth: edge, cyTopHeight: edge, cyBottomHeight: edge }) };
		if let Err(error) = self.surface.round(corner * self.canvas.scale()) {
			log(format_args!("裁不了窗口的圆角：{error}"));
		}
		CORNER.set(corner);
		// 模糊的壁纸要是有，早就读出来了。
		let failed = self.broken == Some(fill) || matches!(fill, Fill::Paper(_)) && shown == Shown::Nothing;
		SHOWN.set(if failed { Shown::Failed } else { shown });
	}

	/// 画面坏了，换一套新的。
	fn revive(&mut self, why: &str) {
		let time = now();
		// 一建好就坏的，不要一直连着建。
		let soon = !self.dead && self.revived.0 > 0 && time - self.revived.1 < f64::from(TRY_AGAIN) / 1000.0;
		let made = if soon {
			Err(Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED))
		} else {
			self.surface.take_down();
			let shared = self.shared.as_ref();
			Surface::new(self.window, client(self.window), shared, self.options.video).and_then(|s| Ok((canvas_on(&s, shared, self.canvas.palette.clone(), self.canvas.scale())?, s)))
		};
		match made {
			Ok((canvas, surface)) => {
				(self.canvas, self.surface, self.dead) = (canvas, surface, false);
				self.revived = (self.revived.0 + 1, time);
				log(format_args!("窗口的画面重建好了，用了 {:.0} 毫秒：{why}", (now() - time) * 1000.0));
				self.dress();
				self.app.renewed();
				self.changed();
				self.redraw();
			}
			Err(error) => {
				if !self.dead {
					log(format_args!("建不出新的画面，等会儿再试：{why}，{error}"));
				}
				self.dead = true;
				// 共用主程序的设备时，等它换好设备再开新的窗口。
				if self.shared.is_none() {
					unsafe { SetTimer(Some(self.window), REVIVE, TRY_AGAIN, None) };
				}
			}
		}
	}

	fn paint(&mut self) {
		if self.dead {
			return;
		}
		self.settle();
		self.paint_below();
		self.fresh.set(false);
		let result = (|| unsafe {
			if std::mem::take(&mut self.fail) {
				return Err(Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED));
			}
			let surface: IDXGISurface = self.surface.chain.GetBuffer(0)?;
			let popup = self.options.popup.is_some();
			self.draw(&surface, self.mica || popup)?;
			// 浮着的一块和分区的动画用同一个线程，不能停下来等刷新。
			self.surface.chain.Present(u32::from(!popup), DXGI_PRESENT(0)).ok()?;
			self.surface.composition.Commit()
		})();
		if let Err(error) = result {
			self.revive(&format!("画窗口失败，{error}"));
		}
	}

	fn draw(&mut self, surface: &IDXGISurface, bare: bool) -> Result<()> {
		let scale = self.canvas.scale();
		let Some((open, coat)) = self.open.as_ref().zip(self.coat.as_ref()).filter(|(_, c)| c.fading) else {
			if self.open.is_none() && let Some(back) = &mut self.surface.back {
				back.forget_list();
			}
			return self.canvas.frame(surface, || {
				self.draw_face(bare)?;
				self.draw_top(None)
			});
		};
		// 玻璃的下拉列表折射的是画好的界面，要分两次画。
		let (area, corner) = (self.canvas.snapped(open.area), coat.list.0);
		self.canvas.frame(surface, || self.draw_face(bare))?;
		let px = |v: f32| (v * scale).round() as i32;
		let place = Rect { left: px(area.x), top: px(area.y), right: px(area.right()), bottom: px(area.bottom()) };
		let lens = match &mut self.surface.back {
			Some(back) => back.lens(&surface.cast::<ID3D11Texture2D>()?, place, corner, scale)?,
			None => None,
		};
		let lens = lens.map(|l| self.canvas.wrap(&l)).transpose()?;
		self.canvas.frame(surface, || self.draw_top(lens.as_ref()))
	}

	/// 界面里除了浮在最上面的。
	fn draw_face(&self, bare: bool) -> Result<()> {
		let c = &self.canvas;
		let all = Area::new(0.0, 0.0, self.size.0, self.size.1);
		{
			c.clear((!bare).then_some(c.palette.base));
			if let Some(coat) = &self.coat {
				coat.lay(c, all)?;
			}
			let attention = Attention { focus: if self.editing.is_some() || self.focused_keys() { self.at.focus } else { 0 }, ..self.at };
			for item in &self.layout.items {
				if let (Shape::Edit(field), Some(editing)) = (&item.shape, self.editing.as_ref().filter(|e| e.id == item.id)) {
					// 先画空的框，再画正在编辑的内容。
					c.clipped(item.clip, || {
						c.item(&Placed { shape: Shape::Edit(Box::new(Field { text: String::new(), hint: if editing.editor.units() == 0 { field.hint.clone() } else { String::new() }, ..(**field).clone() })), role: Role::None, name: String::new(), tip: None, ..*item }, &attention)?;
						self.draw_editing(editing, field, item.area)
					})?;
				} else {
					c.item(item, &attention)?;
				}
			}
			for s in &self.layout.scrolls {
				self.draw_bar(s);
			}
			if self.ring
				&& self.editing.is_none()
				&& let Some(item) = self.layout.items.iter().find(|i| i.id == self.at.focus)
			{
				c.clipped(item.clip.inflate(4.0), || {
					c.focus(item.area, item.corner);
					Ok(())
				})?;
			}
			if let Some(item) = self.app.ringed().and_then(|name| self.aimed(name)) {
				c.clipped(item.clip, || {
					c.halo(item.area.shrink([-4.0, -3.0, -4.0, -3.0]));
					Ok(())
				})?;
			}
			if let Some(coat) = &self.coat {
				coat.edge(c, all, self.surface.corner / c.scale());
			}
			Ok(())
		}
	}

	/// 下拉列表和提示。
	fn draw_top(&self, glass: Option<&ID2D1Bitmap1>) -> Result<()> {
		let c = &self.canvas;
		{
			self.draw_list(glass)?;
			if let Some((text, at)) = &self.tip {
				let words = Words::new(&**text, 12.0);
				let (width, height) = c.text(&words, 300.0);
				let (width, height) = (width + 20.0, height + 16.0);
				let x = at.0.min(self.size.0 - width - 6.0).max(6.0);
				let y = if at.1 + 20.0 + height > self.size.1 - 6.0 { at.1 - height - 6.0 } else { at.1 + 20.0 };
				let area = Area::new(x, y, width, height);
				c.popup(area, 4.0);
				c.words(&words, area.shrink([10.0, 7.0, 9.0, 0.0]), c.palette.text)?;
			}
			Ok(())
		}
	}

	fn focused_keys(&self) -> bool {
		self.layout.items.iter().any(|i| i.id == self.at.focus && matches!(i.role, Role::Keys { .. }))
	}

	/// 鼠标下面能点的，从最上面找起。
	fn under(&self, (x, y): (f32, f32)) -> Option<usize> {
		self.layout.items.iter().rposition(|i| (!matches!(i.role, Role::None) || i.tip.is_some()) && i.visible().contains(x, y))
	}

	fn index(&self, id: u64) -> Option<usize> {
		self.layout.items.iter().position(|i| i.id == id && !matches!(i.role, Role::None))
	}

	fn hover(&mut self, id: u64) {
		if self.at.hover != id {
			self.at.hover = id;
			self.redraw();
		}
	}

	/// 鼠标在现在的位置该用哪种指针。
	fn wanted_pointer(&self) -> PCWSTR {
		// 展开的下拉列表盖在上面，点别处也只是收起它。
		let Some(mouse) = self.mouse.filter(|_| self.open.is_none()) else {
			return IDC_ARROW;
		};
		let over = self.under(mouse).map(|i| &self.layout.items[i]).filter(|i| i.enabled);
		self.app.cursor(mouse, over.map(|i| i.sort)).or_else(|| over?.pointer).unwrap_or_else(|| match over.map(|i| (&i.shape, i.sort)) {
			Some((Shape::Edit(_), _)) => IDC_IBEAM,
			Some((_, Sort::Link)) => IDC_HAND,
			_ => IDC_ARROW,
		})
	}

	fn point(&mut self) {
		self.pointer = self.wanted_pointer();
		let _ = unsafe { SetCursor(LoadCursorW(None, self.pointer).ok()) };
	}

	fn moved(&mut self, to: (f32, f32)) {
		self.passed(to);
		// 按着的时候不换，选字、拖滑块时鼠标会离开原来那一块。
		if self.grab == Grab::None {
			self.point();
		}
	}

	fn passed(&mut self, to: (f32, f32)) {
		self.mouse = Some(to);
		self.settle();
		match self.grab {
			Grab::Slide(id) => return self.slide(id, to.0, false),
			Grab::Touch(id) => return self.touch(id, to, Phase::Move),
			Grab::Select(id) => {
				let place = self.edit_place(id, to);
				if let (Some(editing), Some(at)) = (&mut self.editing, place) {
					editing.editor.put(at, true);
					self.caret_moved();
				}
				return;
			}
			Grab::Bar(id, from) => {
				if let Some(s) = self.layout.scrolls.iter().find(|s| s.id == id).copied() {
					let (track, thumb) = bar(&s);
					let part = (to.1 - from - track.y) / (track.height - thumb.height).max(1.0);
					self.scroll_to(id, part.clamp(0.0, 1.0) * s.furthest());
				}
				return;
			}
			Grab::None | Grab::Press(_) => {}
		}
		if let Some(open) = &mut self.open {
			let at = open.area.contains(to.0, to.1).then(|| ((to.1 - open.area.y - LIST_EDGE + open.offset) / ROW).floor() as usize);
			if at.is_some() && at != open.at {
				open.at = at;
				self.redraw();
			}
			return;
		}
		let found = self.under(to).map_or(0, |i| self.layout.items[i].id);
		if found != self.at.hover {
			self.hide_tip();
			let tip = self.under(to).is_some_and(|i| self.layout.items[i].tip.is_some());
			if tip {
				unsafe { SetTimer(Some(self.window), TIP, TIP_DELAY, None) };
			}
			self.hover(found);
		}
		let touched = if self.grab == Grab::None && self.index(found).is_some_and(|i| matches!(self.layout.items[i].role, Role::Touch(_))) { found } else { 0 };
		self.pass_over(touched, to);
		if touched != 0 {
			// 自己画的一块里，鼠标下面的东西换了，提示也跟着换。
			self.settle();
			let tip = self.index(touched).and_then(|i| self.layout.items[i].tip.clone());
			if tip != self.hint {
				self.hide_tip();
				if tip.is_some() {
					unsafe { SetTimer(Some(self.window), TIP, TIP_DELAY, None) };
				}
				self.hint = tip;
			}
		}
		// 滚动条在鼠标靠近时变宽。
		if self.layout.scrolls.iter().any(|s| s.furthest() > 0.0 && (to.0 - s.view.right() + BAR).abs() < 2.0 * BAR) {
			self.redraw();
		}
	}

	fn pressed(&mut self, at: (f32, f32), extend: bool) {
		self.seized(at, extend);
		// 按住以后鼠标归这个窗口，系统不再来问用哪种指针，要自己换。
		self.point();
	}

	fn seized(&mut self, at: (f32, f32), extend: bool) {
		self.settle();
		self.hide_tip();
		self.mouse = Some(at);
		if let Some(open) = &self.open {
			if open.area.contains(at.0, at.1) {
				self.grab = Grab::Press(open.id);
			} else {
				self.close_list();
			}
			return;
		}
		if let Some(s) = self.layout.scrolls.iter().rev().find(|s| s.furthest() > 0.0 && bar(s).0.contains(at.0, at.1)).copied() {
			let (_, thumb) = bar(&s);
			if at.1 >= thumb.y && at.1 < thumb.bottom() {
				self.grab = Grab::Bar(s.id, at.1 - thumb.y);
			} else {
				let page = s.view.height * 0.9;
				self.scroll_to(s.id, s.offset + if at.1 < thumb.y { -page } else { page });
			}
			return;
		}
		let Some(found) = self.under(at).filter(|&i| self.layout.items[i].enabled) else {
			return;
		};
		let item = &self.layout.items[found];
		let (id, focusable) = (item.id, item.focusable());
		let role = item.role.clone();
		if focusable {
			self.focus(id, false);
		}
		match role {
			Role::None => return,
			Role::Slide { .. } => {
				self.grab = Grab::Slide(id);
				self.slide(id, at.0, false);
			}
			Role::Touch(_) => {
				self.grab = Grab::Touch(id);
				self.count_click(at);
				self.touch(id, at, Phase::Down);
			}
			Role::Write { .. } => {
				self.grab = Grab::Select(id);
				self.count_click(at);
				let (count, place) = (self.clicks.0, self.edit_place(id, at));
				if let (Some(editing), Some(place)) = (&mut self.editing, place) {
					match count {
						2 => editing.editor.select_word(place),
						3 => editing.editor.select_all(),
						_ => editing.editor.put(place, extend),
					}
				}
				self.caret_moved();
			}
			Role::Press(_) | Role::Choose { .. } | Role::Keys { .. } => self.grab = Grab::Press(id),
		}
		self.at.pressed = id;
		self.redraw();
	}

	/// 数一数连着点了几下。
	fn count_click(&mut self, at: (f32, f32)) {
		let time = unsafe { GetMessageTime() };
		let near = (self.clicks.1.0 - at.0).abs() < 4.0 && (self.clicks.1.1 - at.1).abs() < 4.0 && time.wrapping_sub(self.clicks.2) < unsafe { GetDoubleClickTime() } as i32;
		self.clicks = (if near { self.clicks.0 % 3 + 1 } else { 1 }, at, time);
	}

	fn released(&mut self, at: (f32, f32)) {
		self.settle();
		let grab = std::mem::replace(&mut self.grab, Grab::None);
		self.at.pressed = 0;
		self.redraw();
		match grab {
			Grab::Press(id) => {
				if let Some(open) = &self.open {
					if open.area.contains(at.0, at.1) {
						self.choose_open();
					}
				} else if self.index(id).is_some_and(|i| self.under(at).is_some_and(|u| self.layout.items[u].id == self.layout.items[i].id)) {
					self.activate(id);
				}
			}
			Grab::Slide(id) => self.slide(id, at.0, true),
			Grab::Touch(id) => self.touch(id, at, Phase::Up),
			Grab::Select(_) | Grab::Bar(..) | Grab::None => {}
		}
		self.moved(at);
	}

	/// 按着的时候被别的窗口打断了。
	fn let_go(&mut self) {
		match std::mem::replace(&mut self.grab, Grab::None) {
			Grab::Slide(id) => {
				if let Some((x, _)) = self.mouse {
					self.slide(id, x, true);
				}
			}
			Grab::Touch(id) => {
				if let Some(at) = self.mouse {
					self.touch(id, at, Phase::Up);
				}
			}
			_ => {}
		}
		if self.at.pressed != 0 {
			self.at.pressed = 0;
			self.redraw();
		}
	}

	/// 点了或者用键盘按了一个控件。
	fn activate(&mut self, id: u64) {
		let Some(item) = self.index(id).map(|i| &self.layout.items[i]) else {
			return;
		};
		match item.role.clone() {
			Role::Press(act) => {
				act(&mut self.app);
				self.changed();
			}
			Role::Choose { items, chosen, .. } => {
				let widest = items.iter().map(|i| self.canvas.text(&Words { wrap: false, family: i.family.clone(), ..Words::new(&*i.text, 12.0) }, f32::INFINITY).0).fold(0.0, f32::max);
				let area = item.area;
				let width = (widest + 36.0).max(area.width).min(self.size.0 - 12.0);
				let wanted = items.len() as f32 * ROW + 2.0 * LIST_EDGE;
				let (below, above) = (self.size.1 - area.bottom() - 8.0, area.y - 8.0);
				let room = if wanted <= below || below >= above { below } else { above };
				let height = wanted.min(room.max(3.0 * ROW)).min(420.0);
				let y = if wanted <= below || below >= above { area.bottom() + 2.0 } else { area.y - height - 2.0 };
				let x = area.x.min(self.size.0 - width - 6.0).max(6.0);
				let mut open = Open { id, at: chosen, area: Area::new(x, y.max(4.0), width, height), offset: 0.0 };
				open.show(items.len());
				self.open = Some(open);
				self.redraw();
			}
			_ => {}
		}
	}

	fn close_list(&mut self) {
		if self.open.take().is_some() {
			self.redraw();
		}
	}

	/// 选中下拉列表里停着的一项。
	fn choose_open(&mut self) {
		let Some(open) = self.open.take() else {
			return;
		};
		self.redraw();
		let Some(at) = open.at else {
			return;
		};
		if let Some(Role::Choose { items, act, .. }) = self.index(open.id).map(|i| self.layout.items[i].role.clone())
			&& items.get(at).is_some_and(|i| !i.disabled)
		{
			act(&mut self.app, at);
			self.changed();
		}
	}

	fn slide(&mut self, id: u64, x: f32, done: bool) {
		if let Some(item) = self.index(id).map(|i| &self.layout.items[i])
			&& let Role::Slide { range, value, act } = item.role.clone()
		{
			let to = slid(&range, item.area, x);
			if to != value || done {
				act(&mut self.app, (to, done));
				self.changed();
			}
		}
	}

	/// 告诉自己处理鼠标的控件：鼠标从它上面移过，或者移走了。
	fn pass_over(&mut self, id: u64, at: (f32, f32)) {
		let before = std::mem::replace(&mut self.over, id);
		if before != 0 && before != id {
			self.touch(before, at, Phase::Leave);
		}
		if id != 0 {
			self.touch(id, at, Phase::Hover);
		}
	}

	fn touch(&mut self, id: u64, (x, y): (f32, f32), phase: Phase) {
		self.settle();
		PLACES.set(self.layout.items.iter().filter(|i| !i.name.is_empty()).map(|i| (i.name.clone(), i.area)).collect());
		if let Some(item) = self.index(id).map(|i| &self.layout.items[i])
			&& let Role::Touch(act) = item.role.clone()
		{
			let area = item.area;
			act(&mut self.app, Touch { phase, x: x - area.x, y: y - area.y, area, clicks: self.clicks.0, shift: down(VK_SHIFT), control: down(VK_CONTROL) });
			self.changed();
		}
	}

	fn turn(&mut self, turn: &Turn) {
		self.settle();
		self.hide_tip();
		if self.open.is_none() && self.app.wheel(turn) {
			self.changed();
		} else if !turn.across {
			self.roll(turn.at, -turn.notches * Turn::step(320.0).min(320.0));
		}
	}

	fn roll(&mut self, (x, y): (f32, f32), by: f32) {
		self.settle();
		self.hide_tip();
		if let Some(open) = &mut self.open {
			if let Some(Role::Choose { items, .. }) = self.layout.items.iter().find(|i| i.id == open.id && !matches!(i.role, Role::None)).map(|i| &i.role) {
				let furthest = (items.len() as f32 * ROW + 2.0 * LIST_EDGE - open.area.height).max(0.0);
				open.offset = (open.offset + by).clamp(0.0, furthest);
				self.redraw();
			}
			return;
		}
		// 里面的滚到头了，外面的接着滚。
		let found = self.layout.scrolls.iter().find(|s| s.view.contains(x, y) && if by > 0.0 { s.offset < s.furthest() } else { s.offset > 0.0 }).copied();
		if let Some(s) = found {
			self.wheel += by;
			let whole = self.canvas.snap(self.wheel);
			self.wheel -= whole;
			self.scroll_to(s.id, s.offset + whole);
			if let Some(mouse) = self.mouse {
				self.moved(mouse);
			}
		}
	}

	fn scroll_to(&mut self, id: u64, to: f32) {
		if let Some(s) = self.layout.scrolls.iter().find(|s| s.id == id) {
			self.offsets.insert(id, to.clamp(0.0, s.furthest()));
			self.stale = true;
			self.redraw();
		}
	}

	/// 最大的一块滚动区。
	fn main_scroll(&self) -> Option<Scrolled> {
		self.layout.scrolls.iter().max_by(|a, b| (a.view.width * a.view.height).total_cmp(&(b.view.width * b.view.height))).copied()
	}

	/// 主要的滚动区里叫这个名字的，先找控件，没有再找文字。
	fn aimed(&self, name: &str) -> Option<&Placed<T>> {
		let view = self.main_scroll()?.view.inflate(0.5);
		let inside = |i: &&Placed<T>| i.clip.x >= view.x && i.clip.right() <= view.right() && i.clip.y >= view.y && i.clip.bottom() <= view.bottom();
		let live = |i: &&Placed<T>| i.name == name && !matches!(i.role, Role::None);
		let items = || self.layout.items.iter().filter(inside);
		items().find(live).or_else(|| items().find(|i| matches!(&i.shape, Shape::Text(w) if w.text == name)))
	}

	/// 滚到看得见这一块。
	fn bring(&mut self, area: Area, clip: Area) {
		let Some(s) = self.layout.scrolls.iter().find(|s| s.view == clip).copied() else {
			return;
		};
		let over = (area.bottom() + 12.0 - s.view.bottom()).max(0.0);
		let under = (s.view.y + 12.0 - area.y).max(0.0);
		if over > 0.0 || under > 0.0 {
			self.scroll_to(s.id, s.offset + if under > 0.0 { -under } else { over });
		}
	}

	/// 焦点移过去。`ring` 是键盘走过来的，要画框，还要滚到看得见。
	fn focus(&mut self, id: u64, ring: bool) {
		if self.at.focus != id {
			let before = self.index(self.at.focus).map(|i| self.layout.items[i].role.clone());
			self.at.focus = id;
			self.editing = None;
			if let Some(Role::Write { left: Some(left), .. }) = before {
				left(&mut self.app);
				self.changed();
				self.settle();
			}
			let field = self.index(id).and_then(|i| match (&self.layout.items[i].role, &self.layout.items[i].shape) {
				(Role::Write { .. }, Shape::Edit(field)) => Some(field.clone()),
				_ => None,
			});
			self.ime(field.as_ref().is_some_and(|f| !f.fixed && !f.secret));
			if let Some(field) = field {
				let mut editor = Editor::new(&field.text, field.lines > 1, field.limit);
				if ring {
					editor.select_all();
				}
				self.editing = Some(Editing { id, editor, scroll: 0.0, lit: true });
				self.caret_moved();
			}
			self.blink(true);
			self.note_recording(true);
			let name = self.index(id).map_or(String::new(), |i| self.layout.items[i].name.clone());
			if self.app.focused(&name) {
				self.changed();
			}
		}
		self.ring = ring;
		if ring && let Some(item) = self.index(id).map(|i| &self.layout.items[i]) {
			self.bring(item.area, item.clip);
		}
		self.redraw();
	}

	/// 焦点到了或者离开了录快捷键的框，`active` 是窗口在前台。
	fn note_recording(&mut self, active: bool) {
		let on = active && self.focused_keys();
		if std::mem::replace(&mut self.recording, on) != on {
			self.app.recording(on);
		}
	}

	/// 走到下一个能用键盘操作的。
	fn step(&mut self, back: bool) {
		let mut order: Vec<u64> = Vec::new();
		let chosen = self.layout.items.iter().any(|i| i.sort == Sort::Item(true) && i.focusable());
		for item in self.layout.items.iter().filter(|i| i.focusable() && !(chosen && i.sort == Sort::Item(false))) {
			if !order.contains(&item.id) {
				order.push(item.id);
			}
		}
		let count = order.len();
		if count == 0 {
			return;
		}
		let next = match order.iter().position(|&i| i == self.at.focus) {
			Some(at) => (at + if back { count - 1 } else { 1 }) % count,
			None if back => count - 1,
			None => 0,
		};
		self.focus(order[next], true);
	}

	/// 返回有没有用上。
	fn key(&mut self, stroke: Stroke) -> bool {
		self.settle();
		self.hide_tip();
		if self.app.intercept(stroke) {
			self.changed();
			return true;
		}
		let code = VIRTUAL_KEY(stroke.code);
		if self.open.is_some() {
			return self.list_key(code);
		}
		let found = self.index(self.at.focus).filter(|&i| self.layout.items[i].enabled);
		if let Some(item) = found.map(|i| &self.layout.items[i]) {
			let (id, sort) = (item.id, item.sort);
			let used = match item.role.clone() {
				Role::Write { enter, .. } => self.edit_key(stroke, enter),
				Role::Keys { act } => {
					let modifier = matches!(code, VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN | VK_LCONTROL | VK_RCONTROL | VK_LSHIFT | VK_RSHIFT | VK_LMENU | VK_RMENU);
					let walking = code == VK_TAB && !stroke.control && !stroke.alt && !stroke.win;
					if walking || code == VK_F4 && stroke.alt {
						false
					} else {
						if !modifier {
							act(&mut self.app, Hotkey { control: stroke.control, alt: stroke.alt, shift: stroke.shift, win: stroke.win, key: stroke.code });
							self.changed();
						}
						true
					}
				}
				Role::Slide { range, value, act } => {
					let to = match code {
						VK_LEFT | VK_DOWN => value - range.step,
						VK_RIGHT | VK_UP => value + range.step,
						VK_PRIOR => value + range.step * 5.0,
						VK_NEXT => value - range.step * 5.0,
						VK_HOME => range.from,
						VK_END => range.to,
						_ => f64::NAN,
					};
					if !to.is_nan() {
						act(&mut self.app, (stepped(&range, to), true));
						self.changed();
					}
					!to.is_nan()
				}
				Role::Choose { items, chosen, act } => match code {
					VK_F4 if !stroke.alt => {
						self.activate(id);
						true
					}
					VK_SPACE | VK_RETURN => {
						self.activate(id);
						true
					}
					VK_DOWN | VK_UP if stroke.alt => {
						self.activate(id);
						true
					}
					VK_DOWN | VK_UP => {
						let to = beside(&items, chosen, code == VK_UP);
						if to != chosen
							&& let Some(to) = to
						{
							act(&mut self.app, to);
							self.changed();
						}
						true
					}
					_ => false,
				},
				Role::Press(_) => match (code, sort) {
					(VK_SPACE, _) | (VK_RETURN, Sort::Button | Sort::Link | Sort::Item(_) | Sort::Tab(_)) => {
						self.activate(id);
						true
					}
					(VK_UP | VK_DOWN, Sort::Item(_)) | (VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT, Sort::Radio(_) | Sort::Tab(_)) => {
						self.neighbor(id, matches!(code, VK_UP | VK_LEFT));
						true
					}
					_ => false,
				},
				Role::None | Role::Touch(_) => false,
			};
			if used {
				return true;
			}
		}
		if code == VK_TAB && !stroke.control && !stroke.alt {
			self.step(stroke.shift);
			return true;
		}
		if self.app.key(stroke) {
			self.changed();
			return true;
		}
		if stroke.control || stroke.alt || stroke.win {
			return false;
		}
		let Some(s) = self.main_scroll() else {
			return false;
		};
		let to = match code {
			VK_UP => s.offset - 16.0,
			VK_DOWN => s.offset + 16.0,
			VK_PRIOR => s.offset - s.view.height * 0.9,
			VK_NEXT => s.offset + s.view.height * 0.9,
			VK_HOME => 0.0,
			VK_END => s.furthest(),
			_ => return false,
		};
		self.scroll_to(s.id, to);
		true
	}

	/// 在同一组单选、导航或者标签里走到旁边的一个，并且选中它。
	fn neighbor(&mut self, id: u64, back: bool) {
		let same = |a: Sort, b: Sort| std::mem::discriminant(&a) == std::mem::discriminant(&b);
		let Some(at) = self.index(id) else {
			return;
		};
		let sort = self.layout.items[at].sort;
		// 中间隔着别的控件就不是一组。
		let live = |i: &&Placed<T>| i.focusable();
		let next = if back { self.layout.items[..at].iter().rev().find(live) } else { self.layout.items[at + 1..].iter().find(live) };
		if let Some(next) = next.filter(|n| same(n.sort, sort)).map(|n| n.id) {
			self.focus(next, true);
			self.activate(next);
		}
	}

	fn list_key(&mut self, code: VIRTUAL_KEY) -> bool {
		let Some(open) = &mut self.open else {
			return false;
		};
		let Some(Role::Choose { items, .. }) = self.layout.items.iter().find(|i| i.id == open.id && !matches!(i.role, Role::None)).map(|i| &i.role) else {
			return false;
		};
		match code {
			VK_ESCAPE | VK_TAB | VK_F4 => self.close_list(),
			VK_RETURN | VK_SPACE => self.choose_open(),
			VK_UP | VK_DOWN | VK_HOME | VK_END => {
				open.at = match code {
					VK_HOME => beside(items, None, false),
					VK_END => beside(items, None, true),
					_ => beside(items, open.at, code == VK_UP),
				};
				open.show(items.len());
				self.redraw();
			}
			_ => {}
		}
		true
	}

	fn show_tip(&mut self) {
		if let Some(at) = self.mouse
			&& let Some(tip) = self.under(at).and_then(|i| self.layout.items[i].tip.clone())
		{
			self.tip = Some((tip, at));
			self.redraw();
		}
	}

	fn hide_tip(&mut self) {
		let _ = unsafe { KillTimer(Some(self.window), TIP) };
		if self.tip.take().is_some() {
			self.redraw();
		}
	}

	fn draw_bar(&self, s: &Scrolled) {
		if s.furthest() <= 0.0 {
			return;
		}
		let (track, thumb) = bar(s);
		let near = self.grab_bar() == Some(s.id) || self.mouse.is_some_and(|(x, y)| track.contains(x, y));
		let width = if near { 6.0 } else { 2.0 };
		let area = Area { x: track.right() - 3.0 - width, width, ..thumb };
		self.canvas.fill(area, width / 2.0, self.canvas.palette.strong);
	}

	fn grab_bar(&self) -> Option<u64> {
		if let Grab::Bar(id, _) = self.grab { Some(id) } else { None }
	}

	fn draw_list(&self, glass: Option<&ID2D1Bitmap1>) -> Result<()> {
		let Some(open) = &self.open else {
			return Ok(());
		};
		let Some(Role::Choose { items, chosen, .. }) = self.index(open.id).map(|i| &self.layout.items[i].role) else {
			return Ok(());
		};
		let (c, p) = (&self.canvas, &self.canvas.palette);
		match &self.coat {
			Some(coat) => coat.sheet(c, open.area, glass)?,
			None => c.popup(open.area, 8.0),
		}
		c.clipped(open.area.shrink([1.0; 4]), || {
			for (i, item) in items.iter().enumerate() {
				let slot = Area::new(open.area.x + LIST_EDGE, open.area.y + LIST_EDGE + i as f32 * ROW - open.offset, open.area.width - 2.0 * LIST_EDGE, ROW - 2.0);
				if slot.bottom() < open.area.y || slot.y > open.area.bottom() {
					continue;
				}
				let on = *chosen == Some(i);
				if on || open.at == Some(i) && !item.disabled {
					c.fill(slot, 4.0, p.subtle[0]);
				}
				if on {
					c.fill(Area::new(slot.x, slot.y + slot.height / 2.0 - 8.0, 3.0, 16.0), 1.5, p.accent);
				}
				let words = Words { wrap: false, trim: true, family: item.family.clone(), ..Words::new(&*item.text, 12.0) };
				c.line(&words, slot.shrink([10.0, 0.0, 6.0, 0.0]), if item.disabled { p.disabled } else { p.text })?;
			}
			let content = items.len() as f32 * ROW + 2.0 * LIST_EDGE;
			if content > open.area.height + 0.5 {
				let height = open.area.height * open.area.height / content;
				let y = open.area.y + open.offset * open.area.height / content;
				c.fill(Area::new(open.area.right() - 5.0, y + 2.0, 2.0, height - 4.0), 1.0, p.strong);
			}
			Ok(())
		})
	}

	// 文本框

	fn blink(&mut self, on: bool) {
		unsafe {
			if on && self.editing.is_some() {
				SetTimer(Some(self.window), BLINK, GetCaretBlinkTime().clamp(100, 60_000), None);
			} else {
				let _ = KillTimer(Some(self.window), BLINK);
			}
		}
		if let Some(editing) = &mut self.editing {
			editing.lit = on;
		}
	}

	/// 只在能输入的文本框里开输入法。
	fn ime(&self, on: bool) {
		unsafe {
			if on {
				let _ = ImmAssociateContextEx(self.window, HIMC::default(), IACE_DEFAULT);
			} else {
				ImmAssociateContext(self.window, HIMC::default());
			}
		}
	}

	fn field(&self, id: u64) -> Option<(&Field, Area)> {
		self.layout.items.iter().find_map(|i| match &i.shape {
			Shape::Edit(field) if i.id == id => Some((&**field, i.area)),
			_ => None,
		})
	}

	/// 正在编辑的文字怎么排，和左上角画在哪里。
	fn lay_editing(&self, editing: &Editing, field: &Field, area: Area) -> Result<(windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, Area)> {
		let room = field_room(field, area);
		let shown = if field.secret { secret(editing.editor.units()) } else { editing.editor.text() };
		let mut words = field_words(field, shown);
		let (width, height) = self.canvas.text(&words, if field.lines > 1 { room.width } else { f32::INFINITY });
		if width > room.width {
			words.align = Align::Start;
		}
		let layout = self.canvas.layout(&words, room.width)?;
		let at = if field.lines > 1 { Area { y: room.y - editing.scroll, height, ..room } } else { Area { x: room.x - editing.scroll, y: room.y + (room.height - height) / 2.0, height, ..room } };
		Ok((layout, at))
	}

	/// 光标在哪里，相对窗口。
	fn caret(&self) -> Option<Area> {
		let editing = self.editing.as_ref()?;
		let (field, area) = self.field(editing.id)?;
		let (layout, at) = self.lay_editing(editing, field, area).ok()?;
		let (mut x, mut y) = (0.0, 0.0);
		let mut m = Default::default();
		unsafe { layout.HitTestTextPosition(editing.editor.caret() as u32, false, &mut x, &mut y, &mut m).ok()? };
		Some(Area::new(at.x + x, at.y + y, 1.0, m.height))
	}

	/// 光标动过，滚到看得见，让它亮着，输入法的窗口也跟过去。
	fn caret_moved(&mut self) {
		if let (Some(caret), Some((multi, room))) = (self.caret(), self.editing.as_ref().and_then(|e| self.field(e.id)).map(|(f, a)| (f.lines > 1, field_room(f, a)))) {
			let (from, to, low, high) = if multi { (caret.y, caret.bottom(), room.y, room.bottom()) } else { (caret.x, caret.x + 1.0, room.x, room.right()) };
			let by = if from < low { from - low } else { (to - high).max(0.0) };
			let editing = self.editing.as_mut().expect("刚看过有");
			editing.scroll = (editing.scroll + by).max(0.0);
			editing.lit = true;
			unsafe { SetTimer(Some(self.window), BLINK, GetCaretBlinkTime().clamp(100, 60_000), None) };
			self.place_composition();
		}
		self.redraw();
	}

	fn place_composition(&self) {
		let Some(caret) = self.caret() else {
			return;
		};
		let px = |v: f32| (v * self.canvas.scale()).round() as i32;
		unsafe {
			let context = ImmGetContext(self.window);
			if context.is_invalid() {
				return;
			}
			let form = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x: px(caret.x), y: px(caret.y) }, ..Default::default() };
			let _ = ImmSetCompositionWindow(context, &form);
			let mut font = windows::Win32::Graphics::Gdi::LOGFONTW { lfHeight: -px(self.editing.as_ref().and_then(|e| self.field(e.id)).map_or(12.0, |(f, _)| field_size(f))), ..Default::default() };
			for (to, unit) in font.lfFaceName.iter_mut().take(31).zip(self.canvas.palette.font.encode_utf16()) {
				*to = unit;
			}
			let _ = ImmSetCompositionFontW(context, &font);
			let _ = ImmReleaseContext(self.window, context);
		}
	}

	/// 鼠标点在第几个字前面。
	fn edit_place(&self, id: u64, (x, y): (f32, f32)) -> Option<usize> {
		let editing = self.editing.as_ref().filter(|e| e.id == id)?;
		let (field, area) = self.field(id)?;
		let (layout, at) = self.lay_editing(editing, field, area).ok()?;
		let (mut trailing, mut inside) = (BOOL::default(), BOOL::default());
		let mut m = Default::default();
		unsafe { layout.HitTestPoint(x - at.x, y - at.y, &mut trailing, &mut inside, &mut m).ok()? };
		Some((m.textPosition + if trailing.as_bool() { m.length } else { 0 }) as usize)
	}

	fn draw_editing(&self, editing: &Editing, field: &Field, area: Area) -> Result<()> {
		let c = &self.canvas;
		let (layout, at) = self.lay_editing(editing, field, area)?;
		let mut words = field_words(field, if field.secret { secret(editing.editor.units()) } else { editing.editor.text() });
		if unsafe { layout.GetTextAlignment() } == windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING {
			words.align = Align::Start;
		}
		c.clipped(field_room(field, area).inflate(1.0), || {
			let (from, to) = editing.editor.selection();
			if from != to {
				let [r, g, b, _] = c.palette.accent;
				for part in boxes(&layout, from as u32, to as u32) {
					c.fill(Area { x: at.x + part.x, y: at.y + part.y, ..part }, 0.0, [r, g, b, 0.4]);
				}
			}
			c.words(&words, at, c.palette.text)?;
			if editing.lit
				&& let Some(caret) = self.caret()
			{
				c.fill(Area { width: c.hair(), ..caret }, 0.0, c.palette.text);
			}
			Ok(())
		})
	}

	/// 文本框里的内容改过了，告诉应用。
	fn wrote(&mut self) {
		let Some(editing) = &self.editing else {
			return;
		};
		let text = editing.editor.text();
		if let Some(Role::Write { act, .. }) = self.index(editing.id).map(|i| self.layout.items[i].role.clone()) {
			act(&mut self.app, text);
			self.changed();
			self.settle();
		}
		self.caret_moved();
	}

	fn writable(&self) -> bool {
		self.editing.as_ref().and_then(|e| self.field(e.id)).is_some_and(|(f, _)| !f.fixed)
	}

	fn typed(&mut self, text: &str) {
		self.settle();
		if self.writable() && self.editing.as_mut().is_some_and(|e| e.editor.insert(text, true)) {
			self.wrote();
		}
	}

	/// 表情这类的字分成两半送来。
	fn half(&mut self, unit: u16) {
		thread_local!(static HIGH: Cell<u16> = const { Cell::new(0) });
		if unit < 0xDC00 {
			HIGH.set(unit);
		} else if let Ok(text) = String::from_utf16(&[HIGH.take(), unit]) {
			self.typed(&text);
		}
	}

	fn edit_key(&mut self, stroke: Stroke, enter: Option<super::Act<T>>) -> bool {
		let code = VIRTUAL_KEY(stroke.code);
		let writable = self.writable();
		let (multi, submits) = self.editing.as_ref().and_then(|e| self.field(e.id)).map_or((false, false), |(f, _)| (f.lines > 1, f.submits));
		if stroke.alt || stroke.win {
			return false;
		}
		let Some(editing) = &mut self.editing else {
			return false;
		};
		let editor = &mut editing.editor;
		let word = stroke.control;
		match code {
			VK_LEFT => editor.go(if word { Go::WordLeft } else { Go::Left }, stroke.shift),
			VK_RIGHT => editor.go(if word { Go::WordRight } else { Go::Right }, stroke.shift),
			VK_HOME if word || !multi => editor.go(Go::Start, stroke.shift),
			VK_END if word || !multi => editor.go(Go::End, stroke.shift),
			VK_HOME | VK_END | VK_UP | VK_DOWN if multi => {
				let (id, caret) = (editing.id, self.caret());
				if let Some(caret) = caret {
					let (x, y) = match code {
						VK_HOME => (-1e5, caret.y + 1.0),
						VK_END => (1e5, caret.y + 1.0),
						VK_UP => (caret.x, caret.y - 1.0),
						_ => (caret.x, caret.bottom() + 1.0),
					};
					if let (Some(at), Some(editing)) = (self.edit_place(id, (x, y)), &mut self.editing) {
						editing.editor.put(at, stroke.shift);
					}
				}
			}
			VK_BACK | VK_DELETE if writable => {
				let go = match (code == VK_BACK, word) {
					(true, false) => Go::Left,
					(true, true) => Go::WordLeft,
					(false, false) => Go::Right,
					(false, true) => Go::WordRight,
				};
				if editor.erase(go) {
					self.wrote();
				}
				return true;
			}
			VK_RETURN if multi && writable && (stroke.shift || !submits) => {
				if editor.insert("\n", true) {
					self.wrote();
				}
				return true;
			}
			VK_RETURN => {
				let Some(enter) = enter else {
					return false;
				};
				enter(&mut self.app);
				self.changed();
				return true;
			}
			VK_A if word => editor.select_all(),
			VK_Z | VK_Y if word && writable => {
				if editor.undo(code == VK_Y || stroke.shift) {
					self.wrote();
				}
				return true;
			}
			VK_C | VK_X | VK_INSERT if word => {
				self.copy(code == VK_X);
				return true;
			}
			VK_V if word => {
				self.paste();
				return true;
			}
			VK_INSERT if stroke.shift => {
				self.paste();
				return true;
			}
			_ => return false,
		}
		self.caret_moved();
		true
	}

	fn copy(&mut self, cut: bool) {
		let secret = self.editing.as_ref().and_then(|e| self.field(e.id)).is_none_or(|(f, _)| f.secret);
		let writable = self.writable();
		let Some(editing) = self.editing.as_mut().filter(|_| !secret) else {
			return;
		};
		let text = editing.editor.selected();
		if text.is_empty() {
			return;
		}
		if let Err(error) = put_text(&text) {
			log(format_args!("写剪贴板失败：{error}"));
		} else if cut && writable && editing.editor.insert("", false) {
			self.wrote();
		}
	}

	fn paste(&mut self) {
		if self.writable()
			&& let Some(text) = take_text()
			&& self.editing.as_mut().is_some_and(|e| e.editor.insert(&text, false))
		{
			self.wrote();
		}
	}

	/// 文本框的右键菜单。
	fn edit_menu(&mut self, at: (f32, f32)) {
		self.settle();
		let Some(found) = self.under(at).filter(|&i| matches!(self.layout.items[i].role, Role::Write { .. }) && self.layout.items[i].enabled) else {
			return;
		};
		self.focus(self.layout.items[found].id, false);
		let (writable, chosen) = (self.writable(), self.editing.as_ref().is_some_and(|e| e.editor.selection().0 != e.editor.selection().1));
		let secret = self.field(self.at.focus).is_some_and(|f| f.0.secret);
		let paste = crate::text::menu_paste().split('\t').next().unwrap_or_default();
		let entries = [(crate::text::menu_cut(), chosen && writable && !secret), (crate::text::menu_copy(), chosen && !secret), (paste, writable), (crate::text::menu_select_all(), true)];
		match menu(&entries) {
			Some(picked @ (0 | 1)) => self.copy(picked == 0),
			Some(2) => self.paste(),
			Some(3) => {
				if let Some(editing) = &mut self.editing {
					editing.editor.select_all();
				}
				self.redraw();
			}
			_ => {}
		}
	}

	// 自动检查

	/// 做一件检查要的事，返回结果。找不到控件时说明有哪些。
	fn probe(&mut self, probe: &Probe) -> String {
		self.settle();
		let find = |host: &Self, name: &str| host.layout.items.iter().rev().find(|i| i.name == name && !matches!(i.role, Role::None)).map(|i| (i.id, i.area, i.clip, i.enabled));
		let missing = |host: &Self, name: &str| format!("没有「{name}」，有：{}", host.layout.items.iter().filter(|i| !matches!(i.role, Role::None)).map(|i| &*i.name).collect::<Vec<_>>().join("、"));
		// 先滚到看得见，再按中间。
		let aim = |host: &mut Self, name: &str| -> std::result::Result<(u64, (f32, f32)), String> {
			let Some((_, area, clip, enabled)) = find(host, name) else {
				return Err(missing(host, name));
			};
			if !enabled {
				return Err(format!("「{name}」不能用"));
			}
			host.bring(area, clip);
			host.settle();
			let (id, area, ..) = find(host, name).expect("只是滚动过");
			Ok((id, area.middle()))
		};
		let click = |host: &mut Self, name: &str| {
			let (id, at) = aim(host, name)?;
			host.moved(at);
			host.pressed(at, false);
			host.released(at);
			host.settle();
			Ok::<_, String>(id)
		};
		let done = match probe {
			Probe::Click(name) => click(self, name).map(|_| ()),
			Probe::Choose(name, option) => click(self, name).and_then(|id| {
				let Some(Role::Choose { items, .. }) = self.index(id).map(|i| &self.layout.items[i].role) else {
					return Err(format!("「{name}」不是下拉框"));
				};
				let Some(at) = items.iter().position(|i| i.text == *option) else {
					return Err(format!("「{name}」里没有「{option}」，有：{}", items.iter().map(|i| &*i.text).collect::<Vec<_>>().join("、")));
				};
				let open = self.open.as_mut().ok_or("下拉列表没有展开")?;
				open.at = Some(at);
				open.show(items.len());
				let spot = (open.area.middle().0, open.area.y + LIST_EDGE + (at as f32 + 0.5) * ROW - open.offset);
				self.moved(spot);
				self.pressed(spot, false);
				self.released(spot);
				Ok(())
			}),
			Probe::Slide(name, value) => match aim(self, name) {
				Ok((id, _)) => {
					if let Some(Role::Slide { range, .. }) = self.index(id).map(|i| self.layout.items[i].role.clone()) {
						let area = self.layout.items[self.index(id).expect("刚找到")].area;
						let at = (super::layout::thumb(&range, area, *value), area.middle().1);
						self.pressed(at, false);
						self.released(at);
						Ok(())
					} else {
						Err(format!("「{name}」不是滑块"))
					}
				}
				Err(error) => Err(error),
			},
			Probe::Drag(name, by) => aim(self, name).map(|(_, (x, y))| {
				self.moved((x, y));
				self.pressed((x, y), false);
				// 分几步拖，和真的鼠标一样。
				for i in 1..=4 {
					self.moved((x, y + by * i as f32 / 4.0));
					self.settle();
				}
				self.released((x, y + by));
			}),
			Probe::Write(name, text) => click(self, name).map(|_| {
				if let Some(editing) = &mut self.editing {
					editing.editor.select_all();
				}
				if text.is_empty() {
					self.key(Stroke { code: VK_DELETE.0, ..Default::default() });
				}
				self.typed(text);
			}),
			Probe::Type(text) => {
				self.typed(text);
				Ok(())
			}
			Probe::Press(stroke) => {
				self.key(*stroke);
				Ok(())
			}
			Probe::Roll(by) => {
				if let Some(s) = self.main_scroll() {
					self.roll(s.view.middle(), *by);
				}
				Ok(())
			}
			Probe::Turn(turn) => {
				self.turn(turn);
				Ok(())
			}
			Probe::Tap(at, times) => {
				self.moved(*at);
				self.clicks = Default::default();
				for i in 0..*times {
					self.pressed(*at, false);
					self.clicks.0 = i + 1;
					self.released(*at);
				}
				Ok(())
			}
			Probe::Haul(from, to) => {
				self.moved(*from);
				self.clicks = Default::default();
				self.pressed(*from, false);
				for i in 1..=4 {
					let part = i as f32 / 4.0;
					self.moved((from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part));
				}
				self.released(*to);
				Ok(())
			}
			Probe::Move(to) => {
				self.moved(*to);
				Ok(())
			}
			Probe::Over(name) => aim(self, name).map(|(_, at)| self.moved(at)),
			Probe::Hold(Some(at)) => {
				self.moved(*at);
				self.clicks = Default::default();
				self.pressed(*at, false);
				Ok(())
			}
			Probe::Hold(None) => {
				if let Some(at) = self.mouse {
					self.released(at);
				}
				Ok(())
			}
			Probe::Sketch(path) => self.sketch(path).map_err(|e| e.to_string()),
			Probe::Lose(idle) => {
				self.fail = true;
				match &self.surface.watch {
					Some(watch) if *idle => unsafe { SetEvent(watch.removal.event) }.map_err(|e| e.to_string()),
					_ => {
						self.redraw();
						Ok(())
					}
				}
			}
			Probe::Look => return self.describe(),
		};
		done.map_or_else(|error| format!("失败：{error}"), |()| "好".to_owned())
	}

	/// 一行一个控件：种类、名字、值，不能用的前面加「×」。
	fn describe(&self) -> String {
		let mut lines = Vec::new();
		if self.revived.0 > 0 {
			lines.push(format!("画面重建过 {} 次", self.revived.0));
		}
		for i in &self.layout.items {
			let value = match (&i.role, &i.shape, i.sort) {
				(Role::Press(_), _, Sort::Check(on)) => format!("勾选 {}", on.map_or("不定", |on| if on { "是" } else { "否" })),
				(Role::Press(_), _, Sort::Radio(on)) => format!("单选 {}", if on { "是" } else { "否" }),
				(Role::Press(_), _, Sort::Item(on) | Sort::Tab(on)) if !i.aside => format!("一项 {}", if on { "是" } else { "否" }),
				(Role::Press(_), ..) => "按钮".to_owned(),
				(Role::Choose { items, chosen, .. }, ..) => format!("下拉 {}", chosen.and_then(|c| items.get(c)).map_or("", |i| &i.text)),
				(Role::Slide { value, .. }, ..) => format!("滑块 {value}"),
				(Role::Write { .. } | Role::Keys { .. }, Shape::Edit(field), _) => format!("文本 {}", field.text),
				(_, Shape::Text(words), _) if words.face != super::Face::Symbol => {
					lines.push(format!("文字：{}", words.text));
					continue;
				}
				_ => continue,
			};
			lines.push(format!("{}{}：{value}", if i.enabled { "" } else { "×" }, i.name));
		}
		if let Some(name) = self.app.ringed() {
			let seen = |i: &Placed<T>| if i.area.y >= i.clip.y && i.area.bottom() <= i.clip.bottom() { "看得见" } else { "看不全" };
			lines.push(format!("圈着：{name} {}", self.aimed(name).map_or("没有找到", seen)));
		}
		if self.bare() {
			let fill = self.under_all().fill;
			let kind = match SHOWN.get() {
				Shown::Failed => "画不出来",
				Shown::Nothing if matches!(fill, Fill::Bare | Fill::Paper(_)) => "没有画面",
				Shown::Nothing => "系统亚克力",
				Shown::Still => "静态画面",
				Shown::Live => "实时画面",
			};
			lines.push(format!("底下：{kind} 圆角 {}", CORNER.get()));
			let (area, inside) = (area_of(self.window), client(self.window));
			let mut shadow = 0i32;
			let _ = unsafe { DwmGetWindowAttribute(self.window, DWMWA_NCRENDERING_ENABLED, (&raw mut shadow).cast(), 4) };
			lines.push(format!("系统的边框：{}×{} {}", area.width() - inside.0 as i32, area.height() - inside.1 as i32, if shadow != 0 { "有影子" } else { "没有影子" }));
		}
		let pointers = [(IDC_HAND, "小手"), (IDC_IBEAM, "竖线"), (IDC_SIZENS, "上下")];
		lines.push(format!("指针：{}", pointers.iter().find(|p| p.0 == self.pointer).map_or("箭头", |p| p.1)));
		let more = self.app.describe();
		if !more.is_empty() {
			lines.push(more);
		}
		lines.join("\n")
	}

	/// 不经过屏幕，另画一张存起来。
	fn sketch(&mut self, path: &std::path::Path) -> Result<()> {
		use windows::Win32::Graphics::Direct3D11::*;
		let (window, scale) = (self.window, self.canvas.scale());
		if let Some(back) = self.surface.back.as_mut().filter(|b| b.dirty) {
			// 忙着回答问题时还没有轮到重画。
			back.dirty = back.draw(window, scale)?;
		}
		let (width, height) = self.surface.size;
		let desc = D3D11_TEXTURE2D_DESC {
			Width: width,
			Height: height,
			MipLevels: 1,
			ArraySize: 1,
			Format: DXGI_FORMAT_B8G8R8A8_UNORM,
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			Usage: D3D11_USAGE_DEFAULT,
			BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
			..Default::default()
		};
		let device = self.surface.device.clone();
		let made = |desc: &D3D11_TEXTURE2D_DESC| {
			let mut texture: Option<ID3D11Texture2D> = None;
			unsafe { device.CreateTexture2D(desc, None, Some(&mut texture))? };
			Ok::<_, windows::core::Error>(texture.expect("系统报告成功却没有返回纹理"))
		};
		let texture = made(&desc)?;
		self.draw(&texture.cast()?, self.surface.back.is_some())?;
		let staging = made(&D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..desc })?;
		let mut pixels = vec![0u8; (width * height * 4) as usize];
		unsafe {
			let context = device.GetImmediateContext()?;
			context.CopyResource(&staging, &texture);
			let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
			context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
			for (y, row) in pixels.chunks_exact_mut(width as usize * 4).enumerate() {
				std::ptr::copy_nonoverlapping(mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize), row.as_mut_ptr(), row.len());
			}
			context.Unmap(&staging, 0);
		}
		if let Some(back) = &self.surface.back {
			// 底下的一层合进去，看到的才是整个窗口。
			for (upper, lower) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(back.picture()?.as_chunks::<4>().0) {
				let clear = 255 - u32::from(upper[3]);
				for (u, l) in upper.iter_mut().zip(lower) {
					*u = (u32::from(*u) + (u32::from(*l) * clear + 127) / 255).min(255) as u8;
				}
			}
		}
		crate::snapshot::encode(&pixels, width, height, path)
	}
}

/// 窗口所在显示器的工作区和整个范围。
fn around(window: HWND) -> (Rect, Rect) {
	let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
	let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info) };
	let rect = |r: RECT| Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
	(rect(info.rcWork), rect(info.rcMonitor))
}

/// 四边多宽能拖着改大小。
const GRIP: f32 = 6.0;

/// 鼠标在窗口的哪条边、哪个角上。
fn edge((x, y): (f32, f32), (width, height): (f32, f32)) -> Option<u32> {
	let across = if x < GRIP { 0 } else if x >= width - GRIP { 2 } else { 1 };
	let down = if y < GRIP { 0 } else if y >= height - GRIP { 2 } else { 1 };
	let all = [[HTTOPLEFT, HTTOP, HTTOPRIGHT], [HTLEFT, HTCLIENT, HTRIGHT], [HTBOTTOMLEFT, HTBOTTOM, HTBOTTOMRIGHT]];
	Some(all[down][across]).filter(|&e| e != HTCLIENT)
}

impl Open {
	/// 滚到看得见停着的一项。
	fn show(&mut self, count: usize) {
		let Some(at) = self.at else {
			return;
		};
		let furthest = (count as f32 * ROW + 2.0 * LIST_EDGE - self.area.height).max(0.0);
		let top = at as f32 * ROW;
		self.offset = self.offset.clamp((top + ROW + 2.0 * LIST_EDGE - self.area.height).max(0.0), top.max(0.0)).min(furthest);
	}
}

/// 下拉框里旁边能选的一项。
fn beside(items: &[super::Item], from: Option<usize>, back: bool) -> Option<usize> {
	let live = |i: &usize| !items[*i].disabled;
	match (from, back) {
		(Some(from), true) => (0..from).rev().find(live).or(Some(from)),
		(Some(from), false) => (from + 1..items.len()).find(live).or(Some(from)),
		(None, true) => (0..items.len()).rev().find(live),
		(None, false) => (0..items.len()).find(live),
	}
}

/// 滚动条的轨道和滑块。
fn bar(s: &Scrolled) -> (Area, Area) {
	let track = Area::new(s.view.right() - BAR, s.view.y + 2.0, BAR, (s.view.height - 4.0).max(0.0));
	let length = (track.height * s.view.height / s.content.max(1.0)).max(24.0).min(track.height);
	let part = if s.furthest() > 0.0 { s.offset / s.furthest() } else { 0.0 };
	(track, Area { y: track.y + (track.height - length) * part, height: length, ..track })
}

/// 把文字放上剪贴板。
pub fn put_text(text: &str) -> Result<()> {
	use windows::Win32::Foundation::{GlobalFree, HANDLE};
	use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
	use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
	let units: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
	unsafe {
		let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2)?;
		std::ptr::copy_nonoverlapping(units.as_ptr(), GlobalLock(memory).cast(), units.len());
		let _ = GlobalUnlock(memory);
		OpenClipboard(Some(handle()))?;
		let result = EmptyClipboard().and_then(|()| SetClipboardData(13, Some(HANDLE(memory.0))));
		let _ = CloseClipboard();
		if result.is_err() {
			let _ = GlobalFree(Some(memory));
		}
		result.map(|_| ())
	}
}

fn take_text() -> Option<String> {
	use windows::Win32::Foundation::HGLOBAL;
	use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
	use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
	unsafe {
		OpenClipboard(Some(handle())).ok()?;
		// 13 是 Unicode 文字。
		let text = GetClipboardData(13).ok().and_then(|data| {
			let memory = HGLOBAL(data.0);
			let at = GlobalLock(memory).cast::<u16>();
			if at.is_null() {
				return None;
			}
			let units = std::slice::from_raw_parts(at, GlobalSize(memory) / 2);
			let text = String::from_utf16_lossy(&units[..units.iter().position(|&u| u == 0).unwrap_or(units.len())]);
			let _ = GlobalUnlock(memory);
			Some(text)
		});
		let _ = CloseClipboard();
		text
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn edges_and_corners_resize() {
		let at = |x: f32, y: f32| edge((x, y), (400.0, 300.0));
		assert_eq!([at(2.0, 2.0), at(200.0, 2.0), at(398.0, 5.0)], [Some(HTTOPLEFT), Some(HTTOP), Some(HTTOPRIGHT)]);
		assert_eq!([at(2.0, 150.0), at(6.0, 6.0), at(394.0, 150.0)], [Some(HTLEFT), None, Some(HTRIGHT)]);
		assert_eq!([at(5.0, 296.0), at(200.0, 296.0), at(399.0, 299.0)], [Some(HTBOTTOMLEFT), Some(HTBOTTOM), Some(HTBOTTOMRIGHT)]);
	}
}
