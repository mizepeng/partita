//! 在隔离桌面和替身桌面上检查第一次运行：没有配置时的默认规则、欢迎语和它的三个回答。只动自己生成的测试文件夹。

use std::cell::Cell;

use super::check::*;
use super::check_commands::count;
use super::check_settings::now;
use super::*;
use crate::edition::Version;
use crate::ask::{Answer, Question};
use crate::settings::rules::{CATEGORIES, OrganizeRule};
use crate::text::Language;

thread_local! {
	static ANSWERED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// 准备好假桌面，但是没有配置文件。
pub fn prepare_welcome(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |_| {})?;
	// 这份配置是上面刚生成的。
	std::fs::remove_file(takeover.data.join("settings.json")).map_err(failed)?;
	Ok(Takeover { language: Some(Language::Chinese), ..takeover })
}

/// 再当一次第一次运行，用户这样回答。
fn again(app: &mut App, answer: usize) -> Result<()> {
	app.answers.push_back(Answer::Button(answer));
	app.desk.as_mut().expect("接管着").first = true;
	Ok(())
}

fn asked(app: &App, times: usize) -> bool {
	app.questions.iter().filter(|q| matches!(q, Question::Welcome { .. })).count() == times
}

pub fn welcome() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.push_back(act("欢迎语里选先创建一个空分区", |a| {
		a.answers.push_back(Answer::Button(1));
		Ok(())
	}));
	steps.extend(settled());
	steps.extend([
		check("接管以后问了一次", |a| asked(a, 1), 1.0),
		check("建了一个分区，正在改名", |a| count(a) == 1 && a.field.is_some(), 1.0),
		check("只提示了管理员身份，没有说升级", |a| a.notices.iter().map(|n| n.0.as_str()).eq(super::welcome::elevated().then_some(text::elevated_title())), 0.0),
		check("默认规则带着各个类别，排在快捷方式前面", |a| {
			let categories = CATEGORIES.map(|c| c.chinese);
			now(a).rules == OrganizeRule::defaults(categories) && now(a).rules[categories.len()].name == text::rule_shortcuts()
		}, 0.0),
		check("都记下来了", |a| {
			let kept = saved(a);
			kept.category_rules_migrated && kept.last_run_version.as_deref() == Some(Version::own().to_string().as_str()) && kept.elevated_notice_shown == super::welcome::elevated()
		}, 2.0),
		act("改名框按 Esc", |a| super::check_commands::write(a, "第一个", 0x1B)),
		check("改名框没了", |a| a.field.is_none(), 1.0),
		act("再来一次，选稍后", |a| again(a, 2)),
		check("告诉用户在后台运行", |a| asked(a, 2) && a.notices.last().is_some_and(|n| n.0 == text::running_in_background_title()), 1.0),
		act("再来一次，选一键整理", |a| {
			again(a, 0)?;
			// 接着的是整理前的确认，取消掉。
			a.answers.push_back(Answer::Button(1));
			Ok(())
		}),
		check("问了要不要整理", |a| asked(a, 3) && a.questions.len() == 4 && matches!(a.questions.last(), Some(Question::Message { .. })), 3.0),
		check("取消了就没有整理", |a| count(a) == 1, 0.5),
		act("当作从旧版本升级上来，管理员的提示已经说过", |a| {
			a.notices.clear();
			a.desk.as_mut().expect("接管着").settings.last_run_version = Some("0.0.9".to_owned());
			a.desk.as_mut().expect("接管着").settings.elevated_notice_shown = true;
			a.give_notices();
			a.give_notices();
			Ok(())
		}),
		check("说了一次已更新，没有别的", |a| a.notices.len() == 1 && a.notices[0].0 == text::updated_title(&Version::own().to_string()), 0.0),
		act("真的打开那个窗口，自己按 Esc", |a| {
			a.probe = "ask";
			let Some(Question::Welcome { title, text, buttons, .. }) = a.questions.iter().find(|q| matches!(q, Question::Welcome { .. })).cloned() else {
				return Ok(());
			};
			// 不要求存图时存在测试文件夹里，跑完就删。
			let folder = a.sketches.clone().unwrap_or_else(|| desk(a).store_folder().to_owned());
			let question = Question::Welcome { title, text, buttons, sketch: Some(folder.join("欢迎.png")) };
			a.ask(question, |_, answer| {
				ANSWERED.set(if let Answer::Button(button) = answer { Some(button) } else { None });
				Ok(())
			})
		}),
		check("当作选了稍后", |_| ANSWERED.get() == Some(2), 10.0),
		Step::Quit,
	]);
	steps
}
