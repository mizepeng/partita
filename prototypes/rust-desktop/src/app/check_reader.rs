//! 在隔离桌面上当一回屏幕阅读器：用系统的 UI Automation 读桌面、设置窗口和预览窗口，再照读到的名字去操作。
//!
//! 只读自己的窗口，从窗口句柄开始找，不按屏幕上的位置找，也不登记要收事件。

use std::sync::Mutex;
use std::time::Instant;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Accessibility::*;
use windows::core::BSTR;

use super::check::*;
use super::check_preview::change;
use super::check_settings::tap;
use super::*;
use crate::settings::{HideTarget, PreviewProvider, PrivacyReveal};
use crate::text::{find, lock as words};
use crate::text::settings::{self as t, Page};

/// 照名字找到控件以后做什么。
#[derive(Clone, Debug)]
enum Hand {
	Read,
	Press(&'static str, String),
	Toggle(String),
	/// 选中，`true` 是在原来的之外再加上。
	Pick(&'static str, String, bool),
	Drop(String),
	Slide(String, f64),
	Write(String, String),
	Fold(String, bool),
	/// 从头读三个词，再读第二行，最后把光标放到末尾。
	Words(String),
	Reveal(&'static str, String),
	Focus(&'static str, String),
}

/// 读到的，一行一个控件。读的时候是空的。
static READ: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// 要认的控件种类和写出来的名字。
const KINDS: [(UIA_CONTROLTYPE_ID, &str); 17] = [
	(UIA_WindowControlTypeId, "窗口"),
	(UIA_PaneControlTypeId, "窗格"),
	(UIA_GroupControlTypeId, "一组"),
	(UIA_ListControlTypeId, "列表"),
	(UIA_ListItemControlTypeId, "一项"),
	(UIA_ButtonControlTypeId, "按钮"),
	(UIA_CheckBoxControlTypeId, "勾选"),
	(UIA_RadioButtonControlTypeId, "单选"),
	(UIA_TabControlTypeId, "标签条"),
	(UIA_TabItemControlTypeId, "标签"),
	(UIA_HyperlinkControlTypeId, "链接"),
	(UIA_ComboBoxControlTypeId, "下拉"),
	(UIA_SliderControlTypeId, "滑块"),
	(UIA_EditControlTypeId, "输入框"),
	(UIA_TextControlTypeId, "文字"),
	(UIA_DocumentControlTypeId, "正文"),
	(UIA_ImageControlTypeId, "图片"),
];

struct Client {
	walker: IUIAutomationTreeWalker,
	root: IUIAutomationElement,
}

fn plain(text: Result<BSTR>) -> String {
	text.map(|t| String::from_utf16_lossy(&t)).unwrap_or_default()
}

fn kind(element: &IUIAutomationElement) -> &'static str {
	let id = unsafe { element.CurrentControlType() }.unwrap_or_default();
	KINDS.iter().find(|k| k.0 == id).map_or("别的", |k| k.1)
}

impl Client {
	fn new(window: isize) -> Result<Self> {
		unsafe {
			let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
			Ok(Self { walker: automation.ControlViewWalker()?, root: automation.ElementFromHandle(HWND(window as *mut _))? })
		}
	}

	/// 挨个走一遍，`visit` 返回真就停下。
	fn walk(&self, element: &IUIAutomationElement, depth: usize, visit: &mut impl FnMut(&IUIAutomationElement, usize) -> bool) -> bool {
		if visit(element, depth) {
			return true;
		}
		let mut next = unsafe { self.walker.GetFirstChildElement(element) }.ok();
		while let Some(child) = next {
			if self.walk(&child, depth + 1, visit) {
				return true;
			}
			next = unsafe { self.walker.GetNextSiblingElement(&child) }.ok();
		}
		false
	}

	fn find(&self, wanted: &str, name: &str) -> Result<IUIAutomationElement> {
		let mut found = None;
		self.walk(&self.root, 0, &mut |element, _| {
			let same = kind(element) == wanted && unsafe { element.CurrentName() }.is_ok_and(|n| n == *name);
			if same {
				found = Some(element.clone());
			}
			same
		});
		found.ok_or_else(|| Error::new(windows::Win32::Foundation::E_FAIL, format!("没有{wanted}「{name}」")))
	}

	fn line(element: &IUIAutomationElement, depth: usize) -> String {
		unsafe {
			let mut line = format!("{}{} {}", "\t".repeat(depth), kind(element), plain(element.CurrentName()));
			let mut add = |text: String| line.push_str(&format!("｜{text}"));
			if let Ok(p) = element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
				add(["没勾", "勾着", "不定"][p.CurrentToggleState().map_or(2, |s| s.0 as usize)].to_owned());
			}
			if let Ok(p) = element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
				&& p.CurrentIsSelected().is_ok_and(|s| s.as_bool())
			{
				add("选着".to_owned());
			}
			if let Ok(p) = element.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
				add(format!("{} 从 {} 到 {}", p.CurrentValue().unwrap_or(f64::NAN), p.CurrentMinimum().unwrap_or(f64::NAN), p.CurrentMaximum().unwrap_or(f64::NAN)));
			}
			if let Ok(p) = element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
				add(if p.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Expanded) { "展开" } else { "收着" }.to_owned());
			}
			if let Ok(p) = element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
				add(format!("值「{}」", plain(p.CurrentValue())));
			}
			if element.CurrentIsPassword().is_ok_and(|p| p.as_bool()) {
				add("密码".to_owned());
			}
			if !element.CurrentIsEnabled().is_ok_and(|e| e.as_bool()) {
				add("不能用".to_owned());
			}
			if element.CurrentIsOffscreen().is_ok_and(|o| o.as_bool()) {
				add("看不见".to_owned());
			}
			if element.CurrentHasKeyboardFocus().is_ok_and(|f| f.as_bool()) {
				add("焦点".to_owned());
			}
			let r = element.CurrentBoundingRectangle().unwrap_or_default();
			add(format!("{},{},{},{}", r.left, r.top, r.right - r.left, r.bottom - r.top));
			line
		}
	}

	fn act(&self, hand: &Hand) -> Result<Vec<String>> {
		let mut lines = Vec::new();
		unsafe {
			match hand {
				Hand::Read => {}
				Hand::Press(kind, name) => self.find(kind, name)?.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke()?,
				Hand::Toggle(name) => self.find("勾选", name)?.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.Toggle()?,
				Hand::Pick(kind, name, add) => {
					let pattern: IUIAutomationSelectionItemPattern = self.find(kind, name)?.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
					if *add { pattern.AddToSelection()? } else { pattern.Select()? }
				}
				Hand::Drop(name) => self.find("一项", name)?.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?.RemoveFromSelection()?,
				Hand::Slide(name, value) => self.find("滑块", name)?.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)?.SetValue(*value)?,
				Hand::Write(name, text) => self.find("输入框", name)?.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?.SetValue(&BSTR::from(text))?,
				Hand::Fold(name, open) => {
					let pattern: IUIAutomationExpandCollapsePattern = self.find("下拉", name)?.GetCurrentPatternAs(UIA_ExpandCollapsePatternId)?;
					if *open { pattern.Expand()? } else { pattern.Collapse()? }
				}
				Hand::Words(kind) => lines = self.words(kind)?,
				Hand::Reveal(kind, name) => self.find(kind, name)?.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)?.ScrollIntoView()?,
				Hand::Focus(kind, name) => self.find(kind, name)?.SetFocus()?,
			}
		}
		Ok(lines)
	}

	/// 逐字逐词地读第一个这种控件里的文字。
	fn words(&self, wanted: &str) -> Result<Vec<String>> {
		let mut found = None;
		self.walk(&self.root, 0, &mut |element, _| {
			if kind(element) == wanted {
				found = Some(element.clone());
			}
			found.is_some()
		});
		let element = found.ok_or_else(|| Error::new(windows::Win32::Foundation::E_FAIL, format!("没有{wanted}")))?;
		unsafe {
			let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId)?;
			let whole = pattern.DocumentRange()?;
			let mut lines = vec![format!("全文「{}」", plain(whole.GetText(200)))];
			let range = whole.Clone()?;
			for (unit, name) in [(TextUnit_Character, "字"), (TextUnit_Word, "词"), (TextUnit_Line, "行")] {
				range.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &whole, TextPatternRangeEndpoint_Start)?;
				range.MoveEndpointByRange(TextPatternRangeEndpoint_End, &whole, TextPatternRangeEndpoint_Start)?;
				range.ExpandToEnclosingUnit(unit)?;
				let first = plain(range.GetText(100));
				let moved = range.Move(unit, 1)?;
				lines.push(format!("{name}「{first}」「{}」{moved}", plain(range.GetText(100))));
			}
			if let Ok(found) = whole.FindText(&BSTR::from("第二"), false, false) {
				lines.push(format!("找到「{}」，在它前面有 {} 个字", plain(found.GetText(-1)), found.CompareEndpoints(TextPatternRangeEndpoint_Start, &whole, TextPatternRangeEndpoint_Start)?));
			}
			Ok(lines)
		}
	}
}

/// 在另一个线程里照 `hand` 做，做完等一小会儿再从头读一遍。
fn send(window: HWND, hand: Hand) {
	let window = window.0 as isize;
	*READ.lock().unwrap() = None;
	std::thread::spawn(move || {
		let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
		let started = Instant::now();
		let read = || -> Result<Vec<String>> {
			let client = Client::new(window)?;
			let mut lines = client.act(&hand)?;
			if !matches!(hand, Hand::Read | Hand::Words(_)) {
				std::thread::sleep(Duration::from_millis(400));
			}
			client.walk(&client.root, 0, &mut |element, depth| {
				lines.push(Client::line(element, depth));
				false
			});
			Ok(lines)
		};
		let lines = read().unwrap_or_else(|error| vec![format!("出错了：{error}")]);
		log(format_args!("读屏：{hand:?}，读到 {} 行，用了 {} 毫秒", lines.len(), started.elapsed().as_millis()));
		lines.iter().for_each(|line| log(format_args!("　{line}")));
		*READ.lock().unwrap() = Some(lines);
	});
}

/// 对桌面上接鼠标的窗口做。
fn on_desktop(app: &App, hand: Hand) -> Result<()> {
	send(app.screens[0].input, hand);
	Ok(())
}

/// 对接键盘的窗口做，屏幕阅读器从有焦点的窗口问起。
fn on_focus(_: &App, hand: Hand) -> Result<()> {
	send(focus::window(), hand);
	Ok(())
}

/// 一个子进程正显示着的窗口。
fn window_of(process: u32) -> Option<HWND> {
	unsafe extern "system" fn each(window: HWND, into: LPARAM) -> BOOL {
		let into = unsafe { &mut *(into.0 as *mut (u32, Option<HWND>)) };
		if layers::process_of(window) == into.0 && unsafe { IsWindowVisible(window) }.as_bool() {
			into.1 = Some(window);
		}
		true.into()
	}
	let mut found = (process, None);
	let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
	found.1
}

fn panel(app: &App) -> Option<HWND> {
	window_of(app.panels.last()?.process.load(Ordering::Relaxed))
}

fn on_panel(app: &App, hand: Hand) -> Result<()> {
	send(panel(app).expect("窗口开着"), hand);
	Ok(())
}

fn on_preview(app: &App, hand: Hand) -> Result<()> {
	send(window_of(app.preview.as_ref().expect("预览开着").process.load(Ordering::Relaxed)).expect("预览窗口开着"), hand);
	Ok(())
}

/// 读到了合要求的一行。
fn told(wanted: impl Fn(&str) -> bool) -> bool {
	READ.lock().unwrap().as_ref().is_some_and(|lines| lines.iter().any(|l| wanted(l.trim_start_matches('\t'))))
}

/// 读到了这种控件，后面写着这些。
fn has(kind: &str, name: &str, marks: &[&str]) -> bool {
	let head = format!("{kind} {name}｜");
	told(|l| l.starts_with(&head) && marks.iter().all(|m| l[head.len() - '｜'.len_utf8()..].contains(&format!("｜{m}"))))
}

fn count(kind: &str) -> usize {
	READ.lock().unwrap().as_ref().map_or(0, |lines| lines.iter().filter(|l| l.trim_start_matches('\t').starts_with(&format!("{kind} "))).count())
}

/// 这一行里没有这个记号。
fn lacks(kind: &str, name: &str, mark: &str) -> bool {
	has(kind, name, &[]) && !has(kind, name, &[mark])
}

/// 设置窗口搜到的第几个结果。导航也是一列，所以要先看着在搜。
fn result(index: usize) -> Option<String> {
	let lines = READ.lock().unwrap();
	let list = lines.as_ref()?.iter().map(|l| l.trim_start_matches('\t')).skip_while(|l| !l.starts_with(&format!("列表 {}｜", t::setting_matches())));
	list.skip(1).map_while(|l| l.strip_prefix("一项 ")).nth(index).and_then(|l| l.split('｜').next()).map(str::to_owned)
}

/// 「工作」里第几个图标的名称，和显示的一样不带扩展名。
fn called(app: &App, index: usize) -> String {
	fence(app, "工作").items()[index].name.clone()
}

pub fn prepare_reader(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |_| {})
}

pub fn read_aloud() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4 && !a.loading() && !a.flying(), 5.0),
		act("读桌面", |a| on_desktop(a, Hand::Read)),
		check("分区、标签和按钮都有名字", |_| has("一组", "工作", &[]) && has("一组", "映射", &[]) && has("标签条", "", &[]) && has("标签", "前一个", &[]) && has("标签", "后一个", &[]) && has("按钮", text::fence_menu_tip(), &[]) && has("按钮", text::roll_tip(false), &[]), 10.0),
		check("图标一个不少", |a| {
			let all = a.places().len();
			let named = a.places().iter().all(|&at| has("一项", &a.item(at).name, &[]));
			all > 12 && count("一项") == all && named
		}, 1.0),
		check("位置和画的一样", |a| {
			let at = inside(a, "工作", &names(a, "工作")[0]);
			let area = a.icon_area(at);
			has("一项", &a.item(at).name, &[&format!("{},{},{},{}", area.left, area.top, area.width(), area.height())])
		}, 1.0),
		act("选中一个图标", |a| on_desktop(a, Hand::Pick("一项", called(a, 1), false))),
		check("真的选中了，焦点在它上面", |a| {
			fence(a, "工作").items()[1].selected && a.chosen_items().len() == 1 && has("一项", &called(a, 1), &["选着", "焦点"])
		}, 10.0),
		act("再加上一个", |a| on_desktop(a, Hand::Pick("一项", called(a, 3), true))),
		check("两个都选着", |a| a.chosen_items().len() == 2 && has("一项", &called(a, 1), &["选着"]) && has("一项", &called(a, 3), &["选着"]), 10.0),
		act("去掉一个", |a| on_desktop(a, Hand::Drop(called(a, 1)))),
		check("只剩后面那个", |a| a.chosen_items().len() == 1 && lacks("一项", &called(a, 1), "选着"), 10.0),
		act("用键盘往前走一格", |a| {
			a.key(crate::keys::Key::Go(crate::keys::Toward::Left), Mods::default())?;
			on_desktop(a, Hand::Read)
		}),
		check("焦点跟过去了", |a| has("一项", &called(a, 2), &["选着", "焦点"]), 10.0),
		act("焦点放到映射分区里", |a| on_desktop(a, Hand::Focus("一项", "映射甲.txt".to_owned()))),
		check("只选中它，按键归映射分区管", |a| a.chosen_items().len() == 1 && a.focus == Some(tab(a, "映射").number) && has("一项", "映射甲.txt", &["选着", "焦点"]), 10.0),
		act("点了分区，焦点在接键盘的窗口上，读它", |a| {
			super::check_keyboard::ask_to_activate(a.screens[0].input);
			on_focus(a, Hand::Read)
		}),
		check("说的是同一份，焦点也对", |a| focus::held() && has("一项", "映射甲.txt", &["选着", "焦点"]) && count("一项") == a.places().len(), 10.0),
		check("位置还是在分区里", |a| {
			let area = a.icon_area(inside(a, "映射", "映射甲.txt"));
			has("一项", "映射甲.txt", &[&format!("{},{},{},{}", area.left, area.top, area.width(), area.height())])
		}, 1.0),
		act("读接鼠标的窗口", |a| on_desktop(a, Hand::Read)),
		check("焦点不说两遍", |_| has("一项", "映射甲.txt", &["选着"]) && lacks("一项", "映射甲.txt", "焦点"), 10.0),
		act("从接键盘的窗口选中一个", |a| on_focus(a, Hand::Pick("一项", called(a, 1), false))),
		check("真的选中了", |a| fence(a, "工作").items()[1].selected && a.chosen_items().len() == 1 && has("一项", &called(a, 1), &["选着", "焦点"]), 10.0),
		act("按一下就打开", |a| {
			NOTED.set(a.opened as u64);
			on_desktop(a, Hand::Press("一项", called(a, 0)))
		}),
		check("打开了一次", |a| a.opened as u64 == NOTED.get() + 1 && has("一项", &called(a, 0), &["选着"]), 10.0),
		act("换标签", |a| on_desktop(a, Hand::Pick("标签", "后一个".to_owned(), false))),
		check("换过去了", |a| fence(a, "后一个").tab().group.title == "后一个" && has("标签", "后一个", &["选着"]) && lacks("标签", "前一个", "选着"), 10.0),
		act("锁上一个分区", |a| {
			let number = tab(a, "映射").number;
			a.guard(number, true);
			a.relock(number);
			on_desktop(a, Hand::Read)
		}),
		check("锁着的不说里面有什么", |a| a.sealed(tab(a, "映射").number) && has("一组", "映射", &[]) && has("按钮", words::lock_tip(true), &[]) && count("一项") == a.places().len() && !told(|l| l.contains(".txt")), 10.0),
		act("解开", |a| {
			let number = tab(a, "映射").number;
			a.guard(number, false);
			change(a, |s| {
				(s.privacy_mode, s.privacy_reveal) = (true, PrivacyReveal::Never);
				let all = crate::settings::PrivacyContent { icons: true, names: true, titles: true, ..Default::default() };
				let areas = &mut s.privacy_areas;
				(areas.desktop_icons, areas.desktop_fences, areas.portal_fences, areas.smart_fences) = (all, all, all, all);
			})?;
			on_desktop(a, Hand::Read)
		}),
		check("隐私模式里不说名称", |a| count("一项") == a.places().len() && a.places().iter().all(|&at| !told(|l| l.contains(&a.item(at).name))) && !told(|l| l.contains("映射") || l.contains("工作")) && has("一组", text::hidden_name(), &[]), 10.0),
		act("关掉隐私模式", |a| change(a, |s| s.privacy_mode = false)),
		// 设置窗口。
		act("打开设置", |a| {
			a.open_settings(Some(Page::Appearance));
			Ok(())
		}),
		check("打开了", |a| panel(a).is_some(), 5.0),
		Step::Wait(0.6),
		act("读设置窗口", |a| on_panel(a, Hand::Read)),
		check("导航是一个列表，选着「外观」", |_| has("一项", Page::Appearance.name(), &["选着"]) && lacks("一项", Page::General.name(), "选着") && has("输入框", find::title(), &[]) && has("按钮", t::minimize_window(), &[]), 10.0),
		check("每个能操作的都有名字", |_| !told(|l| ["按钮 ｜", "勾选 ｜", "单选 ｜", "下拉 ｜", "滑块 ｜", "输入框 ｜", "链接 ｜", "一项 ｜"].iter().any(|h| l.starts_with(h))), 1.0),
		// 和正式版一样，导航里选中就换页，不用再按。
		act("选中「常规」", |a| on_panel(a, Hand::Pick("一项", Page::General.name().to_owned(), false))),
		check("选中就换页", |_| has("一项", Page::General.name(), &["选着", "焦点"]) && has("下拉", t::language_title(), &[]), 3.0),
		act("换到「桌面」", |a| on_panel(a, Hand::Press("一项", Page::Desktop.name().to_owned()))),
		check("换过去了", |_| has("一项", Page::Desktop.name(), &["选着"]) && has("勾选", t::double_click_hide_label(), &["勾着"]), 10.0),
		act("展开「双击」", |a| on_panel(a, Hand::Fold(text::menu_double_click().to_owned(), true))),
		check("里面的各项都在", |_| has("一项", text::hide_icons(), &[]), 10.0),
		act("选中一项，再收起来", |a| on_panel(a, Hand::Pick("一项", text::hide_icons().to_owned(), false))),
		check("选中就换成它", |a| desk(a).settings.double_click_target == HideTarget::Icons && has("下拉", text::menu_double_click(), &["收着", &format!("值「{}」", text::hide_icons())]), 3.0),
		act("取消一个勾", |a| on_panel(a, Hand::Toggle(t::double_click_hide_label().to_owned()))),
		check("真的取消了", |a| !desk(a).settings.double_click_to_hide && has("勾选", t::double_click_hide_label(), &["没勾"]), 10.0),
		act("到「常规」", |a| tap(a, Page::General.name())),
		Step::Wait(0.4),
		act("展开语言", |a| on_panel(a, Hand::Fold(t::language_title().to_owned(), true))),
		check("里面的各项都在", |_| has("下拉", t::language_title(), &["展开"]) && has("一项", "English", &[]), 10.0),
		act("收起来", |a| on_panel(a, Hand::Fold(t::language_title().to_owned(), false))),
		check("收起来了", |_| has("下拉", t::language_title(), &["收着"]) && !has("一项", "English", &[]), 10.0),
		act("焦点放到搜索框里", |a| on_panel(a, Hand::Focus("输入框", find::title().to_owned()))),
		check("焦点过去了", |_| has("输入框", find::title(), &["焦点"]), 10.0),
		act("在搜索框里写字", |a| on_panel(a, Hand::Write(find::title().to_owned(), "圆角".to_owned()))),
		check("找到了，写着的也对", |_| has("输入框", find::title(), &["值「圆角」"]) && has("列表", t::setting_matches(), &[]) && count("一项") > 0, 10.0),
		act("找有好几个结果的", |a| on_panel(a, Hand::Write(find::title().to_owned(), "分区".to_owned()))),
		check("先选着第一个", |_| result(0).is_some_and(|name| has("一项", &name, &["选着"])) && result(1).is_some_and(|name| lacks("一项", &name, "选着")), 10.0),
		act("选中第二个", |a| on_panel(a, Hand::Pick("一项", result(1).expect("刚看过有"), false))),
		check("只是选着它，还没有跳过去", |_| has("输入框", find::title(), &["值「分区」"]) && result(0).is_some_and(|name| lacks("一项", &name, "选着")) && result(1).is_some_and(|name| has("一项", &name, &["选着"])), 3.0),
		act("找一个没有的", |a| on_panel(a, Hand::Write(find::title().to_owned(), "没有这样的设置".to_owned()))),
		check("说没有找到", |_| has("文字", t::search_no_matches(), &[]), 10.0),
		act("清空", |a| on_panel(a, Hand::Write(find::title().to_owned(), String::new()))),
		check("导航回来了", |_| has("一项", Page::Appearance.name(), &[]), 10.0),
		act("到「外观」", |a| tap(a, Page::Appearance.name())),
		Step::Wait(0.4),
		act("拖一个滑块", |a| on_panel(a, Hand::Slide(t::section_opacity().to_owned(), 60.0))),
		check("值换了", |_| has("滑块", t::section_opacity(), &["60 从"]), 10.0),
		act("看不见的滚出来", |a| on_panel(a, Hand::Reveal("滑块", t::section_opacity().to_owned()))),
		check("看得见了", |_| lacks("滑块", t::section_opacity(), "看不见"), 10.0),
		act("关上设置", |a| on_panel(a, Hand::Press("按钮", text::close().to_owned()))),
		check("关上了", |a| a.panels.is_empty(), 10.0),
		// 预览窗口。
		act("写一个文件来预览", |a| {
			let folder = tab(a, "映射").group.folder.clone().expect("是映射分区");
			change(a, |s| s.set_preview(PreviewProvider::BuiltIn))?;
			std::fs::write(folder.join("念一念.txt"), "你好 world，再见。\n第二行 123\n").map_err(|_| Error::from_thread())
		}),
		check("列出来了", |a| names(a, "映射").iter().any(|n| n == "念一念.txt"), 5.0),
		act("预览它", |a| {
			let at = inside(a, "映射", "念一念.txt");
			a.focus = Some(tab(a, "映射").number);
			a.land_on(at, false);
			a.key(crate::keys::Key::Preview, Mods::default())
		}),
		check("打开了", |a| a.preview.as_ref().and_then(|p| window_of(p.process.load(Ordering::Relaxed))).is_some(), 8.0),
		Step::Wait(1.0),
		act("读正文", |a| on_preview(a, Hand::Words("正文".to_owned()))),
		check("一个字、一个词、一行地读都对", |_| told(|l| l.starts_with("全文「你好 world")) && told(|l| l == "字「你」「好」1") && told(|l| l == "词「你好 」「world」1") && told(|l| l.starts_with("行「你好 world，再见。") && l.contains("「第二行 123")) && told(|l| l.starts_with("找到「第二」")), 10.0),
		check("焦点在正文上", |_| told(|l| l.starts_with("正文 念一念.txt｜") && l.contains("｜焦点")), 1.0),
		check("窗口上的按钮都有名字", |_| !told(|l| l.starts_with("按钮 ｜")) && count("按钮") > 3, 1.0),
		act("收起预览", |a| {
			a.close_preview(false);
			Ok(())
		}),
		Step::Wait(0.3),
		Step::Quit,
	]);
	steps
}
