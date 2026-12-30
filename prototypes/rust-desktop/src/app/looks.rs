//! 系统和设置里影响外观的部分变了，全部分区跟着换样子。

use super::command::{Change, Command, Offer, open, when};
use super::*;
use crate::acrylic::Acrylic;
use crate::entries::Entry;
use crate::settings::store::BackupReason;
use crate::settings::{BackgroundEffect, FenceSettings, parse_color};
use crate::skin::{COLORS, Surroundings, Theme};

/// 系统一次改几项会连着通知好几次，等它安静下来。
const QUIET: f64 = 0.2;

/// 按系统的情况和设置定下字体和外观的依据，返回字体有没有变。
pub(super) fn dress(desk: &mut Desk, painter: &mut Painter, system: &Ambience, live: bool, glass: bool) -> Result<bool> {
	let refaced = painter.set_faces(Faces::new(&desk.settings, &system.font, system.text_scale))?;
	let around = Surroundings { contrast: system.contrast, transparency: system.transparency, window: system.window, window_text: system.window_text, live, glass, acrylic: Acrylic::usable() };
	desk.theme = Theme { around, columns: Some(painter.columns()), font: Some(painter.fence_size()), ..desk.theme };
	Ok(refaced)
}

/// 背景效果叫什么。有动态壁纸时没有可以模糊的图。
fn bytes(color: &str) -> Option<[u8; 3]> {
	parse_color(color).map(|c| [c[0], c[1], c[2]].map(|v| (v * 255.0).round() as u8))
}

impl App {
	/// 分区菜单里的「外观」。
	pub(super) fn appearance_entries(&self, o: &mut Offer, number: usize, own: &FenceSettings) -> Vec<Entry> {
		let Some(desk) = &self.desk else {
			return Vec::new();
		};
		let (all, live) = (&desk.settings, desk.theme.around.live);
		let set = |change: Change| Command::Set(number, change);
		let color = own.color.as_deref().and_then(bytes);
		let mut colors: Vec<Entry> = COLORS.into_iter().map(|(name, c)| Entry { swatch: Some(c), ..o.radio(name(), color == Some(c), set(Change::Color(Some(c)))) }).collect();
		let start = color.or_else(|| bytes(&all.default_color)).unwrap_or(COLORS[0].1);
		colors.extend([Entry::default(), o.item(text::menu_custom_color(), Command::PickColor(number, start)), o.radio(text::menu_follow_global(), own.color.is_none(), set(Change::Color(None)))]);

		let effect = |o: &mut Offer, e| when(e != BackgroundEffect::Blur || !live, o.radio(text::effect_name(e, live), own.effect() == Some(e), set(Change::Effect(Some(e)))));
		let mut effects: Vec<Entry> = BackgroundEffect::ALL.into_iter().map(|e| effect(o, e)).collect();
		effects.extend([Entry::default(), o.radio(text::menu_follow_global(), own.effect().is_none(), set(Change::Effect(None)))]);

		let percent = (own.opacity.unwrap_or(all.default_opacity).clamp(0.0, 1.0) * 100.0).round();
		let opacity = vec![
			o.radio(text::settings::menu_adjust_opacity(percent), own.opacity.is_some(), Command::PickOpacity(number)),
			Entry::default(),
			o.radio(text::menu_follow_global(), own.opacity.is_none(), set(Change::GlobalOpacity)),
		];
		let mut entries = vec![open(text::menu_background_color(), colors), open(text::menu_opacity(), opacity), open(text::menu_background_effect(), effects)];
		if own.effect().unwrap_or(all.effect()) == BackgroundEffect::LiquidGlass {
			entries.push(o.item(text::settings::glass_edit(), Command::EditGlass(number)));
			let (name, on) = if all.glass_auto_capture { (text::glass_stop(), false) } else { (text::glass_connect(), true) };
			entries.push(o.item(name, Command::AutoCapture(on)));
			if own.glass_material.is_some() {
				entries.push(o.item(text::menu_global_material(), set(Change::GlobalMaterial)));
			}
		}
		let shown = [(text::menu_show(), true), (text::menu_hide(), false)];
		entries.push(open(text::menu_border(), o.overriding(own.border, shown, text::menu_follow_global(), |v| set(Change::Border(v)))));
		entries.push(open(text::menu_icon_names(), o.overriding(own.show_icon_names, shown, text::menu_follow_global(), |v| set(Change::Names(v)))));
		entries.extend([Entry::default(), when(all.fences.len() > 1, o.item(text::menu_apply_to_all(), Command::ApplyToAll(number)))]);
		entries
	}

	pub(super) fn pick_color(&mut self, number: usize, start: [u8; 3]) -> Result<()> {
		self.ask(Question::Color { start }, move |app, answer| {
			if let Answer::Color(color) = answer {
				app.set(number, Change::Color(Some(color)));
			}
			Ok(())
		})
	}

	/// 问过用户以后，把一个分区的外观照搬到其他全部分区。先备份配置，备份不了就不动。
	pub(super) fn apply_to_all(&mut self, number: usize) -> Result<()> {
		let (Some(own), Some(desk)) = (self.settings_of(number), &self.desk) else {
			return Ok(());
		};
		let question = Question::Message {
			title: text::apply_appearance_title().to_owned(),
			text: text::apply_appearance_confirm(&own.title, desk.settings.fences.len() - 1),
			buttons: vec![text::apply().to_owned(), text::cancel().to_owned()],
			probe: false,
		};
		self.ask(question, move |app, answer| {
			let (Answer::Button(0), Some(own)) = (answer, app.settings_of(number).cloned()) else {
				return Ok(());
			};
			// 开着的不透明度对话框按取消处理，免得以后取消时把照搬来的改回去。
			app.close_opacity(None);
			app.close_glass(|edited| edited.is_some_and(|n| n != number));
			let desk = app.desk.as_mut().expect("刚取到分区的设置");
			if let Err(error) = desk.back_up(BackupReason::ApplyAppearance) {
				let folder = desk.store_folder().display().to_string();
				return app.tell(text::apply_appearance_title(), text::backup_failed_stopped(&text::reason(&error), &folder));
			}
			for other in desk.settings.fences.iter_mut().filter(|f| f.id != own.id) {
				other.set_effect(own.effect());
				(other.color, other.opacity, other.border, other.glass_material) = (own.color.clone(), own.opacity, own.border, own.glass_material);
				other.set_icon_options(own.icon_options());
				other.show_icon_names = own.show_icon_names;
			}
			desk.save_soon();
			log(format_args!("分区「{}」的外观应用到其他分区", own.title));
			app.restyle();
			Ok(())
		})
	}

	/// 系统说外观变了。
	pub(super) fn ambience_changed(&mut self) {
		self.ambience_at = Some(now() + QUIET);
	}

	/// 盯着的设置变了就重新看一遍，返回下次要看的时刻。
	pub(super) fn tend_ambience(&mut self) -> Result<Option<f64>> {
		if let Some(watch) = &self.watch {
			let (looks, papers) = watch.changed();
			if looks {
				self.ambience_changed();
			}
			// 这两个键里还有很多别的设置，壁纸真的变了才重读。
			if papers && wallpaper::signature() != self.paper_signature {
				self.wallpaper_changed();
			}
		}
		if self.ambience_at.take_if(|t| now() >= *t).is_some() {
			let found = Ambience::read();
			if found != self.ambience {
				log(format_args!("系统的外观设置变了：{found:?}"));
				self.ambience = found;
				self.restyle();
			}
		}
		// 动态壁纸开始或者停下来，毛玻璃要换成别的样子。
		if self.desk.as_ref().is_some_and(|d| d.theme.around.live != self.lively_paper()) {
			self.restyle();
		}
		Ok(self.ambience_at)
	}

	/// 有动态壁纸，静态的壁纸不能代表桌面上的样子。
	fn lively_paper(&self) -> bool {
		self.live_state() != State::Gone
	}

	/// 重新定字体和外观的依据，返回字体有没有变。
	pub(super) fn renew_theme(&mut self) -> bool {
		let (live, glass) = (self.lively_paper(), self.drawable);
		let Some(desk) = &mut self.desk else {
			return false;
		};
		self.gpu.quality = self.trial.as_ref().map_or(desk.settings.glass_quality, |t| t.quality);
		dress(desk, &mut self.painter, &self.ambience, live, glass).unwrap_or_else(|error| {
			log(format_args!("换字体失败：{error}"));
			false
		})
	}
}
