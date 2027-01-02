//! 在隔离桌面上检查「关于」页：赞助版的激活和卡片。激活码用现做的密钥签，不认真的公钥。网页只记下来，不真的打开。

use std::cell::RefCell;

use super::check::*;
use super::check_commands::count;
use super::check_settings::{finds, look, over, pick, probe, shows, tap};
use super::*;
use crate::entries::Entry;
use crate::panel::Sent;
use crate::sponsor;
use crate::text::settings::{self as t, Page};
use crate::ui::window::{Probe, Stroke};

pub fn prepare_about(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |_| {})?;
	CODE.set(sponsor::sample(&takeover.data, 1, 7).map_err(failed)?);
	Ok(takeover)
}

thread_local! {
	/// 现做的激活码。
	static CODE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// 要求存图时存一张。
fn sketch(app: &App, name: &str) {
	if let Some(folder) = &app.sketches {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("关于-{name}.png")))));
	}
}

/// 换掉激活码的框里的字，不按回车。
fn paste(app: &mut App, code: &str) -> Result<()> {
	probe(app, Probe::Write(t::activate_sponsor_title().to_owned(), code.to_owned()))
}

fn enter(app: &App) {
	app.tell_panel(Sent::Probe(Probe::Press(Stroke { code: 0x0D, ..Default::default() })));
}

/// 托盘菜单里有没有「支持作者」。
fn offered(app: &App) -> bool {
	app.tray_entries().is_some_and(|(entries, _)| entries.iter().any(|e: &Entry| e.text == t::support_author_menu()))
}

fn licensed(app: &App) -> bool {
	desk(app).store_folder().join("sponsor-license.json").exists()
}

pub fn about_page() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("没激活过，托盘菜单里有支持作者", |a| offered(a) && desk(a).supporter.is_none(), 1.0),
		act("从托盘菜单选它", |a| {
			NOTED.set(a.opened as u64);
			// 两种语言都能查。
			a.probe = Box::leak(format!("choose:{}", t::support_author_menu()).into_boxed_str());
			a.tray_menu(blank(a));
			Ok(())
		}),
		check("交给资源管理器打开商品页", |a| a.opened as u64 == NOTED.get() + 1 && count(a) > 0, 3.0),
		act("打开设置的关于页", |a| {
			a.open_settings(Some(Page::About));
			look(a)
		}),
		check("导航底下有支持作者，页里有激活的地方", |a| {
			shows(a, &format!("{}：按钮", t::support_author())) && shows(a, &format!("×{}：按钮", t::activate_sponsor_button())) && shows(a, &format!("文字：{}", t::activate_sponsor_hint()))
		}, 3.0),
		act("点支持作者", |a| {
			sketch(a, "没激活");
			tap(a, t::support_author())
		}),
		check("打开的是商品页", |a| a.replies.iter().any(|r| r == sponsor::PAGE), 2.0),
		act("点购买赞助版", |a| tap(a, t::buy_sponsor_link())),
		check("也是它", |a| a.replies.iter().any(|r| r == sponsor::PAGE), 2.0),
		act("粘贴半截激活码，按回车", |a| {
			let half = CODE.with_borrow(|c| c[..40].to_owned());
			paste(a, &half)?;
			enter(a);
			look(a)
		}),
		check("说不完整", |a| shows(a, &format!("文字：{}", t::sponsor_code_incomplete())) && !licensed(a), 2.0),
		act("改一个字", |a| {
			let mut wrong = CODE.with_borrow(Clone::clone);
			let last = if wrong.ends_with('7') { '8' } else { '7' };
			wrong.pop();
			wrong.push(last);
			sketch(a, "不完整");
			paste(a, &wrong)?;
			look(a)
		}),
		check("上一次的提示收起了", |a| finds(a, |l| l == format!("{}：按钮", t::activate_sponsor_button())) && !a.replies.last().is_some_and(|r| r.contains(t::sponsor_code_incomplete())), 2.0),
		act("按激活", |a| {
			tap(a, t::activate_sponsor_button())?;
			look(a)
		}),
		check("说无效", |a| shows(a, &format!("文字：{}", t::sponsor_code_invalid())) && !licensed(a), 2.0),
		act("粘贴整条私信", |a| {
			let message = CODE.with_borrow(|c| format!("感谢支持！激活码：\n{c}\n请妥善保管。"));
			paste(a, &message)?;
			enter(a);
			Ok(())
		}),
		check("存下来了，主程序也知道了", |a| licensed(a) && desk(a).supporter.is_some_and(|s| (s.batch, s.serial) == (1, 7)), 2.0),
		act("刚激活", |a| {
			sketch(a, "刚激活");
			Ok(())
		}),
		Step::Wait(0.2),
		act("长高的时候", |a| {
			sketch(a, "长高");
			Ok(())
		}),
		Step::Wait(0.9),
		act("画到一半", |a| {
			sketch(a, "画到一半");
			look(a)
		}),
		check("换成赞助版的卡片，写着编号", |a| shows(a, &format!("文字：{}", t::sponsor_thanks_title())) && shows(a, "文字：1-0007"), 2.0),
		check("支持作者和输入框都收起，说激活成功", |a| {
			shows(a, &format!("文字：{}", t::sponsor_activated())) && a.replies.last().is_some_and(|r| !r.lines().any(|l| l == format!("{}：按钮", t::support_author()) || l.contains(t::buy_sponsor_link())))
		}, 2.0),
		check("托盘菜单里也没有了", |a| !offered(a), 1.0),
		Step::Wait(1.0),
		act("扫光", |a| {
			sketch(a, "扫光");
			Ok(())
		}),
		Step::Wait(2.0),
		act("播完", |a| {
			sketch(a, "播完");
			look(a)
		}),
		// 卡片上只有图标没有名字。
		act("鼠标移到格律图标上", |a| over(a, "")),
		check("是小手", |a| shows(a, "指针：小手"), 2.0),
		act("移到普通按钮上", |a| over(a, t::feedback_button())),
		check("是箭头", |a| shows(a, "指针：箭头"), 2.0),
		act("移到链接上", |a| over(a, t::website_link())),
		check("又是小手", |a| shows(a, "指针：小手"), 2.0),
		check("感谢的链接在", |a| finds(a, |l| l.ends_with("→：按钮")), 2.0),
		act("点它", |a| {
			let link = a.replies.iter().flat_map(|r| r.lines()).find_map(|l| l.strip_suffix("：按钮").filter(|l| l.ends_with('→')).map(str::to_owned)).unwrap_or_default();
			tap(a, &link)?;
			look(a)
		}),
		check("到了致谢页", |a| shows(a, &format!("{}：一项 是", Page::Credits.name())), 2.0),
		act("关掉设置", |a| {
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("关掉了", |a| a.panels.is_empty(), 3.0),
		act("再打开", |a| {
			a.open_settings(Some(Page::About));
			look(a)
		}),
		check("还是赞助版，激活卡片不再出现", |a| {
			shows(a, "文字：1-0007") && a.replies.last().is_some_and(|r| !r.contains(t::activate_sponsor_title()) && !r.contains(t::sponsor_activated()))
		}, 3.0),
		act("换成英文界面看一眼卡片", |a| {
			sketch(a, "再打开");
			tap(a, Page::General.name())?;
			pick(a, t::language_title(), t::language_name(crate::settings::LanguagePreference::English))
		}),
		Step::Quit,
	]);
	steps
}
