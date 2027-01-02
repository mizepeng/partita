//! 液态玻璃的编辑器：左边是预览和预设，右边是各项参数。流程和 WPF 版 `Views/GlassStudio.xaml(.cs)` 一致。
//!
//! 改的是这里的一份，点了「应用」才交给主程序。勾了「在分区上预览」时主程序只拿去画，不写进配置。

mod preview;

use std::any::Any;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, VK_ESCAPE, VK_RETURN};
use windows::core::Result;

use super::parts::covering;
use super::{Deed, Gone, Recipe, Reply, Said, Sent, State, say};
use crate::ambience::Ambience;
use crate::ask;
use crate::metrics::{log, now};
use crate::settings::Kept;
use crate::settings::glass::{CUSTOM, GlassQuality, GlassStyle, PRESETS, Parameter};
use crate::settings::{AppSettings, Pairs};
use crate::text::settings as t;
use crate::text::{self, same};
use crate::ui::window::{self, App, Options, Poster, Stroke};
use crate::ui::*;
use preview::{HEIGHT, Preview, Shot, WIDTH};

type N = Node<Studio>;
type Library = Vec<(String, GlassStyle)>;

const SIZE: (f32, f32) = (1000.0, 740.0);
const LEAST: (f32, f32) = (760.0, 540.0);
/// 预览还没画出来时的底色。
const NIGHT: [f32; 4] = [0x13 as f32 / 255.0, 0x1A as f32 / 255.0, 0x44 as f32 / 255.0, 1.0];
/// 预设的名称最多多少个字符，最多存多少份。
const NAME: usize = 48;
const FULL: usize = 100;
/// 导入的文件最大多少字节。
const MOST: u64 = 65536;
/// 连着拖滑块时预览最快多久画一次，秒。
const PACE: f64 = 0.012;

/// 右边的几页，前四页是材质的参数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
	#[default]
	Lens,
	Surface,
	Light,
	Motion,
	Quality,
	Source,
}

impl Page {
	const ALL: [Self; 6] = [Self::Lens, Self::Surface, Self::Light, Self::Motion, Self::Quality, Self::Source];

	fn name(self) -> &'static str {
		match self {
			Self::Lens => t::glass_tab_lens(),
			Self::Surface => t::glass_tab_material(),
			Self::Light => t::glass_tab_light(),
			Self::Motion => t::glass_tab_motion(),
			Self::Quality => t::glass_tab_device(),
			Self::Source => t::glass_tab_source(),
		}
	}
}

/// 一页里有哪些参数。参数按次序排，每页从固定的一个开始。
fn parameters(page: Page) -> &'static [Parameter] {
	let all = GlassStyle::PARAMETERS;
	let start = |name: &str| all.iter().position(|p| p.name == name).expect("这几个参数一直在");
	match page {
		Page::Lens => &all[..start("Softness")],
		Page::Surface => &all[start("Softness")..start("Shine")],
		Page::Light => &all[start("Shine")..start("Speed")],
		Page::Motion => &all[start("Speed")..],
		Page::Quality | Page::Source => &[],
	}
}

/// 下拉框里各个预设的名称。内置的改名或者换语言以后，用户自己的可能和它重名，在列表里区分开。
/// `legacy` 是还在用旧版参数的内置预设，占着「自定义」那一项。
fn names(library: &Library, legacy: Option<usize>) -> Vec<String> {
	let mut names = t::glass_presets().map(str::to_owned).to_vec();
	if let Some(index) = legacy {
		names[CUSTOM] = t::glass_legacy_preset(&names[index]);
	}
	for (name, _) in library {
		let mut label = name.clone();
		while names.iter().any(|n| same(n, &label)) {
			label = t::glass_custom_preset(&label);
		}
		names.push(label);
	}
	names
}

/// 能不能用这个名称存。`renaming` 是正在改名的预设，它可以只改大小写。
fn acceptable(name: &str, library: &Library, renaming: Option<&str>) -> bool {
	let length = name.encode_utf16().count();
	(1..=NAME).contains(&length)
		&& !name.chars().any(char::is_control)
		&& !t::glass_presets().iter().any(|p| same(p, name))
		&& (renaming.is_some_and(|r| same(r, name)) || !library.iter().any(|(n, _)| same(n, name)))
		&& (renaming.is_some() || library.len() < FULL)
}

/// 画质那几个下拉框各选着第几项，第一个是哪一档，都不是就算自定义。
fn choices(q: &GlassQuality) -> [usize; 10] {
	let place = |list: &[i32], v: i32| list.iter().position(|&n| n == v).unwrap_or(0);
	[
		GlassQuality::LEVELS.iter().position(|l| l == q).unwrap_or(GlassQuality::LEVELS.len()),
		place(&GlassQuality::SIZES, q.percent),
		place(&GlassQuality::RATES, q.fps),
		q.antialias as usize,
		q.samples as usize,
		q.lighting as usize,
		q.motion as usize,
		q.fullscreen as usize,
		q.saver as usize,
		usize::from(q.follow_transparency),
	]
}

/// 第 `which` 个下拉框选了第 `chosen` 项以后的画质。
fn chosen(q: GlassQuality, which: usize, chosen: usize) -> GlassQuality {
	let value = chosen as i32;
	match which {
		0 => GlassQuality::LEVELS.get(chosen).map_or(q, |level| GlassQuality { extra: q.extra, ..*level }),
		1 => GlassQuality { percent: GlassQuality::SIZES[chosen], ..q },
		2 => GlassQuality { fps: GlassQuality::RATES[chosen], ..q },
		3 => GlassQuality { antialias: value, ..q },
		4 => GlassQuality { samples: value, ..q },
		5 => GlassQuality { lighting: value, ..q },
		6 => GlassQuality { motion: value, ..q },
		7 => GlassQuality { fullscreen: value, ..q },
		8 => GlassQuality { saver: value, ..q },
		_ => GlassQuality { follow_transparency: chosen == 1, ..q },
	}
}

pub struct Studio {
	/// 只调一个分区的，不是全局的。
	local: bool,
	/// 打开时的材质和画质。
	original: (GlassStyle, GlassQuality),
	style: GlassStyle,
	quality: GlassQuality,
	/// 「恢复预设」回到哪里。
	restore: GlassStyle,
	library: Library,
	/// 选着的是自己的哪个预设。
	selected: Option<String>,
	/// 下拉框停在第几项。
	profile: usize,
	/// 还在用旧版参数的是哪个内置预设。
	legacy: Option<usize>,
	/// 名称框里的字。
	name: String,
	compare: bool,
	/// 在分区上预览。
	live: bool,
	/// 交给主程序预览的是什么。
	tried: Option<(GlassStyle, GlassQuality)>,
	/// 跟主程序说过有没有没用上的改动。
	drafted: bool,
	/// 要先应用或者取消，才能改别的分区的。
	unfinished: bool,
	page: Page,
	settings: AppSettings,
	state: State,
	replies: Vec<Option<Reply>>,
	/// 盖在窗口上的一句话。
	note: Option<&'static str>,
	animated: bool,
	scene: usize,
	preview: Preview,
	picture: Rc<Picture>,
	/// 画不出预览。
	failed: bool,
	/// 各个内置预设的缩略图，还没画的是空的。「自定义」没有。
	thumbnails: Vec<Option<Rc<Picture>>>,
	/// 上次画预览的时刻，和下次什么时候画。
	drawn: f64,
	wake: Option<f64>,
}

pub fn open(style: GlassStyle, local: bool, quiet: bool, settings: AppSettings, state: State, listen: impl FnOnce(Poster)) -> Result<()> {
	let app = Studio::new(style, local, settings, state);
	window::run(app, Options { size: SIZE, least: LEAST, quiet, ..Default::default() }, listen).map(|_| ())
}

impl Studio {
	fn new(style: GlassStyle, local: bool, settings: AppSettings, state: State) -> Self {
		let library = settings.glass_library.0.clone();
		let known = (style.preset() == CUSTOM || style.is_legacy()).then(|| library.iter().find(|(_, s)| *s == style)).flatten();
		let mut app = Self {
			local,
			original: (style, settings.glass_quality),
			style,
			quality: settings.glass_quality,
			restore: style,
			selected: known.map(|(name, _)| name.clone()),
			library,
			profile: CUSTOM,
			legacy: None,
			name: String::new(),
			compare: false,
			live: false,
			tried: None,
			drafted: false,
			unfinished: false,
			page: Page::default(),
			settings,
			state,
			replies: Vec::new(),
			note: None,
			animated: Ambience::read().animations,
			scene: 0,
			preview: Preview::default(),
			picture: Rc::new(preview::blank()),
			failed: false,
			thumbnails: vec![None; PRESETS.len()],
			drawn: 0.0,
			// 窗口出来以后马上画。
			wake: Some(0.0),
		};
		app.settle_profile();
		app
	}

	/// 做一件事，再看预览、分区和主程序要不要跟着变。
	fn did(&mut self, change: impl FnOnce(&mut Self)) {
		change(self);
		let trial = self.live.then(|| self.shown());
		if self.tried != trial {
			self.tried = trial;
			say(&Said::Do(Deed::TryGlass(trial.map(Box::new))));
		}
		let drafting = self.drafting();
		if self.drafted != drafting {
			self.drafted = drafting;
			say(&Said::Do(Deed::Drafting(drafting)));
		}
		self.refresh();
	}

	/// 现在给用户看的材质和画质。
	const fn shown(&self) -> (GlassStyle, GlassQuality) {
		if self.compare { self.original } else { (self.style, self.quality) }
	}

	fn drafting(&self) -> bool {
		(self.style, self.quality) != self.original || self.library != self.settings.glass_library.0 || self.name != self.selected.as_deref().unwrap_or_default()
	}

	/// 按现在的材质和选着的预设，重新定下拉框停在哪一项、名称框里是什么。
	fn settle_profile(&mut self) {
		let own = self.selected.as_ref().and_then(|s| self.library.iter().position(|(n, _)| n == s));
		self.legacy = (own.is_none() && self.style.is_legacy()).then(|| self.style.preset());
		self.profile = match (own, self.legacy) {
			(Some(index), _) => PRESETS.len() + index,
			(None, Some(_)) => CUSTOM,
			(None, None) => self.style.preset(),
		};
		self.name = self.selected.clone().unwrap_or_default();
	}

	/// 参数改过了，不再是哪个预设。
	fn customize(&mut self) {
		(self.legacy, self.selected, self.profile) = (None, None, CUSTOM);
	}

	fn turn(&mut self, parameter: &Parameter, value: i16) {
		if (parameter.get)(&self.style) == value {
			return;
		}
		self.did(|w| {
			(parameter.set)(&mut w.style, value);
			if matches!(parameter.name, "FlightLight" | "Landing" | "ImpactShape" | "VelocityResponse") {
				w.preview.replay();
			}
			w.customize();
		});
	}

	fn choose(&mut self, index: usize) {
		self.did(|w| {
			w.legacy = None;
			w.profile = index;
			w.selected = index.checked_sub(PRESETS.len()).map(|i| w.library[i].0.clone());
			w.name = w.selected.clone().unwrap_or_default();
			if index != CUSTOM {
				w.style = PRESETS.get(index).copied().unwrap_or_else(|| w.library[index - PRESETS.len()].1);
				w.restore = w.style;
			}
		});
	}

	fn go_back(&mut self) {
		self.did(|w| {
			w.style = w.restore;
			w.settle_profile();
		});
	}

	/// 另存一份，或者给选着的改名。
	fn store(&mut self, rename: bool) {
		let name = self.name.trim().to_owned();
		let old = self.selected.clone().filter(|_| rename);
		if !acceptable(&name, &self.library, old.as_deref()) {
			self.note = Some(t::glass_bad_name());
			return;
		}
		self.did(|w| {
			let entry = (name.clone(), w.style);
			match w.library.iter_mut().find(|(n, _)| Some(n) == old.as_ref()) {
				Some(place) => *place = entry,
				None => w.library.push(entry),
			}
			w.restore = w.style;
			w.selected = Some(name);
			w.settle_profile();
		});
	}

	fn delete(&mut self) {
		self.did(|w| {
			if let Some(name) = w.selected.take() {
				w.library.retain(|(n, _)| *n != name);
			}
			w.settle_profile();
		});
	}

	/// 弹系统的对话框选文件。自动检查时不真的弹，用准备好的回答。
	fn pick(&mut self, name: Option<&str>) -> Option<PathBuf> {
		if self.state.sandbox {
			return match if self.replies.is_empty() { None } else { self.replies.remove(0) } {
				Some(Reply::Path(path)) => Some(path),
				_ => None,
			};
		}
		let file = ask::File { title: t::glass_editor(), filter: t::glass_filter(), name, start: None };
		ask::file(Some(window::handle()), &file).inspect_err(|error| log(format_args!("选文件的对话框打不开：{error}"))).ok().flatten()
	}

	fn import(&mut self) {
		let Some(path) = self.pick(None) else {
			return;
		};
		let Some(style) = read(&path) else {
			self.note = Some(t::glass_bad_file());
			return;
		};
		self.did(|w| {
			(w.style, w.restore) = (style, style);
			w.customize();
			w.name = path.file_stem().unwrap_or_default().to_string_lossy().chars().take(NAME).collect();
		});
	}

	fn export(&mut self) {
		let Some(path) = self.pick(Some("Partita-glass.json")) else {
			return;
		};
		// 只写认识的参数，带着另一版加的，别处导入时会被拒绝。
		let text = serde_json::to_string_pretty(&GlassStyle { extra: Kept::NONE, ..self.style }).expect("只有数");
		if let Err(error) = std::fs::write(&path, text) {
			log(format_args!("导出材质失败：{error}"));
			self.note = Some(t::glass_bad_file());
		}
	}

	fn apply(&mut self) {
		let quality = (self.quality != self.original.1).then_some(self.quality);
		say(&Said::Do(Deed::Glass(Box::new(Recipe { style: self.style, quality, library: Pairs(self.library.clone()) }))));
		window::close();
	}

	/// 预览要重新画。刚画过就稍等一下，拖滑块时不会越积越多。
	fn refresh(&mut self) {
		let at = now();
		if at - self.drawn >= PACE {
			self.draw(at);
		} else {
			let next = self.drawn + PACE;
			self.wake = Some(self.wake.map_or(next, |w| w.min(next)));
		}
	}

	fn shot(&self) -> Shot {
		let (style, quality) = self.shown();
		Shot { style, quality, scene: self.scene, radius: self.settings.corner_radius as f32 }
	}

	fn draw(&mut self, at: f64) {
		(self.drawn, self.wake) = (at, None);
		if !self.settings.hardware_acceleration {
			self.failed = true;
			return;
		}
		// 窗口不在前台时，会动的样图停下来。
		let active = unsafe { GetActiveWindow() } == window::handle();
		match self.preview.frame(&self.shot(), active, self.animated, at) {
			Ok((picture, next)) => {
				(self.picture, self.failed) = (Rc::new(picture), false);
				self.wake = next.map(|n| at + n);
			}
			Err(error) => {
				log(format_args!("玻璃预览绘制失败：{error}"));
				self.failed = true;
			}
		}
	}

	/// 下一个还没画的缩略图。
	fn missing(&self) -> Option<usize> {
		if self.failed { None } else { (0..PRESETS.len()).find(|&i| i != CUSTOM && self.thumbnails[i].is_none()) }
	}

	fn touched(&mut self, touch: Touch) {
		let at = [touch.x * WIDTH as f32 / touch.area.width.max(1.0), touch.y * HEIGHT as f32 / touch.area.height.max(1.0)];
		self.preview.point((touch.phase != Phase::Leave).then_some(at));
		if touch.phase == Phase::Down {
			self.preview.press(at);
		}
		self.refresh();
	}

	fn hear(&mut self, sent: Sent) {
		match sent {
			Sent::State { settings, state, .. } => {
				let same = self.settings.corner_radius == settings.corner_radius && self.settings.hardware_acceleration == settings.hardware_acceleration;
				(self.settings, self.state) = (*settings, state);
				if self.state.covered && self.live {
					self.did(|w| w.live = false);
				}
				if !same {
					self.refresh();
				}
			}
			Sent::Open(_) => {
				self.unfinished = false;
				window::come_forward();
			}
			Sent::Unfinished => {
				self.unfinished = true;
				window::come_forward();
			}
			Sent::Reply(reply) => self.replies.push(reply),
			Sent::Close => window::close(),
			Sent::Start { .. } | Sent::Update(_) | Sent::Probe(_) => {}
		}
	}
}

/// 读一份导出的材质，有一处不对就整份不要。
fn read(path: &Path) -> Option<GlassStyle> {
	if std::fs::metadata(path).ok()?.len() > MOST {
		return None;
	}
	let text = std::fs::read(path).ok()?;
	GlassStyle::parse(&serde_json::from_slice(text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&text)).ok()?, true)
}

/// 界面。
impl Studio {
	fn top(&self) -> N {
		let scope = if self.local { t::glass_local() } else { t::glass_global() };
		let scope = if self.unfinished { format!("{scope}  {}", t::glass_draft_pending()) } else { scope.to_owned() };
		let titles = column(vec![text(t::glass_editor()).size(24.0).bold(), text(scope).faint(0.7)]);
		let stop = button(text::glass_stop(), |_: &mut Self| say(&Said::Do(Deed::Capture(false)))).at(Align::Start);
		row(vec![titles.fill(), stop.when(self.settings.glass_auto_capture)]).margin(0.0, 0.0, 0.0, 15.0)
	}

	fn screen(&self) -> N {
		let warning = text(t::glass_failed_preview()).tone(Tone::Fixed([1.0; 4])).margin(18.0, 18.0, 18.0, 18.0).at(Align::Start);
		let touch = Role::Touch(Rc::new(Self::touched));
		let screen = stack(vec![fitted(self.picture.clone()).when(!self.failed), warning.when(self.failed)]);
		Node { role: touch, ..screen.back(Back::Fill(Tone::Fixed(NIGHT), false)).corner(12.0).at_least(0.0, 170.0).named(t::glass_preview()) }
	}

	/// 一个内置预设的缩略图，选着的有框和对勾。
	fn tile(&self, preset: usize) -> N {
		let name = t::glass_presets()[preset];
		let image = self.thumbnails[preset].as_ref().map_or_else(|| space(0.0, 0.0), |p| fitted(p.clone()));
		let chosen = self.profile == preset;
		let mark = sketch(0.0, 0.0, Rc::new(|c: &Canvas, area: Area| {
			let (accent, ink) = (c.palette.accent, c.palette.on_accent);
			c.outline(area, 5.0, accent, 2.0);
			let (x, y) = (area.right() - 19.0, area.y + 3.0);
			c.circle((x + 8.0, y + 8.0), 8.0, accent);
			c.stroke((x + 4.0, y + 8.5), (x + 7.0, y + 11.5), ink, 1.5);
			c.stroke((x + 7.0, y + 11.5), (x + 12.0, y + 5.0), ink, 1.5);
			Ok(())
		}));
		let tile = stack(vec![image.margin(2.0, 2.0, 2.0, 2.0), mark.when(chosen)]);
		press(tile, move |w: &mut Self| w.choose(preset)).back(Back::Button).tip(name).named(name).margin(2.0, 2.0, 2.0, 2.0).fill().at(Align::Stretch)
	}

	fn tiles(&self) -> N {
		let shown: Vec<usize> = (0..PRESETS.len()).filter(|&i| i != CUSTOM).collect();
		let rows = shown.chunks(5).map(|line| row(line.iter().map(|&i| self.tile(i)).collect()));
		column(rows.collect()).margin(-2.0, 6.0, -2.0, 0.0)
	}

	fn left(&self) -> N {
		let scenes = combo(t::glass_scenes(), Some(self.scene), |w: &mut Self, i| {
			w.scene = i;
			w.refresh();
		});
		let compare = check(self.compare, text(t::glass_original()), |w: &mut Self| w.did(|w| w.compare = !w.compare));
		let live = check(self.live, text(t::glass_on_desktop()), |w: &mut Self| w.did(|w| w.live = !w.live)).enabled(!self.state.covered);
		let profiles = combo(names(&self.library, self.legacy), Some(self.profile), Self::choose).named(t::glass_profiles());
		let name = field(Field { text: self.name.clone(), lines: 1, limit: NAME, ..Default::default() }, |w: &mut Self, name| w.did(|w| w.name = name));
		let own = self.selected.is_some();
		let buttons = wrap(
			vec![
				button(t::glass_duplicate(), |w: &mut Self| w.store(false)),
				button(t::glass_rename(), |w: &mut Self| w.store(true)).enabled(own),
				button(t::glass_delete(), Self::delete).enabled(own),
				button(t::glass_import(), Self::import),
				button(t::glass_export(), Self::export),
			],
			6.0,
			6.0,
		);
		column(vec![
			self.screen(),
			aside(t::glass_preview()),
			scenes.named(t::glass_preview_scene()).margin(0.0, 0.0, 0.0, 6.0),
			wrap(vec![compare, live], 14.0, 0.0),
			heading(t::glass_profiles()),
			row(vec![profiles.fill(), button(t::glass_restore(), Self::go_back).margin(8.0, 0.0, 0.0, 0.0)]),
			self.tiles(),
			text(t::glass_style_name()).margin(0.0, 12.0, 0.0, 4.0),
			name.named(t::glass_style_name()),
			buttons.margin(0.0, 8.0, 0.0, 6.0),
			aside(t::glass_copy_info()),
		])
	}

	fn dial(&self, parameter: &'static Parameter) -> N {
		let (name, value) = (t::glass_parameter_name(parameter.name), (parameter.get)(&self.style));
		let [from, to, step, at] = [parameter.min, parameter.max, parameter.step, value].map(f64::from);
		row(vec![
			text(name).share(0.42),
			slider(from, to, step, at, move |w: &mut Self, (v, _)| w.turn(parameter, v as i16)).named(name).share(0.58),
			text(value.to_string()).unwrapped().aligned(Align::End).fixed(46.0),
		])
		.margin(0.0, 9.0, 0.0, 9.0)
	}

	fn qualities(&self) -> Vec<N> {
		let words = |list: &[&'static str]| list.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
		let lists: [(&str, Vec<String>); 10] = [
			(t::glass_quality_mode(), words(&t::glass_quality_options())),
			(t::glass_render_scale(), GlassQuality::SIZES.map(|n| format!("{n}%")).to_vec()),
			(t::glass_rate(), GlassQuality::RATES.map(|n| if n == 0 { t::glass_refresh().to_owned() } else { n.to_string() }).to_vec()),
			(t::glass_aa(), words(&t::glass_aa_options())),
			(t::glass_samples(), words(&t::glass_samples_options())),
			(t::glass_lighting(), words(&t::glass_detail_options())),
			(t::glass_motion(), words(&t::glass_detail_options())),
			(t::glass_fullscreen(), words(&t::glass_fullscreen_options())),
			(t::glass_saver(), words(&t::glass_fullscreen_options())),
			(t::glass_transparency(), words(&t::glass_toggle())),
		];
		let now = choices(&self.quality);
		let mut rows = vec![heading(t::glass_device_card()), aside(t::glass_device_hint())];
		for (which, (name, items)) in lists.into_iter().enumerate() {
			rows.push(text(name).margin(0.0, 8.0, 0.0, 4.0));
			rows.push(combo(items, Some(now[which]), move |w: &mut Self, i| w.did(|w| w.quality = chosen(w.quality, which, i))).named(name));
		}
		rows
	}

	fn source(&self) -> Vec<N> {
		let on = self.settings.glass_auto_capture;
		let capture = |on: bool| say(&Said::Do(Deed::Capture(on)));
		vec![
			heading(t::glass_source_title()),
			text(&self.state.capture).bold().margin(0.0, 8.0, 0.0, 8.0),
			check(on, text(t::glass_source_auto()), move |_: &mut Self| capture(!on)).margin(0.0, 4.0, 0.0, 4.0),
			check(self.state.hdr, text(t::glass_source_hdr()), move |w: &mut Self| say(&Said::Do(Deed::Bright(!w.state.hdr)))).enabled(on).margin(0.0, 4.0, 0.0, 4.0),
			aside(t::glass_source_about()),
			row(vec![button(text::glass_stop(), move |_: &mut Self| capture(false)).enabled(on).margin(0.0, 12.0, 0.0, 8.0)]),
		]
	}

	fn right(&self) -> N {
		let tabs = Page::ALL.map(|page| {
			let on = page == self.page;
			press(stack(vec![text(page.name()).unwrapped().at(Align::Center)]), move |w: &mut Self| w.page = page).back(Back::Tab(on)).corner(6.0).padding(12.0, 0.0, 12.0, 0.0).tall(32.0).margin(0.0, 0.0, 4.0, 0.0)
		});
		let body = match self.page {
			Page::Quality => self.qualities(),
			Page::Source => self.source(),
			page => parameters(page).iter().map(|p| self.dial(p)).collect(),
		};
		// 每页各自记着滚到了哪里。
		let body = scroll(column(body).padding(8.0, 0.0, 18.0, 0.0)).keyed(1 + self.page as u64);
		column(vec![row(tabs.into()), line().margin(0.0, 6.0, 0.0, 6.0), body.growing()])
	}

	fn bottom(&self) -> N {
		row(vec![
			text(format!("{} {}", t::glass_preset_intro(), t::glass_speed_hint())).fill().margin(0.0, 0.0, 12.0, 0.0),
			button(text::apply(), Self::apply).at_least(90.0, 0.0),
			button(text::cancel(), |_: &mut Self| window::close()).at_least(90.0, 0.0).margin(10.0, 0.0, 0.0, 0.0),
		])
		.margin(0.0, 16.0, 0.0, 0.0)
	}
}

fn heading(words: &str) -> N {
	text(words).size(16.0).bold().margin(0.0, 10.0, 0.0, 6.0)
}

fn aside(words: &str) -> N {
	text(words).faint(0.72).margin(0.0, 5.0, 0.0, 10.0)
}

impl App for Studio {
	fn view(&self) -> N {
		let left = scroll(self.left().padding(0.0, 0.0, 12.0, 0.0));
		let middle = row(vec![left.share(0.86).at(Align::Stretch), space(24.0, 0.0), self.right().share(1.24).at(Align::Stretch)]);
		let whole = column(vec![self.top(), middle.growing(), self.bottom()]).padding(24.0, 16.0, 24.0, 18.0);
		let note = self.note.map_or_else(nothing, |n| covering(t::glass_editor(), n, &[t::glass_close().to_owned()], |w: &mut Self, _| w.note = None));
		stack(vec![whole, note])
	}

	fn title(&self) -> String {
		t::glass_editor().to_owned()
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		match what.downcast::<Sent>() {
			Ok(sent) => self.hear(*sent),
			Err(what) if what.is::<Gone>() => window::close(),
			Err(_) => {}
		}
	}

	fn probed(&mut self, answer: String) {
		say(&Said::Probed(answer));
	}

	fn key(&mut self, stroke: Stroke) -> bool {
		let (enter, escape) = (stroke.is(VK_RETURN), stroke.is(VK_ESCAPE));
		if self.note.is_some() && (enter || escape) {
			self.note = None;
		} else if escape {
			window::close();
		} else {
			return false;
		}
		true
	}

	fn due(&self) -> Option<f64> {
		self.wake.map(|w| (w - now()).max(0.0)).or_else(|| self.missing().map(|_| 0.0))
	}

	fn tick(&mut self) {
		let at = now();
		if self.wake.is_some_and(|w| at >= w - 0.001) {
			self.draw(at);
		} else if self.wake.is_none()
			&& let Some(preset) = self.missing()
		{
			match self.preview.thumbnail(preset, self.settings.corner_radius as f32) {
				Ok(picture) => self.thumbnails[preset] = Some(Rc::new(picture)),
				Err(error) => {
					log(format_args!("缩略图画不出来：{error}"));
					self.failed = true;
				}
			}
		}
	}

	fn activated(&mut self) {
		self.animated = Ambience::read().animations;
		self.refresh();
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn library(names: &[&str]) -> Library {
		names.iter().map(|n| ((*n).to_owned(), GlassStyle::STANDARD)).collect()
	}

	#[test]
	fn every_parameter_is_on_one_page() {
		let pages = Page::ALL.map(|p| parameters(p).len());
		assert_eq!(pages.iter().sum::<usize>(), GlassStyle::PARAMETERS.len());
		assert_eq!([Page::Lens, Page::Surface, Page::Light, Page::Motion].map(|p| parameters(p)[0].name), ["Refraction", "Softness", "Shine", "Speed"]);
		for p in GlassStyle::PARAMETERS {
			assert!(!t::glass_parameter_name(p.name).is_empty());
		}
	}

	#[test]
	fn own_presets_never_look_like_built_in_ones() {
		let [first, second, ..] = t::glass_presets();
		let custom = t::glass_custom_preset(first);
		let found = names(&library(&[first, &custom, "清晨"]), None);
		assert_eq!(found[PRESETS.len()..], [custom.clone(), t::glass_custom_preset(&custom), "清晨".to_owned()]);
		assert_eq!(names(&Vec::new(), Some(1))[CUSTOM], t::glass_legacy_preset(second));
	}

	#[test]
	fn names_are_checked() {
		let own = library(&["Dawn", "清晨"]);
		assert!(acceptable("黄昏", &own, None));
		assert!(!acceptable("", &own, None));
		assert!(!acceptable("dawn", &own, None));
		assert!(!acceptable("一\t二", &own, None));
		assert!(!acceptable(t::glass_presets()[0], &own, None));
		assert!(acceptable(&"长".repeat(48), &own, None) && !acceptable(&"长".repeat(49), &own, None));
		// 改名时可以只改大小写，不能撞上别的。
		assert!(acceptable("DAWN", &own, Some("Dawn")));
		assert!(!acceptable("清晨", &own, Some("Dawn")));
		let full: Library = (0..FULL).map(|i| (format!("第 {i} 个"), GlassStyle::STANDARD)).collect();
		assert!(!acceptable("再来一个", &full, None));
		assert!(acceptable("换个名字", &full, Some("第 3 个")));
	}

	#[test]
	fn quality_choices_round_trip() {
		for (i, level) in GlassQuality::LEVELS.into_iter().enumerate() {
			assert_eq!(choices(&level)[0], i);
			assert_eq!(chosen(GlassQuality::STANDARD, 0, i), level);
			for (which, &at) in choices(&level).iter().enumerate().skip(1) {
				assert_eq!(chosen(level, which, at), level);
			}
		}
		let odd = chosen(GlassQuality::STANDARD, 1, 0);
		assert_eq!((odd.percent, choices(&odd)[0]), (50, 4));
		// 选「自定义」什么也不改。
		assert_eq!(chosen(odd, 0, 4), odd);
	}
}
