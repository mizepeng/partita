//! 给屏幕阅读器看的一份：窗口里有哪些控件，叫什么、是什么样、能怎么操作（UI Automation）。
//!
//! 界面是自己画的，系统看到的只有一整个窗口。窗口把现在的样子整理成一份 [`Page`] 交过来，屏幕阅读器从别的线程来读，
//! 只读这一份，不碰窗口自己的状态。要操作时发消息给窗口，由窗口自己去做。
//! 有人来问过才整理，`uiautomationcore.dll` 也到那时才加载，平时不占内存。

// 系统定的常量名不是大写的，匹配的时候会提醒。
#![allow(non_upper_case_globals)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::ThreadId;
use std::time::Duration;

use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARENUM, VARIANT, VT_I4, VT_R8, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{BOOL, BSTR, ComObject, Error, HRESULT, IUnknown, IUnknownImpl, Interface, PCWSTR, Ref, Result, implement, s, w};

use crate::model::Rect;

/// 屏幕阅读器要做一件事，附带一个 [`Ask`]。
pub const ASKED: u32 = WM_APP + 9;
/// 最多等窗口多久。正忙着的话先回答屏幕阅读器，事情照样会做。
const PATIENCE: Duration = Duration::from_millis(500);

/// 是哪种控件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
	/// 窗口自己，名称和种类用系统给的。
	#[default]
	Window,
	Group,
	List,
	Item,
	Button,
	Check,
	Radio,
	Tabs,
	Tab,
	Link,
	Combo,
	Slider,
	Edit,
	Text,
	/// 一大段能逐字读的文字。
	Document,
	Picture,
	Progress,
}

impl Kind {
	fn control(self) -> UIA_CONTROLTYPE_ID {
		match self {
			Self::Window => UIA_WindowControlTypeId,
			Self::Group => UIA_GroupControlTypeId,
			Self::List => UIA_ListControlTypeId,
			Self::Item => UIA_ListItemControlTypeId,
			Self::Button => UIA_ButtonControlTypeId,
			Self::Check => UIA_CheckBoxControlTypeId,
			Self::Radio => UIA_RadioButtonControlTypeId,
			Self::Tabs => UIA_TabControlTypeId,
			Self::Tab => UIA_TabItemControlTypeId,
			Self::Link => UIA_HyperlinkControlTypeId,
			Self::Combo => UIA_ComboBoxControlTypeId,
			Self::Slider => UIA_SliderControlTypeId,
			Self::Edit => UIA_EditControlTypeId,
			Self::Text => UIA_TextControlTypeId,
			Self::Document => UIA_DocumentControlTypeId,
			Self::Picture => UIA_ImageControlTypeId,
			Self::Progress => UIA_ProgressBarControlTypeId,
		}
	}
}

/// 控件现在的样子，也定了它能怎么操作。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
	#[default]
	None,
	/// 按一下就做一件事。
	Press,
	/// 勾着没有，空的是不确定。
	On(Option<bool>),
	/// 几个里面选着没有。
	Chosen(bool),
	/// 里面的各项能选好几个。
	Many,
	/// 滑块。
	Range { value: f64, from: f64, to: f64, step: f64 },
	/// 文字，和选中的一段，都按 UTF-16 算。`fixed` 是不能改。
	Words { text: Arc<[u16]>, selected: (usize, usize), fixed: bool, secret: bool },
	/// 下拉框，展开没有，选着哪一项。
	Fold { open: bool, text: String },
	/// 进度，从 0 到 1，空的是不知道还要多久。
	Done(Option<f64>),
}

/// 一个控件。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
	/// 同一个控件的编号一直不变，也不和别的重复。
	pub id: u64,
	/// 在哪一个里面，是它在 [`Page::parts`] 里的位置，一定在自己前面。
	pub parent: usize,
	pub kind: Kind,
	pub name: String,
	/// 停在上面时的提示。
	pub help: String,
	/// 相对窗口客户区，像素。
	pub area: Rect,
	pub disabled: bool,
	/// 能用键盘走到。
	pub focusable: bool,
	/// 滚到看不见的地方去了。
	pub away: bool,
	/// 变了就念出来，不等焦点过去。
	pub live: bool,
	pub state: State,
}

/// 窗口现在的样子。第一个是窗口自己，别的在它里面，按念的次序排。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
	pub parts: Vec<Part>,
	/// 键盘的焦点在哪一个上，0 是都不在。
	pub focus: u64,
	/// 窗口在前台，按键归它。
	pub active: bool,
}

impl Page {
	fn find(&self, id: u64) -> Option<usize> {
		self.parts.iter().position(|p| p.id == id)
	}

	fn children(&self, parent: usize) -> impl DoubleEndedIterator<Item = usize> {
		(parent + 1..self.parts.len()).filter(move |&i| self.parts[i].parent == parent)
	}
}

/// 屏幕阅读器要窗口做什么。
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
	Focus,
	Press,
	/// 展开或者收起下拉框。
	Fold(bool),
	Slide(f64),
	Write(String),
	/// 光标放到哪里，或者选中哪一段。
	Mark(usize, usize),
	/// 滚到看得见。
	Reveal,
	/// 别的不动，只选中或者取消这一个。
	Choose(bool),
}

#[derive(Clone)]
pub struct Ask {
	pub id: u64,
	pub what: Do,
	done: SyncSender<()>,
}

impl Ask {
	/// 从 [`ASKED`] 消息里拿出来。
	///
	/// # Safety
	/// 只能用本模块送来的这个消息的 `lparam`，而且只能拿一次。
	pub unsafe fn take(lparam: LPARAM) -> Self {
		*unsafe { Box::from_raw(lparam.0 as *mut Self) }
	}

	/// 做完了。
	pub fn finish(self) {
		let _ = self.done.try_send(());
	}
}

/// 用到的系统函数。第一次有人来问时才加载。
struct System {
	answer: unsafe extern "system" fn(HWND, WPARAM, LPARAM, *mut c_void) -> LRESULT,
	host: unsafe extern "system" fn(HWND, *mut *mut c_void) -> HRESULT,
	event: unsafe extern "system" fn(*mut c_void, UIA_EVENT_ID) -> HRESULT,
	property: unsafe extern "system" fn(*mut c_void, UIA_PROPERTY_ID, VARIANT, VARIANT) -> HRESULT,
	structure: unsafe extern "system" fn(*mut c_void, StructureChangeType, *mut i32, i32) -> HRESULT,
	listening: unsafe extern "system" fn() -> BOOL,
	disconnect: unsafe extern "system" fn(*mut c_void) -> HRESULT,
	unsupported: unsafe extern "system" fn(*mut *mut c_void) -> HRESULT,
}

static SYSTEM: OnceLock<Option<System>> = OnceLock::new();

fn system() -> Option<&'static System> {
	let load = || unsafe {
		let library = LoadLibraryW(w!("uiautomationcore.dll")).ok()?;
		macro_rules! named {
			($name:literal) => {
				std::mem::transmute(GetProcAddress(library, s!($name))?)
			};
		}
		#[allow(clippy::missing_transmute_annotations)]
		Some(System {
			answer: named!("UiaReturnRawElementProvider"),
			host: named!("UiaHostProviderFromHwnd"),
			event: named!("UiaRaiseAutomationEvent"),
			property: named!("UiaRaiseAutomationPropertyChangedEvent"),
			structure: named!("UiaRaiseStructureChangedEvent"),
			listening: named!("UiaClientsAreListening"),
			disconnect: named!("UiaDisconnectProvider"),
			unsupported: named!("UiaGetReservedNotSupportedValue"),
		})
	};
	SYSTEM.get_or_init(load).as_ref()
}

/// 一个窗口的这一份，窗口和各个控件的接口共用。
struct Shelf {
	window: isize,
	/// 窗口的线程，它不能等自己。
	owner: ThreadId,
	page: Mutex<Page>,
	/// 第一次整理好了，或者窗口没有了。
	ready: Condvar,
}

impl Shelf {
	fn page(&self) -> MutexGuard<'_, Page> {
		self.page.lock().unwrap_or_else(|e| e.into_inner())
	}

	/// 刚有人来问，窗口还没有整理，等一会儿。
	fn wait(&self) -> MutexGuard<'_, Page> {
		let page = self.page();
		if !page.parts.is_empty() || std::thread::current().id() == self.owner {
			return page;
		}
		self.ready.wait_timeout_while(page, PATIENCE, |p| p.parts.is_empty()).map_or_else(|e| e.into_inner().0, |(page, _)| page)
	}

	/// 让窗口去做，等它做完，最多等一会儿。
	fn ask(&self, id: u64, what: Do) -> Result<()> {
		let refused = {
			let page = self.page();
			page.find(id).is_none_or(|i| page.parts[i].disabled && what != Do::Reveal)
		};
		if refused {
			return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as i32).into());
		}
		let (done, wait) = sync_channel(1);
		// 按下去可能会打开一个对话框，等它就等不到头了。
		let patience = if what == Do::Press { Duration::ZERO } else { PATIENCE };
		let ask = Box::into_raw(Box::new(Ask { id, what, done }));
		if let Err(error) = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), ASKED, WPARAM(0), LPARAM(ask as isize)) } {
			drop(unsafe { Box::from_raw(ask) });
			return Err(error);
		}
		let _ = wait.recv_timeout(patience);
		Ok(())
	}
}

thread_local! {
	/// 有人来问过的窗口。
	static READ: RefCell<HashMap<isize, Arc<Shelf>>> = RefCell::default();
}

/// 有没有人来问过。
pub fn is_used() -> bool {
	READ.with_borrow(|r| !r.is_empty())
}

/// 有没有人来问过这个窗口。问过才需要整理。
pub fn is_read(window: HWND) -> bool {
	READ.with_borrow(|r| r.contains_key(&(window.0 as isize)))
}

/// 这个消息是不是屏幕阅读器来问窗口里有什么。
pub fn asks(lparam: LPARAM) -> bool {
	lparam.0 as i32 == UiaRootObjectId
}

/// 回答 `WM_GETOBJECT`。`page` 是窗口现在的样子，正忙着给不出来时用上一次的。
pub fn answer(window: HWND, wparam: WPARAM, lparam: LPARAM, page: Option<Page>) -> Option<LRESULT> {
	let system = system()?;
	let shelf = READ.with_borrow_mut(|r| r.entry(window.0 as isize).or_insert_with(|| Arc::new(Shelf { window: window.0 as isize, owner: std::thread::current().id(), page: Mutex::default(), ready: Condvar::new() })).clone());
	if let Some(page) = page {
		*shelf.page() = page;
		shelf.ready.notify_all();
	}
	let root = element(&shelf, 0);
	Some(unsafe { (system.answer)(window, wparam, lparam, root.as_raw()) })
}

/// 窗口没有了。
pub fn forget(window: HWND) {
	let Some(shelf) = READ.with_borrow_mut(|r| r.remove(&(window.0 as isize))) else {
		return;
	};
	*shelf.page() = Page::default();
	if let Some(system) = system() {
		let root = element(&shelf, 0);
		unsafe {
			(system.answer)(window, WPARAM(0), LPARAM(0), std::ptr::null_mut());
			let _ = (system.disconnect)(root.as_raw());
		}
	}
}

/// 要告诉屏幕阅读器的一件事。
#[derive(Clone, Debug, PartialEq)]
enum News {
	Event(u64, UIA_EVENT_ID),
	Property(u64, UIA_PROPERTY_ID, Value),
	/// 里面的控件变了。
	Structure,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
	Text(String),
	Number(f64),
	Whole(i32),
	Flag(bool),
}

impl From<Value> for VARIANT {
	fn from(value: Value) -> Self {
		match value {
			Value::Text(text) => Self::from(BSTR::from(text)),
			Value::Number(number) => Self::from(number),
			Value::Whole(number) => Self::from(number),
			Value::Flag(flag) => Self::from(flag),
		}
	}
}

/// 换上新的一份，告诉屏幕阅读器哪里变了。
///
/// 这时候系统可能马上回头来问，窗口自己的状态要先放开。
pub fn publish(window: HWND, page: Page) {
	let Some((system, shelf)) = system().zip(READ.with_borrow(|r| r.get(&(window.0 as isize)).cloned())) else {
		return;
	};
	let news = {
		let mut old = shelf.page();
		if *old == page {
			return;
		}
		let news = if old.parts.is_empty() { Vec::new() } else { compare(&old, &page) };
		*old = page;
		shelf.ready.notify_all();
		news
	};
	// 隔离检查里没有人登记过要听，照样发，看会不会出错。
	if !unsafe { (system.listening)() }.as_bool() && crate::desktop::host::on_real_desktop() {
		return;
	}
	for one in news {
		let id = match &one {
			News::Event(id, _) | News::Property(id, ..) => *id,
			News::Structure => 0,
		};
		let element = element(&shelf, id);
		unsafe {
			let _ = match one {
				News::Event(_, event) => (system.event)(element.as_raw(), event),
				// 原来的值系统不看，给空的就行。新的值它用完不会释放，由这边来。
				News::Property(_, property, value) => {
					let value = VARIANT::from(value);
					(system.property)(element.as_raw(), property, VARIANT::default(), std::mem::transmute_copy(&value))
				}
				News::Structure => {
					let mut own = runtime(shelf.window, 0);
					(system.structure)(element.as_raw(), StructureChangeType_ChildrenInvalidated, own.as_mut_ptr(), own.len() as i32)
				}
			};
		}
	}
}

/// 前后两份有哪些不同。
fn compare(old: &Page, new: &Page) -> Vec<News> {
	let mut news = Vec::new();
	let shape = |p: &Page| p.parts.iter().map(|p| (p.id, p.parent, p.kind)).collect::<Vec<_>>();
	if shape(old) != shape(new) {
		news.push(News::Structure);
	}
	let before: HashMap<u64, &Part> = old.parts.iter().map(|p| (p.id, p)).collect();
	for part in &new.parts {
		let was = before.get(&part.id).filter(|w| w.kind == part.kind);
		if part.live && was.is_none_or(|w| w.name != part.name) && !part.name.is_empty() {
			news.push(News::Event(part.id, UIA_LiveRegionChangedEventId));
		}
		let Some(was) = was else {
			continue;
		};
		let mut tell = |property, value| news.push(News::Property(part.id, property, value));
		if was.name != part.name {
			tell(UIA_NamePropertyId, Value::Text(part.name.clone()));
		}
		if was.disabled != part.disabled {
			tell(UIA_IsEnabledPropertyId, Value::Flag(!part.disabled));
		}
		match (&was.state, &part.state) {
			(State::On(a), State::On(b)) if a != b => tell(UIA_ToggleToggleStatePropertyId, Value::Whole(toggled(*b).0)),
			(State::Chosen(false), State::Chosen(true)) => news.push(News::Event(part.id, UIA_SelectionItem_ElementSelectedEventId)),
			(State::Chosen(true), State::Chosen(false)) => tell(UIA_SelectionItemIsSelectedPropertyId, Value::Flag(false)),
			(State::Range { value: a, .. }, State::Range { value: b, .. }) if a != b => tell(UIA_RangeValueValuePropertyId, Value::Number(*b)),
			(State::Done(a), State::Done(b)) if a != b => tell(UIA_RangeValueValuePropertyId, Value::Number(b.unwrap_or(0.0))),
			(State::Fold { open: a, text: from }, State::Fold { open: b, text: to }) => {
				if a != b {
					tell(UIA_ExpandCollapseExpandCollapseStatePropertyId, Value::Whole(folded(*b).0));
				}
				if from != to {
					tell(UIA_ValueValuePropertyId, Value::Text(to.clone()));
				}
			}
			(State::Words { text: a, selected: from, .. }, State::Words { text: b, selected: to, secret, .. }) => {
				if a != b {
					tell(UIA_ValueValuePropertyId, Value::Text(if *secret { String::new() } else { String::from_utf16_lossy(b) }));
					news.push(News::Event(part.id, UIA_Text_TextChangedEventId));
				}
				if from != to {
					news.push(News::Event(part.id, UIA_Text_TextSelectionChangedEventId));
				}
			}
			_ => {}
		}
	}
	if new.active && (old.focus != new.focus || !old.active) {
		news.push(News::Event(new.focus, UIA_AutomationFocusChangedEventId));
	}
	news
}

fn toggled(on: Option<bool>) -> ToggleState {
	match on {
		Some(true) => ToggleState_On,
		Some(false) => ToggleState_Off,
		None => ToggleState_Indeterminate,
	}
}

fn folded(open: bool) -> ExpandCollapseState {
	if open { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed }
}

fn runtime(window: isize, id: u64) -> [i32; 4] {
	[UiaAppendRuntimeId as i32, window as i32, (id >> 32) as i32, id as i32]
}

fn gone() -> Error {
	HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}

/// 没有这样东西，不算出错。
fn nothing() -> Error {
	Error::empty()
}

fn array(kind: VARENUM, values: impl ExactSizeIterator<Item = *const c_void>) -> *mut SAFEARRAY {
	unsafe {
		let array = SafeArrayCreateVector(kind, 0, values.len() as u32);
		if !array.is_null() {
			for (i, value) in values.enumerate() {
				let _ = SafeArrayPutElement(array, &(i as i32), value);
			}
		}
		array
	}
}

fn objects(list: &[IUnknown]) -> *mut SAFEARRAY {
	array(VT_UNKNOWN, list.iter().map(|o| o.as_raw().cast_const()))
}

/// 一个控件的接口，编号是 0 的是窗口自己。
#[implement(
	IRawElementProviderSimple,
	IRawElementProviderFragment,
	IRawElementProviderFragmentRoot,
	IInvokeProvider,
	IToggleProvider,
	ISelectionItemProvider,
	ISelectionProvider,
	IRangeValueProvider,
	IValueProvider,
	IExpandCollapseProvider,
	IScrollItemProvider,
	ITextProvider
)]
struct Element {
	shelf: Arc<Shelf>,
	id: u64,
}

fn element(shelf: &Arc<Shelf>, id: u64) -> IRawElementProviderSimple {
	Element { shelf: shelf.clone(), id }.into()
}

impl Element {
	fn read<T>(&self, get: impl FnOnce(&Page, usize) -> T) -> Result<T> {
		let page = self.shelf.wait();
		let index = page.find(self.id).ok_or_else(gone)?;
		Ok(get(&page, index))
	}

	fn state<T>(&self, get: impl FnOnce(&State) -> Option<T>) -> Result<T> {
		self.read(|page, i| get(&page.parts[i].state))?.ok_or_else(|| HRESULT(UIA_E_NOTSUPPORTED as i32).into())
	}

	fn other(&self, id: u64) -> IRawElementProviderSimple {
		element(&self.shelf, id)
	}

	fn fragment(&self, id: Option<u64>) -> Result<IRawElementProviderFragment> {
		self.other(id.ok_or_else(nothing)?).cast()
	}

	fn range(&self, from: usize, to: usize) -> ITextRangeProvider {
		Range { shelf: self.shelf.clone(), id: self.id, span: Mutex::new((from, to)) }.into()
	}

	fn ask(&self, what: Do) -> Result<()> {
		self.shelf.ask(self.id, what)
	}

	fn value(&self, property: UIA_PROPERTY_ID) -> Result<Option<Value>> {
		self.read(|page, i| {
			let part = &page.parts[i];
			let named = part.kind != Kind::Window || !part.name.is_empty();
			let place = || {
				let all: Vec<usize> = page.children(part.parent).filter(|&c| page.parts[c].kind == part.kind).collect();
				(all.iter().position(|&c| c == i).unwrap_or(0) as i32 + 1, all.len() as i32)
			};
			let listed = matches!(part.kind, Kind::Item | Kind::Tab);
			match property {
				UIA_NamePropertyId if named => Some(Value::Text(part.name.clone())),
				UIA_ControlTypePropertyId if part.kind != Kind::Window => Some(Value::Whole(part.kind.control().0)),
				UIA_HelpTextPropertyId if !part.help.is_empty() => Some(Value::Text(part.help.clone())),
				UIA_IsEnabledPropertyId if part.kind != Kind::Window => Some(Value::Flag(!part.disabled)),
				UIA_IsKeyboardFocusablePropertyId if part.kind != Kind::Window => Some(Value::Flag(part.focusable)),
				UIA_HasKeyboardFocusPropertyId if part.kind != Kind::Window => Some(Value::Flag(page.active && page.focus == part.id)),
				UIA_IsOffscreenPropertyId if part.kind != Kind::Window => Some(Value::Flag(part.away)),
				UIA_IsPasswordPropertyId => Some(Value::Flag(matches!(part.state, State::Words { secret: true, .. }))),
				UIA_LiveSettingPropertyId if part.live => Some(Value::Whole(Polite.0)),
				UIA_PositionInSetPropertyId if listed => Some(Value::Whole(place().0)),
				UIA_SizeOfSetPropertyId if listed => Some(Value::Whole(place().1)),
				UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => Some(Value::Flag(true)),
				_ => None,
			}
		})
	}

	/// 所在的列表能选好几个。
	fn among_many(&self) -> Result<bool> {
		self.read(|page, i| page.parts[page.parts[i].parent].state == State::Many)
	}

	/// 支不支持这一种操作。
	fn can(&self, pattern: UIA_PATTERN_ID) -> bool {
		self.read(|page, i| {
			let part = &page.parts[i];
			let holds = |kind| page.children(i).any(|c| page.parts[c].kind == kind && matches!(page.parts[c].state, State::Chosen(_)));
			match pattern {
				UIA_InvokePatternId => matches!(part.state, State::Press) || part.kind == Kind::Item && matches!(part.state, State::Chosen(_)),
				UIA_TogglePatternId => matches!(part.state, State::On(_)),
				UIA_SelectionItemPatternId => matches!(part.state, State::Chosen(_)),
				UIA_SelectionPatternId => matches!(part.kind, Kind::List | Kind::Tabs | Kind::Combo) && (holds(Kind::Item) || holds(Kind::Tab)),
				UIA_RangeValuePatternId => matches!(part.state, State::Range { .. } | State::Done(Some(_))),
				UIA_ValuePatternId => matches!(part.state, State::Fold { .. }) || part.kind == Kind::Edit && matches!(part.state, State::Words { .. }),
				UIA_ExpandCollapsePatternId => matches!(part.state, State::Fold { .. }),
				UIA_ScrollItemPatternId => part.focusable || part.away,
				// 密码不逐字读。
				UIA_TextPatternId => matches!(part.state, State::Words { secret: false, .. }),
				_ => false,
			}
		})
		.unwrap_or(false)
	}
}

impl IRawElementProviderSimple_Impl for Element_Impl {
	fn ProviderOptions(&self) -> Result<ProviderOptions> {
		Ok(ProviderOptions_ServerSideProvider)
	}

	fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
		if self.can(pattern) { Ok(self.to_interface::<IRawElementProviderSimple>().into()) } else { Err(nothing()) }
	}

	fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
		// 不认得的给空的，系统会用默认的。
		Ok(self.value(property)?.map(VARIANT::from).unwrap_or_default())
	}

	fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
		if self.id != 0 {
			return Err(nothing());
		}
		let system = system().ok_or_else(nothing)?;
		let mut host = std::ptr::null_mut();
		unsafe {
			(system.host)(HWND(self.shelf.window as *mut c_void), &mut host).ok()?;
			if host.is_null() { Err(nothing()) } else { Ok(IRawElementProviderSimple::from_raw(host)) }
		}
	}
}

impl IRawElementProviderFragment_Impl for Element_Impl {
	fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
		let next = self.read(|page, i| {
			let parent = page.parts[i].parent;
			let beside = |step: isize| {
				let all: Vec<usize> = page.children(parent).collect();
				all.iter().position(|&c| c == i)?.checked_add_signed(step).and_then(|at| all.get(at).copied())
			};
			let next = match direction {
				NavigateDirection_FirstChild => page.children(i).next(),
				NavigateDirection_LastChild => page.children(i).next_back(),
				// 窗口自己的上一层和旁边由系统管。
				_ if i == 0 => None,
				NavigateDirection_Parent => Some(parent),
				NavigateDirection_NextSibling => beside(1),
				NavigateDirection_PreviousSibling => beside(-1),
				_ => None,
			};
			next.map(|n| page.parts[n].id)
		})?;
		self.fragment(next)
	}

	fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
		// 窗口的由系统给。
		if self.id == 0 {
			return Err(nothing());
		}
		let id = runtime(self.shelf.window, self.id);
		Ok(array(VT_I4, id.iter().map(|part| (&raw const *part).cast())))
	}

	fn BoundingRectangle(&self) -> Result<UiaRect> {
		let area = self.read(|page, i| page.parts[i].area)?;
		let mut origin = POINT::default();
		let _ = unsafe { ClientToScreen(HWND(self.shelf.window as *mut c_void), &mut origin) };
		Ok(UiaRect { left: f64::from(area.left + origin.x), top: f64::from(area.top + origin.y), width: f64::from(area.width()), height: f64::from(area.height()) })
	}

	fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
		Err(nothing())
	}

	fn SetFocus(&self) -> Result<()> {
		self.ask(Do::Focus)
	}

	fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
		self.other(0).cast()
	}
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
	fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
		let mut origin = POINT::default();
		let _ = unsafe { ClientToScreen(HWND(self.shelf.window as *mut c_void), &mut origin) };
		let (x, y) = (x as i32 - origin.x, y as i32 - origin.y);
		let found = self.read(|page, _| page.parts.iter().skip(1).rfind(|p| !p.away && p.area.contains(crate::model::Point { x, y })).map(|p| p.id))?;
		self.fragment(Some(found.unwrap_or(0)))
	}

	fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
		let focus = self.read(|page, _| page.find(page.focus).filter(|&i| i != 0 && page.active).map(|i| page.parts[i].id))?;
		self.fragment(focus)
	}
}

impl IInvokeProvider_Impl for Element_Impl {
	fn Invoke(&self) -> Result<()> {
		self.ask(Do::Press)
	}
}

impl IToggleProvider_Impl for Element_Impl {
	fn Toggle(&self) -> Result<()> {
		self.ask(Do::Press)
	}

	fn ToggleState(&self) -> Result<ToggleState> {
		self.state(|s| if let State::On(on) = s { Some(toggled(*on)) } else { None })
	}
}

impl ISelectionItemProvider_Impl for Element_Impl {
	fn Select(&self) -> Result<()> {
		// 列表里的按一下是打开，这里只选中。别的选中就是按。
		self.ask(if self.read(|page, i| page.parts[i].kind == Kind::Item && page.parts[i].focusable)? { Do::Focus } else { Do::Press })
	}

	fn AddToSelection(&self) -> Result<()> {
		if self.among_many()? { self.ask(Do::Choose(true)) } else { self.Select() }
	}

	fn RemoveFromSelection(&self) -> Result<()> {
		if self.among_many()? { self.ask(Do::Choose(false)) } else { Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into()) }
	}

	fn IsSelected(&self) -> Result<BOOL> {
		self.state(|s| if let State::Chosen(on) = s { Some((*on).into()) } else { None })
	}

	fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
		let parent = self.read(|page, i| page.parts[page.parts[i].parent].id)?;
		if parent == 0 { Err(nothing()) } else { Ok(self.other(parent)) }
	}
}

impl ISelectionProvider_Impl for Element_Impl {
	fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
		let chosen: Vec<u64> = self.read(|page, i| page.children(i).filter(|&c| page.parts[c].state == State::Chosen(true)).map(|c| page.parts[c].id).collect())?;
		Ok(objects(&chosen.into_iter().map(|id| self.other(id).into()).collect::<Vec<IUnknown>>()))
	}

	fn CanSelectMultiple(&self) -> Result<BOOL> {
		self.read(|page, i| (page.parts[i].state == State::Many).into())
	}

	fn IsSelectionRequired(&self) -> Result<BOOL> {
		Ok(false.into())
	}
}

impl IRangeValueProvider_Impl for Element_Impl {
	fn SetValue(&self, value: f64) -> Result<()> {
		let (from, to) = self.state(|s| if let State::Range { from, to, .. } = s { Some((*from, *to)) } else { None })?;
		if !(from..=to).contains(&value) {
			return Err(E_INVALIDARG.into());
		}
		self.ask(Do::Slide(value))
	}

	fn Value(&self) -> Result<f64> {
		self.state(|s| match s {
			State::Range { value, .. } => Some(*value),
			State::Done(done) => *done,
			_ => None,
		})
	}

	fn IsReadOnly(&self) -> Result<BOOL> {
		self.state(|s| Some(matches!(s, State::Done(_) | State::Words { fixed: true, .. } | State::Fold { .. }).into()))
	}

	fn Maximum(&self) -> Result<f64> {
		self.state(|s| Some(if let State::Range { to, .. } = s { *to } else { 1.0 }))
	}

	fn Minimum(&self) -> Result<f64> {
		self.state(|s| Some(if let State::Range { from, .. } = s { *from } else { 0.0 }))
	}

	fn LargeChange(&self) -> Result<f64> {
		self.SmallChange()
	}

	fn SmallChange(&self) -> Result<f64> {
		self.state(|s| Some(if let State::Range { step, .. } = s { *step } else { 0.0 }))
	}
}

impl IValueProvider_Impl for Element_Impl {
	fn SetValue(&self, value: &PCWSTR) -> Result<()> {
		if IRangeValueProvider_Impl::IsReadOnly(self)?.as_bool() {
			return Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into());
		}
		let text = if value.is_null() { String::new() } else { String::from_utf16_lossy(unsafe { value.as_wide() }) };
		self.ask(Do::Write(text))
	}

	fn Value(&self) -> Result<BSTR> {
		self.state(|s| match s {
			// 密码不能读出来。
			State::Words { secret: true, .. } => Some(BSTR::new()),
			State::Words { text, .. } => Some(BSTR::from_wide(text)),
			State::Fold { text, .. } => Some(BSTR::from(text)),
			_ => None,
		})
	}

	fn IsReadOnly(&self) -> Result<BOOL> {
		IRangeValueProvider_Impl::IsReadOnly(self)
	}
}

impl IExpandCollapseProvider_Impl for Element_Impl {
	fn Expand(&self) -> Result<()> {
		self.ask(Do::Fold(true))
	}

	fn Collapse(&self) -> Result<()> {
		self.ask(Do::Fold(false))
	}

	fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
		self.state(|s| if let State::Fold { open, .. } = s { Some(folded(*open)) } else { None })
	}
}

impl IScrollItemProvider_Impl for Element_Impl {
	fn ScrollIntoView(&self) -> Result<()> {
		self.ask(Do::Reveal)
	}
}

impl ITextProvider_Impl for Element_Impl {
	fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
		let (from, to) = self.state(|s| if let State::Words { selected, .. } = s { Some(*selected) } else { None })?;
		Ok(objects(&[self.range(from, to).into()]))
	}

	fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
		Ok(objects(&[self.DocumentRange()?.into()]))
	}

	fn RangeFromChild(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
		Err(nothing())
	}

	fn RangeFromPoint(&self, _: &UiaPoint) -> Result<ITextRangeProvider> {
		// 没有记每个字在哪里，给开头。
		Ok(self.range(0, 0))
	}

	fn DocumentRange(&self) -> Result<ITextRangeProvider> {
		let length = self.state(|s| if let State::Words { text, .. } = s { Some(text.len()) } else { None })?;
		Ok(self.range(0, length))
	}

	fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
		self.state(|s| if let State::Words { fixed: true, .. } = s { Some(SupportedTextSelection_None) } else { Some(SupportedTextSelection_Single) })
	}
}

/// 文字里的一段。
#[implement(ITextRangeProvider)]
struct Range {
	shelf: Arc<Shelf>,
	id: u64,
	span: Mutex<(usize, usize)>,
}

/// 这个位置是不是一个单位的开头。文字的两头都算。
fn begins(text: &[u16], at: usize, unit: TextUnit) -> bool {
	if at == 0 || at >= text.len() {
		return true;
	}
	match unit {
		TextUnit_Character => !crate::ui::edit::joined(Some(text[at - 1]), text[at]),
		// 后面的空白跟着前面的词。
		TextUnit_Word => {
			let (before, here) = (crate::ui::edit::sort(text[at - 1]), crate::ui::edit::sort(text[at]));
			here != 0 && before != here
		}
		TextUnit_Line | TextUnit_Paragraph => text[at - 1] == u16::from(b'\n'),
		_ => false,
	}
}

/// 往后或者往前走几个单位，返回到了哪里、走了几个。
fn walk(text: &[u16], mut at: usize, unit: TextUnit, count: i32) -> (usize, i32) {
	let mut done = 0;
	while done != count {
		let next = if count > 0 { (at + 1..=text.len()).find(|&i| begins(text, i, unit)) } else { (0..at).rev().find(|&i| begins(text, i, unit)) };
		let Some(next) = next else {
			break;
		};
		at = next;
		done += count.signum();
	}
	(at, done)
}

impl Range {
	/// 现在的文字，和这一段，超出去的算到最后。
	fn read(&self) -> Result<(Arc<[u16]>, usize, usize)> {
		let page = self.shelf.page();
		let part = page.find(self.id).map(|i| &page.parts[i]).ok_or_else(gone)?;
		let State::Words { text, secret: false, .. } = &part.state else {
			return Err(gone());
		};
		let text = text.clone();
		let (from, to) = *self.span();
		let from = from.min(text.len());
		let to = to.clamp(from, text.len());
		Ok((text, from, to))
	}

	fn span(&self) -> MutexGuard<'_, (usize, usize)> {
		self.span.lock().unwrap_or_else(|e| e.into_inner())
	}

	fn end(&self, endpoint: TextPatternRangeEndpoint) -> usize {
		let span = self.span();
		if endpoint == TextPatternRangeEndpoint_Start { span.0 } else { span.1 }
	}

	/// 挪一头，越过另一头时把它一起带走。
	fn put(&self, endpoint: TextPatternRangeEndpoint, at: usize) {
		let mut span = self.span();
		*span = if endpoint == TextPatternRangeEndpoint_Start { (at, span.1.max(at)) } else { (span.0.min(at), at) };
	}

	fn copy(&self, from: usize, to: usize) -> ITextRangeProvider {
		Self { shelf: self.shelf.clone(), id: self.id, span: Mutex::new((from, to)) }.into()
	}
}

fn other(range: Ref<ITextRangeProvider>) -> Result<ComObject<Range>> {
	range.ok()?.cast_object::<Range>().map_err(|_| E_INVALIDARG.into())
}

impl ITextRangeProvider_Impl for Range_Impl {
	fn Clone(&self) -> Result<ITextRangeProvider> {
		let (from, to) = *self.span();
		Ok(self.copy(from, to))
	}

	fn Compare(&self, range: Ref<ITextRangeProvider>) -> Result<BOOL> {
		let other = other(range)?;
		// 可能是和自己比，两把锁不能同时拿着。
		let span = *other.span();
		Ok((other.id == self.id && span == *self.span()).into())
	}

	fn CompareEndpoints(&self, endpoint: TextPatternRangeEndpoint, target: Ref<ITextRangeProvider>, target_end: TextPatternRangeEndpoint) -> Result<i32> {
		Ok(self.end(endpoint) as i32 - other(target)?.end(target_end) as i32)
	}

	fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> Result<()> {
		let (text, from, _) = self.read()?;
		let from = (0..=from).rev().find(|&i| begins(&text, i, unit)).unwrap_or(0);
		// 光标在最后时，前面的一个才有东西可念的只有整行整段。
		let to = walk(&text, from, unit, 1).0;
		*self.span() = (from, to);
		Ok(())
	}

	fn FindAttribute(&self, _: UIA_TEXTATTRIBUTE_ID, _: &VARIANT, _: BOOL) -> Result<ITextRangeProvider> {
		Err(nothing())
	}

	fn FindText(&self, wanted: &BSTR, backward: BOOL, ignore_case: BOOL) -> Result<ITextRangeProvider> {
		let (text, from, to) = self.read()?;
		let wanted: &[u16] = wanted;
		let fold = |unit: u16| if ignore_case.as_bool() { char::from_u32(unit.into()).and_then(|c| u16::try_from(c.to_lowercase().next()? as u32).ok()).unwrap_or(unit) } else { unit };
		let same = |i: &usize| text[*i..*i + wanted.len()].iter().zip(wanted).all(|(a, b)| fold(*a) == fold(*b));
		let mut places = from..(to + 1).saturating_sub(wanted.len()).max(from);
		let found = if wanted.is_empty() || wanted.len() > to - from { None } else if backward.as_bool() { places.rfind(same) } else { places.find(same) };
		found.map(|at| self.copy(at, at + wanted.len())).ok_or_else(nothing)
	}

	fn GetAttributeValue(&self, _: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
		let system = system().ok_or_else(nothing)?;
		let mut none = std::ptr::null_mut();
		unsafe {
			(system.unsupported)(&mut none).ok()?;
			Ok(VARIANT::from(IUnknown::from_raw(none)))
		}
	}

	fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
		Ok(array(VT_R8, std::iter::empty::<*const c_void>()))
	}

	fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
		Ok(element(&self.shelf, self.id))
	}

	fn GetText(&self, most: i32) -> Result<BSTR> {
		let (text, from, to) = self.read()?;
		let to = usize::try_from(most).map_or(to, |most| to.min(from + most));
		Ok(BSTR::from_wide(&text[from..to]))
	}

	fn Move(&self, unit: TextUnit, count: i32) -> Result<i32> {
		let (text, from, to) = self.read()?;
		let from = if from == to { from } else { (0..=from).rev().find(|&i| begins(&text, i, unit)).unwrap_or(0) };
		let (mut at, mut done) = walk(&text, from, unit, count);
		if from != to && at == text.len() && done > 0 {
			// 最后没有东西的地方不算一个单位。
			(at, done) = (walk(&text, at, unit, -1).0, done - 1);
		}
		*self.span() = (at, if from == to { at } else { walk(&text, at, unit, 1).0 });
		Ok(done)
	}

	fn MoveEndpointByUnit(&self, endpoint: TextPatternRangeEndpoint, unit: TextUnit, count: i32) -> Result<i32> {
		let (text, from, to) = self.read()?;
		let (at, done) = walk(&text, if endpoint == TextPatternRangeEndpoint_Start { from } else { to }, unit, count);
		self.put(endpoint, at);
		Ok(done)
	}

	fn MoveEndpointByRange(&self, endpoint: TextPatternRangeEndpoint, target: Ref<ITextRangeProvider>, target_end: TextPatternRangeEndpoint) -> Result<()> {
		let at = other(target)?.end(target_end);
		self.put(endpoint, at);
		Ok(())
	}

	fn Select(&self) -> Result<()> {
		let (from, to) = *self.span();
		self.shelf.ask(self.id, Do::Mark(from, to))
	}

	fn AddToSelection(&self) -> Result<()> {
		Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
	}

	fn RemoveFromSelection(&self) -> Result<()> {
		Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
	}

	fn ScrollIntoView(&self, _: BOOL) -> Result<()> {
		self.shelf.ask(self.id, Do::Reveal)
	}

	fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
		Ok(objects(&[]))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn part(id: u64, kind: Kind, name: &str, state: State) -> Part {
		Part { id, kind, name: name.to_owned(), state, ..Default::default() }
	}

	fn page(parts: Vec<Part>, focus: u64) -> Page {
		let window = Part::default();
		Page { parts: std::iter::once(window).chain(parts).collect(), focus, active: true }
	}

	fn script(text: &str) -> State {
		State::Words { text: text.encode_utf16().collect(), selected: (0, 0), fixed: false, secret: false }
	}

	#[test]
	fn tells_only_what_changed() {
		let old = page(vec![part(1, Kind::Check, "勾", State::On(Some(false))), part(2, Kind::Slider, "滑", State::Range { value: 1.0, from: 0.0, to: 5.0, step: 1.0 })], 1);
		assert_eq!(compare(&old, &old), []);
		let mut new = old.clone();
		new.parts[1].state = State::On(Some(true));
		new.parts[2].state = State::Range { value: 2.0, from: 0.0, to: 5.0, step: 1.0 };
		new.focus = 2;
		let news = [
			News::Property(1, UIA_ToggleToggleStatePropertyId, Value::Whole(1)),
			News::Property(2, UIA_RangeValueValuePropertyId, Value::Number(2.0)),
			News::Event(2, UIA_AutomationFocusChangedEventId),
		];
		assert_eq!(compare(&old, &new), news);
		// 不在前台时焦点变了不用说，回到前台时再说。
		new.active = false;
		assert_eq!(compare(&old, &new), news[..2]);
		let back = Page { active: true, ..new.clone() };
		assert_eq!(compare(&new, &back), [News::Event(2, UIA_AutomationFocusChangedEventId)]);
	}

	#[test]
	fn speaks_live_texts_and_new_parts() {
		let live = |id, name: &str| Part { live: true, ..part(id, Kind::Text, name, State::None) };
		let old = page(vec![live(1, "找到 3 项")], 0);
		assert_eq!(compare(&old, &page(vec![live(1, "找到 5 项")], 0)), [News::Event(1, UIA_LiveRegionChangedEventId), News::Property(1, UIA_NamePropertyId, Value::Text("找到 5 项".to_owned()))]);
		assert_eq!(compare(&old, &page(vec![live(1, "找到 3 项"), live(2, "没有")], 0)), [News::Structure, News::Event(2, UIA_LiveRegionChangedEventId)]);
	}

	#[test]
	fn keeps_passwords_quiet() {
		let secret = |text: &str| State::Words { text: text.encode_utf16().collect(), selected: (0, 0), fixed: false, secret: true };
		let news = compare(&page(vec![part(1, Kind::Edit, "密码", secret("a"))], 1), &page(vec![part(1, Kind::Edit, "密码", secret("ab"))], 1));
		assert_eq!(news, [News::Property(1, UIA_ValueValuePropertyId, Value::Text(String::new())), News::Event(1, UIA_Text_TextChangedEventId)]);
	}

	#[test]
	fn walks_by_character_word_and_line() {
		let text: Vec<u16> = "你好 ab😀\n第二行".encode_utf16().collect();
		let emoji = 5;
		assert_eq!(walk(&text, emoji, TextUnit_Character, 1), (emoji + 2, 1));
		assert_eq!(walk(&text, emoji + 2, TextUnit_Character, -1), (emoji, -1));
		assert_eq!(walk(&text, 0, TextUnit_Word, 1), (3, 1));
		assert_eq!(walk(&text, 0, TextUnit_Line, 1), (8, 1));
		// 走到头就停，说清走了几个。
		assert_eq!(walk(&text, 0, TextUnit_Line, 5), (text.len(), 2));
		assert_eq!(walk(&text, 0, TextUnit_Document, 1), (text.len(), 1));
		assert_eq!(walk(&text, 0, TextUnit_Character, -1), (0, 0));
	}

	/// 直接调接口，不建窗口，也不经过系统。
	#[test]
	fn answers_about_a_range() {
		let page = page(vec![part(7, Kind::Document, "正文", script("一二三\n四五六"))], 7);
		let shelf = Arc::new(Shelf { window: 0, owner: std::thread::current().id(), page: Mutex::new(page), ready: Condvar::new() });
		let range = |from, to| -> ITextRangeProvider { Range { shelf: shelf.clone(), id: 7, span: Mutex::new((from, to)) }.into() };
		let read = |r: &ITextRangeProvider| String::from_utf16_lossy(&unsafe { r.GetText(-1) }.unwrap());
		unsafe {
			let line = range(1, 1);
			line.ExpandToEnclosingUnit(TextUnit_Line).unwrap();
			assert_eq!(read(&line), "一二三\n");
			assert_eq!(line.Move(TextUnit_Line, 1).unwrap(), 1);
			assert_eq!(read(&line), "四五六");
			assert_eq!(line.Move(TextUnit_Line, 1).unwrap(), 0);
			assert_eq!(read(&line), "四五六");
			assert!(line.Compare(&line).unwrap().as_bool());
			let whole = range(0, 7);
			let found = whole.FindText(&BSTR::from("五"), false, false).unwrap();
			assert_eq!(found.CompareEndpoints(TextPatternRangeEndpoint_Start, &whole, TextPatternRangeEndpoint_Start).unwrap(), 5);
			found.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &whole, TextPatternRangeEndpoint_Start).unwrap();
			assert_eq!(read(&found), "一二三\n四五");
			// 起点越过了终点，终点跟着走。
			found.MoveEndpointByRange(TextPatternRangeEndpoint_End, &whole, TextPatternRangeEndpoint_Start).unwrap();
			assert_eq!(read(&found), "");
		}
	}
}
