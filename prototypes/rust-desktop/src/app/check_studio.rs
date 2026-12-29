//! 在隔离桌面和替身桌面上检查液态玻璃编辑器：调参数、预设、画质、在分区上预览、应用和各种关闭的时机。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, empty, number, yes};
use super::check_settings::{finds, look, now, pick, probe, shows, slide, tap};
use super::panels::Aim;
use super::*;
use crate::panel::{Reply, Sent};
use crate::settings::glass::{GlassQuality, GlassStyle, PRESETS};
use crate::settings::{AppSettings, BackgroundEffect, FenceSettings};
use crate::text::settings as t;
use crate::ui::window::{Probe, Stroke};

pub fn prepare_studio(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		settings.set_effect(BackgroundEffect::LiquidGlass);
		settings.fences[3].members.clear();
	})
}

/// 要求存图时存一张。
fn picture(app: &App, name: &str) {
	if let Some(folder) = app.sketches.clone() {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("玻璃-{name}.png")))));
	}
}

fn see(app: &mut App, name: &str) -> Result<()> {
	picture(app, name);
	look(app)
}

fn press(app: &mut App, code: u16) -> Result<()> {
	probe(app, Probe::Press(Stroke { code, ..Default::default() }))
}

fn write(app: &App, text: &str) {
	app.tell_panel(Sent::Probe(Probe::Write(t::glass_style_name().to_owned(), text.to_owned())));
}

fn answer(app: &App, path: &Path) {
	app.tell_panel(Sent::Reply(Some(Reply::Path(path.to_owned()))));
}

/// 导出和导入用的文件，放在测试文件夹里。
fn file(app: &App, name: &str) -> PathBuf {
	desk(app).store_folder().join(name)
}

/// 分区现在按哪种材质画。
fn material(app: &App, title: &str) -> GlassStyle {
	fence(app, title).tab().skin.material
}

fn own<'a>(app: &'a App, title: &str) -> &'a FenceSettings {
	app.settings_of(number(app, title)).expect("分区一直在")
}

fn refraction() -> &'static str {
	t::glass_parameter_name("Refraction")
}

/// 折射的滑块停在这里。
fn dial(app: &App, value: i16) -> bool {
	shows(app, &format!("{}：滑块 {value}", refraction()))
}

fn profile(app: &App, name: &str) -> bool {
	shows(app, &format!("{}：下拉 {name}", t::glass_profiles()))
}

fn named(app: &App, name: &str) -> bool {
	shows(app, &format!("{}：文本 {name}", t::glass_style_name()))
}

fn settings(app: &mut App) -> &mut AppSettings {
	&mut app.desk.as_mut().expect("接管着").settings
}

/// 开着的是给谁的编辑器，外面的空是没有开。
fn aimed(app: &App) -> Option<Option<usize>> {
	app.panels.iter().find_map(|p| if let Aim::Glass(number) = p.aim { Some(number) } else { None })
}

fn local(app: &App) -> bool {
	aimed(app) == Some(Some(number(app, "工作")))
}

fn edit(app: &mut App) -> Result<()> {
	choose(app, empty(app, "工作"), "choose:调节液态玻璃…")
}

pub fn studio() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	// 打开、调参数、在分区上预览。
	steps.extend([
		act("分区菜单里选调节液态玻璃", edit),
		check("编辑器打开了，从现在的材质开始", |a| local(a) && dial(a, 85) && profile(a, t::glass_presets()[0]), 5.0),
		check("说明只改这个分区", |a| shows(a, &format!("文字：{}", t::glass_local())), 1.0),
		check("没有选自己的预设时不能改名和删除", |a| shows(a, &format!("×{}：按钮", t::glass_rename())) && shows(a, &format!("×{}：按钮", t::glass_delete())), 1.0),
		Step::Wait(1.0),
		check("缩略图都画出来了", |a| t::glass_presets().iter().enumerate().all(|(i, name)| i == 8 || shows(a, &format!("{name}：按钮"))), 1.0),
		act("存图", |a| see(a, "打开")),
		act("折射调到 -50", |a| {
			slide(a, refraction(), -50.0)?;
			look(a)
		}),
		check("变成自定义，分区还没变", |a| dial(a, -50) && profile(a, t::glass_presets()[8]) && material(a, "工作").refraction == 85 && a.panels[0].drafting, 2.0),
		act("勾上在分区上预览", |a| tap(a, t::glass_on_desktop())),
		check("只有这个分区跟着变", |a| material(a, "工作").refraction == -50 && material(a, "映射").refraction == 85, 2.0),
		check("配置没有动", |a| own(a, "工作").glass_material.is_none() && now(a).glass_material.refraction == 85, 0.0),
		act("对比原设置", |a| tap(a, t::glass_original())),
		check("分区变回原来的", |a| material(a, "工作").refraction == 85, 2.0),
		act("不对比了", |a| tap(a, t::glass_original())),
		check("又是调过的", |a| material(a, "工作").refraction == -50, 2.0),
		act("这时移动分区，配置会存一次", |a| {
			a.desk.as_mut().expect("接管着").save_soon();
			Ok(())
		}),
		Step::Wait(0.6),
		check("草稿没有被存进去", |a| saved(a).fences.iter().all(|f| f.glass_material.is_none()) && saved(a).glass_material.refraction == 85, 1.0),
	]);
	// 另开一个，要先处理现在的。
	steps.extend([
		act("要改全局的", |a| {
			a.open_glass(None, false);
			look(a)
		}),
		check("还是原来的编辑器，提醒先处理", |a| local(a) && a.panels.len() == 1 && finds(a, |l| l.ends_with(t::glass_draft_pending())), 2.0),
		act("再打开自己的", |a| {
			edit(a)?;
			look(a)
		}),
		check("提醒没有了", |a| local(a) && shows(a, &format!("文字：{}", t::glass_local())), 2.0),
	]);
	// 预设。
	steps.extend([
		act("点厚重水晶的缩略图", |a| {
			tap(a, t::glass_presets()[3])?;
			look(a)
		}),
		check("换成它，分区也跟着", |a| profile(a, t::glass_presets()[3]) && material(a, "工作") == PRESETS[3], 2.0),
		act("改一下再恢复", |a| {
			slide(a, refraction(), 0.0)?;
			tap(a, t::glass_restore())?;
			look(a)
		}),
		check("回到厚重水晶", |a| profile(a, t::glass_presets()[3]) && material(a, "工作") == PRESETS[3], 2.0),
		act("用内置的名称另存", |a| {
			write(a, t::glass_presets()[1]);
			tap(a, t::glass_duplicate())?;
			see(a, "名称不行")
		}),
		check("说名称不行", |a| shows(a, &format!("文字：{}", t::glass_bad_name())), 2.0),
		act("按 Esc 关掉提示", |a| {
			press(a, 0x1B)?;
			look(a)
		}),
		check("编辑器还在", |a| local(a) && !finds(a, |l| l.ends_with(t::glass_bad_name())), 2.0),
		act("另存成清晨", |a| {
			write(a, "清晨");
			tap(a, t::glass_duplicate())?;
			look(a)
		}),
		check("选着它了，能改名和删除", |a| profile(a, "清晨") && shows(a, &format!("{}：按钮", t::glass_rename())), 2.0),
		act("改名成黄昏", |a| {
			write(a, "黄昏");
			tap(a, t::glass_rename())?;
			look(a)
		}),
		check("名称换了", |a| profile(a, "黄昏") && named(a, "黄昏"), 2.0),
		act("再存一份多余的，然后删掉", |a| {
			write(a, "多余");
			tap(a, t::glass_duplicate())?;
			tap(a, t::glass_delete())?;
			look(a)
		}),
		check("回到内置的厚重水晶，名称空了", |a| profile(a, t::glass_presets()[3]) && named(a, ""), 2.0),
		act("下拉框里选黄昏", |a| {
			pick(a, t::glass_profiles(), "黄昏")?;
			look(a)
		}),
		check("名称框也跟着", |a| profile(a, "黄昏") && named(a, "黄昏"), 2.0),
	]);
	// 导出和导入。
	steps.extend([
		act("导出", |a| {
			let path = file(a, "导出的材质.json");
			answer(a, &path);
			tap(a, t::glass_export())
		}),
		check("文件里是现在的材质", |a| std::fs::read(file(a, "导出的材质.json")).ok().and_then(|text| GlassStyle::parse(&serde_json::from_slice(&text).ok()?, true)) == Some(PRESETS[3]), 2.0),
		act("导入一份坏的", |a| {
			let path = file(a, "坏的.json");
			std::fs::write(&path, "{\"Version\":1,\"Refraction\":999}").map_err(failed)?;
			answer(a, &path);
			tap(a, t::glass_import())?;
			look(a)
		}),
		check("说文件不可用", |a| shows(a, &format!("文字：{}", t::glass_bad_file())), 2.0),
		act("关掉提示，导入一份好的", |a| {
			press(a, 0x0D)?;
			let path = file(a, "通透.json");
			std::fs::write(&path, serde_json::to_vec(&PRESETS[1]).expect("只有数")).map_err(failed)?;
			answer(a, &path);
			tap(a, t::glass_import())?;
			look(a)
		}),
		check("用上了，名称是文件名", |a| named(a, "通透") && profile(a, t::glass_presets()[8]) && material(a, "工作") == PRESETS[1], 2.0),
	]);
	// 各页和画质。
	steps.extend([
		act("材质页", |a| {
			tap(a, t::glass_tab_material())?;
			see(a, "材质")
		}),
		check("有柔化，没有折射", |a| finds(a, |l| l.starts_with(t::glass_parameter_name("Softness"))) && !finds(a, |l| l.starts_with(refraction())), 2.0),
		act("交互页，调落点涟漪", |a| {
			tap(a, t::glass_tab_motion())?;
			slide(a, t::glass_parameter_name("Landing"), 100.0)
		}),
		Step::Wait(0.45),
		act("飞到一半时存图", |a| see(a, "飞入")),
		Step::Wait(0.35),
		act("落地以后存图", |a| see(a, "落地")),
		act("点一下预览", |a| tap(a, t::glass_preview())),
		Step::Wait(0.2),
		act("水波散开时存图", |a| see(a, "水波")),
		act("画质页，选极致", |a| {
			tap(a, t::glass_tab_device())?;
			pick(a, t::glass_quality_mode(), t::glass_quality_options()[3])?;
			see(a, "画质")
		}),
		check("渲染比例跟着，分区也按它画", |a| shows(a, &format!("{}：下拉 150%", t::glass_render_scale())) && a.gpu.quality == GlassQuality::LEVELS[3], 2.0),
		act("渲染比例改成 50%", |a| {
			pick(a, t::glass_render_scale(), "50%")?;
			see(a, "画质-50")
		}),
		check("成了自定义", |a| shows(a, &format!("{}：下拉 {}", t::glass_quality_mode(), t::glass_quality_options()[4])) && a.gpu.quality.percent == 50, 2.0),
		check("配置里的画质没有动", |a| now(a).glass_quality == GlassQuality::STANDARD, 0.0),
		act("取景页", |a| {
			tap(a, t::glass_tab_source())?;
			see(a, "取景")
		}),
		check("开着自动取景", |a| shows(a, &format!("{}：勾选 是", t::glass_source_auto())), 2.0),
		act("当作系统开着高对比度", |a| {
			a.desk.as_mut().expect("接管着").theme.around.contrast = true;
			a.received += 1;
			look(a)
		}),
		check("说系统不许用玻璃", |a| shows(a, &format!("文字：{}", t::glass_system_off())), 2.0),
		act("恢复", |a| {
			a.desk.as_mut().expect("接管着").theme.around.contrast = false;
			a.received += 1;
			look(a)
		}),
		check("说回取景的情况", |a| shows(a, &format!("文字：{}", t::glass_still())), 2.0),
		act("勾上 HDR 显示器", |a| {
			tap(a, t::glass_source_hdr())?;
			look(a)
		}),
		check("主程序按浮点格式取，配置没有动", |a| a.aloft.hdr && shows(a, &format!("{}：勾选 是", t::glass_source_hdr())), 2.0),
		act("去掉", |a| {
			tap(a, t::glass_source_hdr())?;
			look(a)
		}),
		check("改回普通格式", |a| !a.aloft.hdr && shows(a, &format!("{}：勾选 否", t::glass_source_hdr())), 2.0),
		act("停止取景", |a| {
			tap(a, t::glass_source_auto())?;
			look(a)
		}),
		check("主程序停了，按钮不能再点", |a| !a.auto_capture() && finds(a, |l| l == format!("×{}：按钮", text::glass_stop())), 2.0),
		act("样图换成网格", |a| {
			tap(a, t::glass_source_auto())?;
			pick(a, t::glass_preview_scene(), t::glass_scenes()[1])
		}),
		Step::Wait(0.1),
		act("存图", |a| see(a, "网格")),
		act("样图换成会动的", |a| {
			pick(a, t::glass_preview_scene(), t::glass_scenes()[3])
		}),
		Step::Wait(0.3),
		act("存图", |a| see(a, "流动")),
	]);
	// 应用。
	steps.extend([
		act("应用", |a| tap(a, text::apply())),
		check("编辑器关了，分区用上导入的材质", |a| aimed(a).is_none() && a.panels.is_empty() && a.trial.is_none() && material(a, "工作").center_zoom == PRESETS[1].center_zoom && material(a, "工作").landing == 100, 3.0),
		check("存进配置", |a| {
			let kept = saved(a);
			let zone = kept.fences.iter().find(|f| f.title == "工作").expect("分区一直在");
			zone.effect() == Some(BackgroundEffect::LiquidGlass) && zone.glass_material.is_some_and(|m| m.landing == 100) && kept.glass_quality.percent == 50 && kept.glass_library.0.iter().map(|(n, _)| n.as_str()).eq(["黄昏"])
		}, 3.0),
		check("全局的没有变", |a| now(a).glass_material == GlassStyle::STANDARD && material(a, "映射") == GlassStyle::STANDARD, 0.0),
	]);
	// 全局的编辑器，从设置窗口打开。
	steps.extend([
		act("打开设置窗口的外观页", |a| {
			a.open_settings(Some(t::Page::Appearance));
			look(a)
		}),
		check("常用的几项能改", |a| finds(a, |l| l.starts_with(t::glass_refraction())), 5.0),
		act("点调节液态玻璃", |a| tap(a, t::glass_edit())),
		check("开了全局的编辑器", |a| aimed(a) == Some(None) && a.panels.len() == 2 && dial(a, 85), 5.0),
		act("看设置窗口", |a| {
			a.replies.clear();
			a.panels[0].say(Sent::Probe(Probe::Look));
			Ok(())
		}),
		check("那几项先不能改", |a| a.replies.iter().any(|r| r.lines().any(|l| l.starts_with(&format!("×{}：滑块", t::glass_refraction())))), 2.0),
		act("选柔和磨砂，在分区上预览", |a| {
			tap(a, t::glass_presets()[2])?;
			tap(a, t::glass_on_desktop())
		}),
		check("跟随全局的分区变了，单独设过的没变", |a| material(a, "映射") == PRESETS[2] && material(a, "工作").landing == 100, 2.0),
		act("按 Esc 取消", |a| press(a, 0x1B)),
		check("分区恢复原样", |a| aimed(a).is_none() && material(a, "映射") == GlassStyle::STANDARD && now(a).glass_material == GlassStyle::STANDARD, 3.0),
		act("再打开，选黑晶，应用", |a| {
			a.open_glass(None, true);
			tap(a, t::glass_presets()[6])?;
			tap(a, text::apply())
		}),
		check("全局的换了", |a| aimed(a).is_none() && now(a).glass_material == PRESETS[6] && material(a, "映射") == PRESETS[6] && saved(a).glass_material == PRESETS[6], 5.0),
	]);
	// 该关的时候关。
	steps.extend([
		act("打开全局的，设置窗口里改了材质", |a| {
			a.open_glass(None, true);
			look(a)
		}),
		check("打开了", |a| aimed(a) == Some(None) && dial(a, PRESETS[6].refraction), 5.0),
		act("恢复外观页的默认", |a| {
			let old = now(a).clone();
			settings(a).glass_material = GlassStyle::STANDARD;
			a.settings_changed(&old);
			Ok(())
		}),
		check("编辑器关了", |a| aimed(a).is_none(), 0.0),
		act("打开分区的，预览着", |a| {
			edit(a)?;
			Ok(())
		}),
		check("打开了", |a| local(a) && finds(a, |l| l.starts_with(refraction())), 5.0),
		act("选黑晶", |a| {
			tap(a, t::glass_on_desktop())?;
			tap(a, t::glass_presets()[6])
		}),
		check("预览着", |a| material(a, "工作") == PRESETS[6], 2.0),
		act("菜单里换成亚克力", |a| a.run(Command::Set(number(a, "工作"), command::Change::Effect(Some(BackgroundEffect::Acrylic))))),
		check("编辑器关了，用的是亚克力", |a| aimed(a).is_none() && a.trial.is_none() && !fence(a, "工作").tab().skin.glass(), 0.0),
		Step::Wait(0.3),
		check("没有被改回去", |a| own(a, "工作").effect() == Some(BackgroundEffect::Acrylic), 0.0),
		act("打开另一个分区的，然后删掉它", |a| {
			a.open_glass(Some(number(a, "映射")), false);
			look(a)
		}),
		check("打开了", |a| aimed(a) == Some(Some(number(a, "映射"))) && finds(a, |l| l.starts_with(refraction())), 5.0),
		act("删掉", |a| {
			yes(a);
			a.run(Command::Delete(number(a, "映射")))
		}),
		check("编辑器也关了", |a| aimed(a).is_none(), 2.0),
	]);
	steps.push_back(Step::Quit);
	steps
}
