//! 预览窗口本身：标题、工具栏、按键，以及什么时候读哪一页。内容怎么画在 [`stage`](super::stage) 里。
//! 规则与 WPF 版 `Views/FilePreviewWindow` 的几个文件一致。

use std::any::Any;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::channel;

use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, IDC_ARROW, IDC_HAND, IDC_IBEAM};
use windows::core::{PCWSTR, Result};

use super::cells::split;
use super::code::language;
use super::grid::Grid;
use super::letters::{Copying, Letters};
use super::list::List;
use super::look::{Ink, Look};
use super::media::{Heard, Movie, Signal, clock};
use super::picture::{View, ZOOM};
use super::prose::Prose;
use super::sheets::Sheets;
use super::side::{Side, TILE};
use super::sizing::{LEAST, Sizing};
use super::stage::{Act, Content, Laid, Notice, Pointer, Stage};
use super::{Lend, Said, Sent, Show, Start, moment, say, symbol};
use crate::metrics::{Memory, log, now};
use crate::preview::mp4::Mend;
use crate::preview::worker::Reader;
use crate::preview::{Ask, Kind, Reply, SPAN, Status, extension};
use crate::score::{Score, TITLE_FADE, title_tones};
use crate::text::settings as t;
use crate::text::{file_size, menu_select_all};
use crate::ui::coat::leaving;
use crate::ui::theme::{Color, Palette};
use crate::ui::window::{self, App, Fresh, Options, Poster, Sizing as Drag, Stroke, Turn, Under};
use crate::ui::{Align, Area, Back, Canvas, Node, Picture, Role, Sort, Tone, Voice, column, glyph, nothing, press, row, sketch, slider, space, stack, text, wrap};

/// 主程序不在了。
pub struct Gone;

struct Arrived(u64, Reply);

/// 换文件时先等一会儿，按着方向键时只读最后停下的一个。
const PAUSE: f64 = 0.055;
/// 过了这么久还没读完，就说正在读取。
const SLOW: f64 = 0.15;
/// 选字拖在外面时，隔多久滚一点。
const CRAWL: f64 = 0.03;
/// 播放时隔多久更新一次进度。
const BEAT: f64 = 0.2;
/// 平时没有底的按钮。
const CLEAR: Color = [0.0; 4];

/// 主要的内容读到哪一步。
#[derive(Default)]
struct Flow {
	/// 什么时候开始读，和是不是只翻页。
	begin: Option<(f64, bool)>,
	asked: Option<(u64, bool)>,
	/// 到这时还没读完就说正在读取。
	slow: Option<f64>,
}

impl Flow {
	fn busy(&self) -> bool {
		self.begin.is_some() || self.asked.is_some()
	}
}

/// 除了主要的内容，一次只读一样：连续阅读里的一页、一页的文字，或者目录里的一张缩略图。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
	Sheet(usize),
	/// 整份文档里的页码。
	Letters(usize),
	Tile(usize),
}

/// 进子文件夹以前的那一层，回去时照原样恢复，不再读一遍。
struct Stop {
	path: String,
	title: String,
	status: String,
	list: List,
}

/// 正在读的子文件夹。
struct Entering {
	number: u64,
	path: String,
	name: String,
	slow: Option<f64>,
}

pub struct Viewer {
	show: Show,
	look: Look,
	ink: Ink,
	hidden: bool,
	sandbox: bool,
	back: isize,
	poster: Option<Poster>,
	reader: Reader,
	stage: Rc<RefCell<Stage>>,
	flow: Flow,
	small: Option<(u64, Want)>,
	/// 要复制的字还没读全。
	copying: Option<Copying>,
	/// 选字拖在外面，到这时再滚一点。
	crawl: Option<f64>,
	kind: Kind,
	symbol: char,
	title: String,
	status: String,
	/// 什么时候按的空格，和多久以后窗口画出来，量过就不再量。
	pressed: Option<f64>,
	drawn: f64,
	/// 读完了，能用默认程序打开。
	ready: bool,
	page: usize,
	pages: usize,
	/// 目录和连续阅读的这一段从第几页起。
	from: usize,
	/// 目录是照哪一版文件搭的。
	version: u64,
	reading: Option<Reply>,
	pictures: Option<Rc<Picture>>,
	/// 看源码，不排版。
	raw: bool,
	/// 要显示目录。
	side: bool,
	trail: Vec<Stop>,
	folder: Option<String>,
	entering: Option<Entering>,
	/// 按大小排、从大到小，子文件夹之间接着用。
	order: (bool, bool),
	/// 清单的状态行，读不了子文件夹时临时换成别的。
	counted: String,
	volume: f64,
	/// 静音以前的音量。
	louder: f64,
	movies: u32,
	/// 正在放的文件要照顾的地方。
	mend: Mend,
	lend: Lend,
	/// 这个文件借过电脑上装的解码器了，借不到也不再试。
	lent: bool,
	/// 系统自带的能放一部分，只是没有声音，或者没有画面。借不到时还用它。
	partly: bool,
	/// 换了显卡设备要重新打开，原来播到第几秒、是不是正播着。
	resume: Option<(f64, bool)>,
	/// 正拖着进度，拖到了第几秒。
	seeking: Option<f64>,
	/// 上次更新播放进度的时刻。
	beat: f64,
	/// 用户拉过大小，不再自动调整。
	manual: bool,
	moving: bool,
	deferred: Option<Sizing>,
	/// 到这时还没在最前面就收起来。
	settled: Option<f64>,
	gone: bool,
}

fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
	parts.into_iter().filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("    ·    ")
}

fn picture(reply: &mut Reply) -> Option<Rc<Picture>> {
	let data = std::mem::take(&mut reply.data);
	(!data.is_empty() && reply.width > 0 && reply.height > 0).then(|| Rc::new(Picture::new(reply.width, reply.height, data)))
}

pub fn open(start: Start, started: impl FnOnce(Poster)) -> Result<()> {
	let Start { show, look, hidden, work, scale, back, sandbox, pressed, lend, .. } = start;
	let ink = Ink::new(&look, &Palette::read());
	let frame = Sizing::of(&show.thing.path, show.thing.folder, None).bounds(work, scale, look.font(), work);
	let (arrive, arrivals) = channel();
	let reader = Reader::new(move |number, reply| _ = arrive.send((number, reply)));
	let mut viewer = Viewer {
		stage: Rc::new(RefCell::new(Stage::new(look.clone(), ink))),
		show,
		look,
		ink,
		hidden,
		sandbox,
		back,
		poster: None,
		reader,
		flow: Flow::default(),
		small: None,
		copying: None,
		crawl: None,
		kind: Kind::Information,
		symbol: symbol(Kind::Information),
		title: String::new(),
		status: String::new(),
		pressed: Some(pressed),
		drawn: 0.0,
		ready: false,
		page: 0,
		pages: 0,
		from: 0,
		version: 0,
		reading: None,
		pictures: None,
		raw: false,
		side: true,
		trail: Vec::new(),
		folder: None,
		entering: None,
		order: (false, false),
		counted: String::new(),
		volume: 50.0,
		louder: 50.0,
		movies: 0,
		mend: Mend::default(),
		lend,
		lent: false,
		partly: false,
		resume: None,
		seeking: None,
		beat: 0.0,
		manual: false,
		moving: false,
		deferred: None,
		settled: (!sandbox).then(|| now() + 0.6),
		gone: false,
	};
	viewer.load(false);
	viewer.flow.begin = None;
	viewer.request(viewer.sizing().edge(work, frame), false);
	let options = Options { least: LEAST, frame: Some(frame), video: true, ..Default::default() };
	window::run(viewer, options, |poster| {
		// 建窗口的时候第一个文件已经在读了。
		std::thread::spawn(move || {
			for (number, reply) in arrivals {
				poster.send(Arrived(number, reply));
			}
		});
		poster.send(poster);
		started(poster);
	})?;
	Ok(())
}

impl Viewer {
	fn ask(&self, ask: Ask) -> u64 {
		self.reader.ask(ask)
	}

	fn forget(&self, number: u64) {
		self.reader.forget(number);
	}

	/// 每次画完时来，记下打开用了多久。
	fn time_opening(&mut self) {
		let Some(pressed) = self.pressed else {
			return;
		};
		if self.drawn == 0.0 {
			self.drawn = moment() - pressed;
		}
		if self.flow.busy() {
			return;
		}
		self.pressed = None;
		log(format_args!("预览窗口：按下空格 {:.0} 毫秒以后画出来，{:.0} 毫秒以后看到内容（{:?}）", self.drawn, moment() - pressed, self.kind));
	}

	/// 换成另一个文件。
	fn display(&mut self, show: Show) {
		let changed = show.thing.path != self.show.thing.path;
		// 名称、类型换了不用重新读。
		let version = |show: &Show| (show.thing.folder, show.thing.size, show.thing.stamp);
		let renewed = version(&show) != version(&self.show);
		self.show = show;
		if changed {
			(self.page, self.pages) = (0, 0);
			self.load(false);
		} else if renewed && self.trail.is_empty() {
			// 在子文件夹里时不因为最初那个文件夹变了就跳回去。
			(self.page, self.pages) = (0, 0);
			self.load(false);
		}
	}

	/// 重新读。`paging` 是同一个文件里换一页，原来的内容先留着。
	fn load(&mut self, paging: bool) {
		self.cancel();
		self.deferred = None;
		if !paging {
			self.reset_side();
			self.trail.clear();
			self.folder = None;
			self.raw = false;
			self.clear();
			self.title.clone_from(&self.show.thing.name);
			self.symbol = symbol(if self.show.thing.folder { Kind::Folder } else { Kind::Information });
		}
		let thing = &self.show.thing;
		self.status = join([&*size_of(thing), &*thing.modified]);
		self.ready = false;
		self.flow.begin = Some((now() + PAUSE, paging));
	}

	fn cancel(&mut self) {
		let flow = std::mem::take(&mut self.flow);
		if let Some((number, _)) = flow.asked {
			self.forget(number);
		}
		if let Some(entering) = self.entering.take() {
			self.forget(entering.number);
		}
		if let Some(copying) = self.copying.take() {
			self.forget(copying.asked);
		}
		self.crawl = None;
	}

	fn begin(&mut self) {
		let Some((_, paging)) = self.flow.begin.take() else {
			return;
		};
		let edge = self.edge();
		self.request(edge, paging);
	}

	fn request(&mut self, edge: u32, paging: bool) {
		let ask = Ask { path: self.show.thing.path.clone(), hidden: self.hidden, edge, page: self.page as u32, layout: true, words: 0 };
		self.flow.asked = Some((self.ask(ask), paging));
		self.flow.slow = Some(now() + SLOW);
	}

	fn sizing(&self) -> Sizing {
		Sizing::of(&self.show.thing.path, self.show.thing.folder, None)
	}

	/// 解码到最长的边多少像素。小图换到大图或者文档时，按新文件要的大小算。
	fn edge(&self) -> u32 {
		let (sizing, current) = (self.sizing(), window::area());
		let (work, scale) = window::screen();
		let window = if self.manual || window::maximized() { current } else { sizing.bounds(work, scale, self.look.font(), current) };
		sizing.edge(work, window)
	}

	fn resize(&mut self, sizing: Sizing) {
		if self.manual || window::maximized() {
			return;
		}
		if self.moving {
			self.deferred = Some(sizing);
			return;
		}
		let (work, scale) = window::screen();
		let current = window::area();
		let bounds = sizing.bounds(work, scale, self.look.font(), current);
		if bounds != current {
			window::put(bounds);
		}
	}

	fn notice(&self, symbol: char, text: impl Into<String>, detail: impl Into<String>) {
		self.stage.borrow_mut().notice = Some(Notice { symbol, text: text.into(), detail: detail.into() });
	}

	fn clear(&mut self) {
		let mut stage = self.stage.borrow_mut();
		stage.movie = None;
		stage.put(Content::None);
		stage.notice = None;
		(self.reading, self.pictures, self.seeking, self.resume) = (None, None, None, None);
	}

	fn reset_side(&mut self) {
		if let Some((number, _)) = self.small.take() {
			self.forget(number);
		}
		(self.from, self.version) = (0, 0);
		self.stage.borrow_mut().side = None;
	}

	/// 目录和连续阅读里还缺的画面，一次要一张，正在看的先要。
	fn fetch(&mut self) {
		if self.small.is_some() || self.flow.busy() || self.gone || !matches!(self.kind, Kind::Pdf | Kind::Slides) {
			return;
		}
		let mut stage = self.stage.borrow_mut();
		let shown = stage.side_shown();
		let mut wanted = None;
		if let Content::Sheets(sheets) = &mut stage.content {
			if let Some((page, edge)) = sheets.wanted() {
				sheets.asked(page, edge);
				wanted = Some((Want::Sheet(page), self.from + page, edge));
			} else if let Some(page) = sheets.unread() {
				// 画面都到齐了才轮到文字。
				sheets.layer.ask(page);
				wanted = Some((Want::Letters(page), page, 1));
			}
		}
		if wanted.is_none()
			&& shown && let Some(at) = stage.side.as_mut().and_then(Side::wanted)
		{
			wanted = Some((Want::Tile(at), self.from + at, TILE));
		}
		drop(stage);
		if let Some((want, page, edge)) = wanted {
			let words = u32::from(matches!(want, Want::Letters(_)));
			let ask = Ask { path: self.show.thing.path.clone(), hidden: self.hidden, edge, page: page as u32, words, ..Default::default() };
			self.small = Some((self.ask(ask), want));
		}
	}

	fn arrived(&mut self, number: u64, mut reply: Reply) {
		if let Some((_, want)) = self.small.take_if(|s| s.0 == number) {
			let same = (reply.modified, reply.pages as usize, reply.kind) == (self.version, self.pages, self.kind);
			if let Want::Letters(page) = want {
				if let Content::Sheets(sheets) = &mut self.stage.borrow_mut().content {
					match Letters::read(&reply.data).filter(|_| same && reply.words.1) {
						Some(letters) => sheets.read(page, letters),
						None => {
							// 读不出来就不再为这份文档读，免得每页都白跑一趟、耽误画面。
							log(format_args!("预览窗口：读不出 PDF 的文字（{:?}）", reply.status));
							sheets.layer.off = true;
						}
					}
				}
			} else if let Some(picture) = picture(&mut reply).filter(|_| same) {
				let mut stage = self.stage.borrow_mut();
				match want {
					Want::Sheet(page) => {
						if let Content::Sheets(sheets) = &mut stage.content {
							sheets.arrived(page, picture);
						}
					}
					Want::Letters(_) => {}
					Want::Tile(at) => {
						if let Some(side) = &mut stage.side {
							side.arrived(at, picture);
						}
					}
				}
			}
		} else if let Some(entering) = self.entering.take_if(|e| e.number == number) {
			self.entered(entering, reply);
		} else if let Some((mut copying, (page, _))) = self.copying.take_if(|c| c.asked == number).and_then(|c| c.lacks().map(|l| (c, l))) {
			let same = (reply.modified, reply.pages as usize, reply.kind) == (self.version, self.pages, self.kind);
			if same && reply.words.0 > 0 {
				copying.put(page, reply.words.0 as usize, &reply.data);
				self.copy_on(copying);
			} else {
				log(format_args!("预览窗口：复制时读不出 PDF 的文字（{:?}）", reply.status));
			}
		} else if let Some((_, paging)) = self.flow.asked.take_if(|a| a.0 == number) {
			self.flow = Flow::default();
			self.stage.borrow_mut().notice = None;
			self.ready = true;
			if reply.kind == Kind::Information {
				self.reset_side();
				self.clear();
			}
			self.kind = reply.kind;
			self.stage.borrow_mut().kind = reply.kind;
			if !paging || reply.kind == Kind::Image {
				self.resize(Sizing::of(&self.show.thing.path, self.show.thing.folder, Some(&reply)));
			}
			self.put(reply, paging);
		}
		self.fetch();
	}

	/// 显示读到的内容。
	fn put(&mut self, mut reply: Reply, paging: bool) {
		let thing = self.show.thing.clone();
		let (note, size) = (t::file_preview_message(reply.status), size_of(&thing));
		self.symbol = symbol(reply.kind);
		let sort = if thing.folder { t::file_preview_folder().to_owned() } else { extension(&thing.name).to_uppercase() };
		self.status = join([&*sort, &*size, note]);
		match reply.kind {
			Kind::Image => {
				if reply.width > 0 {
					let whole = format!("{} × {}", reply.source.0, reply.source.1);
					let frame = if reply.status == Status::Partial { t::file_preview_frame() } else { "" };
					let reduced = if reply.source.0 > reply.width || reply.source.1 > reply.height { t::file_preview_reduced() } else { "" };
					self.status = join([&*whole, &*size, frame, reduced]);
				}
				let longest = reply.source.0.max(reply.source.1);
				if let Some(picture) = picture(&mut reply) {
					self.stage.borrow_mut().put(Content::View(View::new(picture, longest)));
				}
			}
			Kind::Pdf | Kind::Slides => self.put_page(reply, paging),
			Kind::Archive | Kind::Folder => {
				let list = List::new(reply.entries, reply.kind == Kind::Archive, &self.look, &self.ink);
				self.order = (false, false);
				self.counted = join([&*t::file_preview_count(list.count()), note]);
				self.status.clone_from(&self.counted);
				self.put_list(list);
			}
			Kind::Document | Kind::Spreadsheet | Kind::Text => {
				self.pictures = picture(&mut reply);
				self.reading = Some(reply);
				self.read();
			}
			Kind::Audio | Kind::Video => {
				// 声音系统放不了的，先看能不能借到放得了的。
				self.mend = std::mem::take(&mut reply.mend);
				(self.lent, self.partly, self.resume) = (false, self.mend.mute, None);
				self.put_movie();
			}
			Kind::Information => self.notice('\u{E8A5}', note, join([&*thing.kind, &*size, &*thing.modified])),
		}
	}

	/// PDF 和幻灯片的一页。
	fn put_page(&mut self, mut reply: Reply, paging: bool) {
		self.pages = reply.pages as usize;
		let slides = reply.kind == Kind::Slides;
		let stale = self.version != reply.modified || self.stage.borrow().side.as_ref().is_none_or(|s| self.page < self.from || self.page >= self.from + s.count() || self.from + SPAN as usize > self.pages && self.from + s.count() != self.pages);
		if stale {
			self.reset_side();
			self.version = reply.modified;
			self.from = self.page / SPAN as usize * SPAN as usize;
			let texts = (self.from..self.pages.min(self.from + SPAN as usize)).map(|i| ((i + 1).to_string(), 0.0));
			let side = Side::new(if slides { t::file_preview_deck() } else { t::file_preview_pages() }, texts, if slides { 69.0 } else { 144.0 }, &self.look, &self.ink);
			self.stage.borrow_mut().side = Some(side);
		}
		let at = self.page - self.from;
		let count = (self.pages - self.from).min(SPAN as usize);
		let mut stage = self.stage.borrow_mut();
		if let Some(side) = &mut stage.side {
			side.choose(at);
		}
		let Some(picture) = picture(&mut reply) else {
			return;
		};
		if !slides && reply.sizes.len() == count && at < count {
			// 各页连成一列，一直往下滚。拿不到各页的大小时一页一页看。
			let zoom = if let (Content::Sheets(old), true) = (&stage.content, paging) { old.zoom } else { 1.0 };
			stage.put(Content::Sheets(Sheets::new(std::mem::take(&mut reply.sizes), at, picture, zoom, (self.from, self.pages))));
		} else if let Content::View(view) = &mut stage.content {
			view.turn(picture);
		} else {
			stage.put(Content::View(View::new(picture, 0)));
		}
	}

	/// 换上一份清单。空的就说没有内容。
	fn put_list(&mut self, mut list: List) {
		self.stage.borrow_mut().notice = None;
		if list.count() == 0 {
			self.stage.borrow_mut().put(Content::None);
			self.notice('\u{E8A5}', t::file_preview_empty(), "");
			return;
		}
		if (list.by_size, list.descending) != self.order {
			list.keep_order(self.order.0, self.order.1);
			self.order = (list.by_size, list.descending);
		}
		self.stage.borrow_mut().put(Content::List(list));
	}

	/// 按现在的方式排出正文或者表格。
	fn read(&mut self) {
		let Some(reply) = self.reading.take() else {
			return;
		};
		let thing = &self.show.thing;
		let (extension, size) = (extension(&thing.path), size_of(thing));
		let markdown = matches!(&*extension, "md" | "markdown" | "mdown");
		let data = matches!(&*extension, "csv" | "tsv");
		let (sheet, document) = (reply.kind == Kind::Spreadsheet, reply.kind == Kind::Document);
		let label = if sheet { t::file_preview_cells() } else if document { t::file_preview_document() } else { &*reply.encoding };
		let note = t::file_preview_message(reply.status);
		self.status = join([label, &*size, note]);
		let mut stage = self.stage.borrow_mut();
		stage.notice = None;
		if reply.text.trim().is_empty() && !sheet && self.pictures.is_none() {
			stage.put(Content::None);
			drop(stage);
			self.notice('\u{E8A5}', t::file_preview_empty(), "");
			return;
		}
		if sheet {
			self.pages = reply.pages as usize;
			if !stage.side.as_ref().is_some_and(|s| s.texts().eq(reply.sheets.iter().map(|s| &**s))) {
				stage.side = Some(Side::new(t::file_preview_sheets(), reply.sheets.iter().map(|s| (s.clone(), 0.0)), 0.0, &self.look, &self.ink));
			}
			if let Some(side) = &mut stage.side {
				side.choose(self.page);
			}
		}
		if !self.raw && (data || sheet) {
			let cells = split(&reply.text, if sheet || extension == "tsv" { '\t' } else { ',' }, !sheet);
			let partial = if cells.partial || reply.status == Status::Partial { t::file_preview_message(Status::Partial) } else { "" };
			if data {
				self.status = join([&*t::file_preview_table_size(cells.rows.len(), cells.columns), &*reply.encoding, partial]);
			}
			stage.put(Content::Grid(Grid::new(cells, self.look.body(), &self.ink)));
		} else if !self.raw && (markdown || document) {
			let (prose, partial) = Prose::article(&reply.text, markdown, reply.figures.clone(), self.pictures.clone(), &self.look, &self.ink);
			if partial && reply.status != Status::Partial {
				self.status = join([label, &*size, note, t::file_preview_message(Status::Partial)]);
			}
			let texts = prose.headings.iter().map(|(_, text, depth)| (text.clone(), (depth - 1) as f32 * 10.0));
			stage.side = (!prose.headings.is_empty()).then(|| Side::new(t::file_preview_overview(), texts, 0.0, &self.look, &self.ink));
			stage.put(Content::Prose(prose));
		} else {
			let code = !matches!(&*extension, "" | "txt" | "text" | "srt" | "vtt");
			stage.put(Content::Prose(Prose::plain(&reply.text, code, language(&extension), &self.look, &self.ink)));
		}
		stage.open = self.side && !self.raw;
		drop(stage);
		self.reading = Some(reply);
	}

	fn put_movie(&mut self) {
		// 在隔离桌面里检查时本来就是管理员身份，也不出声。
		if crate::app::elevated() && !self.sandbox {
			self.notice('\u{E8A5}', t::file_preview_elevated(), "");
			return;
		}
		if self.partly && self.borrow() {
			return;
		}
		if matches!(self.lend, Lend::Always(_)) {
			if !self.borrow() {
				self.notice('\u{E8A5}', t::file_preview_no_media(), "");
			}
			return;
		}
		self.movies += 1;
		let (Some(device), Some(poster)) = (window::device(), self.poster) else {
			return;
		};
		if self.mend.mute {
			self.soundless();
		}
		match Movie::open(&self.show.thing.path, &self.mend, (self.movies, poster), &device, self.volume / 100.0, self.sandbox) {
			Ok(movie) => self.put_player(movie),
			Err(error) => {
				log(format_args!("打不开播放器：{error}"));
				if !self.borrow() {
					self.notice('\u{E8A5}', t::file_preview_no_media(), "");
				}
			}
		}
	}

	/// 一个文件只借一次。
	fn may_borrow(&self) -> bool {
		!self.lent && self.lend != Lend::Never
	}

	/// 系统自带的放不了，借用电脑上已经装着的解码器。返回开始试了没有。
	fn borrow(&mut self) -> bool {
		let (Some(device), Some(poster), true) = (window::device(), self.poster, self.may_borrow()) else {
			return false;
		};
		log("预览窗口：系统自带的解码放不了，试试电脑上装着的");
		(self.lent, self.movies) = (true, self.movies + 1);
		self.put_player(Movie::borrow(&self.show.thing.path, (self.movies, poster), &device, self.volume / 100.0, self.sandbox, self.lend.act()));
		true
	}

	fn put_player(&mut self, movie: Movie) {
		self.stage.borrow_mut().movie = Some(movie);
		if self.kind == Kind::Audio {
			self.name_only();
		}
	}

	/// 状态里说声音放不了，只说一次。
	fn soundless(&mut self) {
		if !self.status.contains(t::file_preview_soundless()) {
			self.status = join([&*self.status, t::file_preview_soundless()]);
		}
	}

	/// 没有画面的只写名称和大小。
	fn name_only(&self) {
		self.notice('\u{E8D6}', &*self.show.thing.title, size_of(&self.show.thing));
	}

	fn played(&mut self, Heard(signal, number): Heard) {
		let mut stage = self.stage.borrow_mut();
		let Some(movie) = stage.movie.as_mut().filter(|m| m.is(number)) else {
			return;
		};
		match signal {
			Signal::Ready => {
				movie.ready = true;
				let borrowed = movie.borrowed();
				let blind = self.kind == Kind::Video && !movie.has_video();
				let soundless = borrowed && self.mend.mute && !movie.has_sound();
				if blind && if borrowed { self.mend.mute } else { self.may_borrow() } {
					stage.movie = None;
					drop(stage);
					if borrowed {
						// 借来的没有画面，系统的有画面没有声音，还是看系统的。
						self.put_movie();
					} else {
						// 系统的只放得出声音，借来的说不定有画面。借不到再回来。
						self.partly = true;
						self.borrow();
					}
					return;
				}
				if let Some((time, playing)) = self.resume.take() {
					movie.seek(time);
					movie.play(playing);
				}
				drop(stage);
				if blind {
					self.name_only();
				}
				if soundless {
					self.soundless();
				}
			}
			Signal::Frame => movie.look(),
			Signal::Ended => {
				movie.play(false);
				movie.seek(0.0);
			}
			Signal::Failed { error, code } => {
				let borrowed = movie.borrowed();
				if !borrowed {
					log(format_args!("预览窗口：放不了，错误 {error}，{code:#010X} {}", windows::core::HRESULT(code).message().trim()));
					// 显卡设备丢了的话，等窗口换好新的再打开。
					if window::device().is_some_and(|d| unsafe { d.GetDeviceRemovedReason() }.is_err()) {
						return;
					}
				}
				// 放到一半才放不了的，换一个从那里接着放。
				let spot = movie.time().filter(|_| movie.ready).map(|t| (t.0, movie.playing));
				self.resume = self.resume.or(spot);
				stage.movie = None;
				drop(stage);
				if borrowed && self.partly {
					self.put_movie();
				} else if borrowed || !self.borrow() {
					self.resume = None;
					self.notice('\u{E8A5}', t::file_preview_no_media(), "");
				}
			}
		}
	}

	fn play(&mut self) {
		if let Some(movie) = self.stage.borrow_mut().movie.as_mut().filter(|m| m.ready) {
			movie.play(!movie.playing);
			self.beat = now();
		}
	}

	fn set_volume(&mut self, volume: f64) {
		self.volume = volume;
		if volume > 0.0 {
			self.louder = volume;
		}
		if let Some(movie) = &self.stage.borrow().movie {
			movie.volume(volume / 100.0);
		}
	}

	/// 往前或者往后翻几页。
	fn turn(&mut self, step: isize) {
		let Some(target) = self.page.checked_add_signed(step).filter(|&p| p < self.pages && step != 0) else {
			return;
		};
		let mut stage = self.stage.borrow_mut();
		let within = target >= self.from && target - self.from < stage.side.as_ref().map_or(0, Side::count);
		self.page = target;
		if within && let Some(side) = &mut stage.side {
			side.choose(target - self.from);
		}
		if within && let Content::Sheets(sheets) = &mut stage.content {
			sheets.jump(target - self.from);
			return;
		}
		drop(stage);
		self.load(true);
	}

	/// 点了目录里的一项。
	fn section(&mut self, at: usize) {
		if matches!(self.kind, Kind::Pdf | Kind::Slides | Kind::Spreadsheet) {
			self.turn((self.from + at) as isize - self.page as isize);
			return;
		}
		let mut stage = self.stage.borrow_mut();
		if let Content::Prose(prose) = &mut stage.content {
			prose.jump(at);
		}
		if let Some(side) = &mut stage.side {
			side.choose(at);
		}
	}

	/// 滚动以后，页码和目录跟着换。
	fn follow(&mut self) {
		if self.flow.busy() {
			return;
		}
		let mut stage = self.stage.borrow_mut();
		let at = match &mut stage.content {
			Content::Sheets(sheets) => {
				self.page = self.from + sheets.current;
				sheets.current
			}
			Content::Prose(prose) if !prose.headings.is_empty() => prose.heading(),
			_ => return,
		};
		if let Some(side) = &mut stage.side {
			side.choose(at);
		}
	}

	fn magnify(&mut self, by: f32) {
		match &mut self.stage.borrow_mut().content {
			Content::View(view) => view.magnify(by, None),
			Content::Sheets(sheets) => sheets.magnify(by, None),
			_ => {}
		}
	}

	fn fit(&mut self) {
		match &mut self.stage.borrow_mut().content {
			Content::View(view) => view.reset(),
			Content::Sheets(sheets) => sheets.reset(),
			_ => {}
		}
	}

	fn sort(&mut self, by_size: bool) {
		if let Content::List(list) = &mut self.stage.borrow_mut().content {
			list.order(by_size);
			self.order = (list.by_size, list.descending);
		}
	}

	fn see_raw(&mut self, raw: bool) {
		if self.raw != raw && self.reading.is_some() {
			self.raw = raw;
			self.read();
		}
	}

	/// 进选中的文件夹，打开选中的文件，压缩包里是展开收起。
	fn activate(&mut self) {
		let mut stage = self.stage.borrow_mut();
		let Content::List(list) = &mut stage.content else {
			return;
		};
		if self.kind != Kind::Folder {
			list.toggle();
			return;
		}
		let Some((name, folder)) = list.picked().map(|r| (r.name.clone(), r.folder)) else {
			return;
		};
		drop(stage);
		// 名称是解码进程列出来的，里面不能有路径。
		if name.is_empty() || name == "." || name == ".." || name.contains(['\\', '/', ':']) {
			return;
		}
		let path = Path::new(self.folder.as_ref().unwrap_or(&self.show.thing.path)).join(&name).to_string_lossy().into_owned();
		if folder {
			self.cancel();
			let number = self.ask(Ask { path: path.clone(), hidden: self.hidden, edge: 800, ..Default::default() });
			self.entering = Some(Entering { number, path, name, slow: Some(now() + SLOW) });
		} else if Path::new(&path).is_file() {
			hand_over(&Said::OpenEntry(path));
		} else {
			self.status = join([&*t::file_preview_cant_open(&name), t::file_preview_message(Status::Unavailable)]);
		}
	}

	fn entered(&mut self, entering: Entering, reply: Reply) {
		let note = t::file_preview_message(reply.status);
		if reply.kind != Kind::Folder {
			self.status = join([&*t::file_preview_cant_open(&entering.name), note]);
			return;
		}
		let Content::List(list) = std::mem::replace(&mut self.stage.borrow_mut().content, Content::None) else {
			return;
		};
		let path = self.folder.replace(entering.path).unwrap_or_else(|| self.show.thing.path.clone());
		let title = std::mem::replace(&mut self.title, entering.name);
		self.trail.push(Stop { path, title, status: std::mem::take(&mut self.counted), list });
		let list = List::new(reply.entries, false, &self.look, &self.ink);
		self.counted = join([&*t::file_preview_count(list.count()), note]);
		self.status.clone_from(&self.counted);
		self.put_list(list);
	}

	/// 回到上一层文件夹，返回有没有上一层。
	fn leave_folder(&mut self) -> bool {
		if self.kind != Kind::Folder {
			return false;
		}
		let Some(mut stop) = self.trail.pop() else {
			return false;
		};
		self.cancel();
		self.folder = (!self.trail.is_empty()).then_some(stop.path);
		self.title = stop.title;
		self.counted = stop.status;
		self.status.clone_from(&self.counted);
		stop.list.dress(&self.look, &self.ink);
		let same = (stop.list.by_size, stop.list.descending) == self.order;
		self.put_list(stop.list);
		if !same && let Content::List(list) = &mut self.stage.borrow_mut().content {
			list.reveal();
		}
		true
	}

	fn copy(&mut self) {
		let copying = match &self.stage.borrow().content {
			Content::Sheets(sheets) => Copying::new(&sheets.layer),
			_ => None,
		};
		if let Some(copying) = copying {
			return self.copy_on(copying);
		}
		let copied = match &self.stage.borrow().content {
			Content::Prose(prose) => prose.copied(),
			Content::Grid(grid) => grid.copied(),
			_ => None,
		};
		self.give(copied);
	}

	/// 接着读缺的页，齐了就复制。
	fn copy_on(&mut self, mut copying: Copying) {
		if let Some(before) = self.copying.take() {
			self.forget(before.asked);
		}
		let Some((page, count)) = copying.lacks() else {
			return self.give(Some(copying.text()));
		};
		let ask = Ask { path: self.show.thing.path.clone(), hidden: self.hidden, edge: 1, page: page as u32, words: count.max(2) as u32, ..Default::default() };
		copying.asked = self.ask(ask);
		self.copying = Some(copying);
	}

	fn give(&self, copied: Option<String>) {
		let Some(copied) = copied.filter(|c| !c.is_empty()) else {
			return;
		};
		if self.sandbox {
			say(&Said::Copied(copied));
		} else if let Err(error) = window::put_text(&copied) {
			log(format_args!("写剪贴板失败：{error}"));
		}
	}

	fn select_all(&mut self) {
		match &mut self.stage.borrow_mut().content {
			Content::Prose(prose) => prose.select_all(),
			Content::Grid(grid) => grid.select_all(),
			Content::Sheets(sheets) => sheets.select_all(),
			_ => {}
		}
	}

	/// 选字拖在外面，要接着滚。
	fn crawling(&self) -> bool {
		matches!(&self.stage.borrow().content, Content::Sheets(sheets) if sheets.crawling())
	}

	/// 收起来，`back` 是把前台还给原来的窗口。
	fn dismiss(&mut self, back: bool) {
		if std::mem::replace(&mut self.gone, true) {
			return;
		}
		self.cancel();
		// 声音马上停。
		self.stage.borrow_mut().movie = None;
		if self.sandbox {
			log(format_args!("预览窗口占的内存：{}", Memory::sample()));
		}
		say(&Said::Gone);
		let ours = unsafe { GetForegroundWindow() } == window::handle();
		window::leave(if back && ours && !self.sandbox { self.back } else { 0 });
	}

	fn restyle(&mut self, look: Look) {
		self.look = look;
		self.ink = Ink::new(&self.look, &Palette::read());
		self.stage.borrow_mut().dress(&self.look, &self.ink);
		let at = |stage: &Stage| if let Content::Prose(prose) = &stage.content { prose.pane.y.at } else { 0.0 };
		let before = at(&self.stage.borrow());
		if matches!(self.stage.borrow().content, Content::Prose(_)) {
			// 正文的字号和颜色在排版时就定了，要重新排。
			self.read();
			if let Content::Prose(prose) = &mut self.stage.borrow_mut().content {
				prose.pane.y.at = before;
			}
		}
		window::restyle();
	}

	/// 表格不再接着方向键。
	fn unfocus(&self) {
		if let Content::Grid(grid) = &mut self.stage.borrow_mut().content {
			grid.focused = false;
		}
	}

	/// 归表格的键：方向键移动光标，按住 Shift 接着选。
	fn grid_key(&mut self, stroke: Stroke) -> bool {
		let mut stage = self.stage.borrow_mut();
		let Content::Grid(grid) = &mut stage.content else {
			return false;
		};
		const FAR: isize = 1 << 20;
		let (down, across) = match VIRTUAL_KEY(stroke.code) {
			VK_UP => (-1, 0),
			VK_DOWN => (1, 0),
			VK_LEFT => (0, -1),
			VK_RIGHT => (0, 1),
			VK_PRIOR => (-10, 0),
			VK_NEXT => (10, 0),
			VK_HOME => (0, -FAR),
			VK_END => (0, FAR),
			_ => return false,
		};
		grid.step(down, across, stroke.shift);
		true
	}

	/// 上下滚一点，返回有没有能滚的。
	fn roll(&mut self, code: VIRTUAL_KEY) -> bool {
		let mut stage = self.stage.borrow_mut();
		let line = match code {
			VK_UP => -16.0,
			VK_DOWN => 16.0,
			_ => 0.0,
		};
		match &mut stage.content {
			Content::Sheets(sheets) => sheets.roll(line),
			Content::View(view) => _ = view.pane.y.by(line),
			Content::Prose(prose) => {
				let bar = &mut prose.pane.y;
				let to = match code {
					VK_PRIOR => bar.at - bar.view,
					VK_NEXT => bar.at + bar.view,
					VK_HOME => 0.0,
					VK_END => bar.furthest(),
					_ => bar.at + line,
				};
				bar.to(to);
			}
			_ => return false,
		}
		true
	}

	/// 工具栏上的一个按钮。
	fn tool(&self, content: Node<Self>, tip: &str, base: Color, act: impl Fn(&mut Self) + 'static) -> Node<Self> {
		let act = move |v: &mut Self| {
			v.unfocus();
			act(v);
		};
		press(stack(vec![content.at(Align::Center)]), act)
			.back(Back::Shade([base, self.ink.hover, self.ink.selection]))
			.corner(self.look.button())
			.padding(9.0, 4.0, 9.0, 4.0)
			.at_least(34.0, 34.0)
			.margin(2.0, 0.0, 2.0, 0.0)
			.named(tip)
			.tip(tip)
	}

	fn icon(&self, symbol: char, tip: &str, on: bool, act: impl Fn(&mut Self) + 'static) -> Node<Self> {
		self.tool(glyph(symbol, 14.0).tone(Tone::Fixed(self.ink.ink)), tip, CLEAR, act).enabled(on).faint(if on { 1.0 } else { 0.38 })
	}

	/// 带字的，`on` 是现在选着它。
	fn choice(&self, label: &str, tip: &str, on: bool, act: impl Fn(&mut Self) + 'static) -> Node<Self> {
		self.tool(self.words(label, self.look.font()).unwrapped(), tip, if on { self.ink.selection } else { self.ink.group }, act)
	}

	fn words(&self, words: impl Into<String>, size: f32) -> Node<Self> {
		text(words).size(size).tone(Tone::Fixed(self.ink.ink))
	}

	fn quiet(&self, words: impl Into<String>) -> Node<Self> {
		self.words(words, self.look.font() - 1.0).tone(Tone::Fixed(self.ink.quiet))
	}

	fn group(&self, children: Vec<Node<Self>>) -> Node<Self> {
		row(children).back(Back::Fill(Tone::Fixed(self.ink.tool), false)).corner(self.look.paper()).padding(1.0, 3.0, 1.0, 3.0)
	}

	fn header(&self, width: f32) -> Node<Self> {
		let (ink, font) = (&self.ink, self.look.font());
		let back = match self.trail.last() {
			Some(stop) => {
				let tip = t::file_preview_back(&stop.title);
				self.icon('\u{E72B}', &tip, true, |v| _ = v.leave_folder()).margin(2.0, 0.0, 10.0, 0.0)
			}
			None => nothing(),
		};
		let badge = stack(vec![glyph(self.symbol, 21.0).tone(Tone::Fixed(ink.accent)).at(Align::Center)]).back(Back::Fill(Tone::Fixed(ink.badge), false)).corner(self.look.paper()).fixed(42.0).tall(42.0);
		let name = column(vec![self.words(&*self.title, font + 3.0).bold().trimmed(), self.quiet(&*self.status).trimmed().margin(0.0, 2.0, 0.0, 0.0)]);
		let staff = if self.look.staff { staff(ink.ink, self.look.light).fill().margin(12.0, 0.0, 0.0, 0.0) } else { space(0.0, 0.0).fill() };
		let mark = Tone::Flip(ink.on_accent, ink.ink);
		let label = if width >= 490.0 { text(t::file_preview_open()).size(font).bold().unwrapped().tone(mark).margin(7.0, 0.0, 0.0, 0.0) } else { nothing() };
		let open = self.tool(row(vec![glyph('\u{E8A7}', 14.0).tone(mark), label]), t::file_preview_open(), ink.accent, |_| hand_over(&Said::Open)).padding(14.0, 5.0, 14.0, 5.0);
		let open = open.enabled(self.ready).faint(if self.ready { 1.0 } else { 0.38 });
		row(vec![
			back,
			badge,
			row(vec![name, staff]).fill().margin(12.0, 6.0, 14.0, 6.0),
			open,
			// 和别的窗口一样，鼠标停上去是红底。
			self.tool(glyph('\u{E8BB}', 14.0).tone(Tone::Flip(ink.ink, ink.leave[1])), t::file_preview_close(), CLEAR, |v| v.dismiss(true)).back(leaving(ink.leave[0])).margin(12.0, 0.0, 2.0, 0.0),
		])
		.tall(self.look.header())
		.margin(5.0, 0.0, 0.0, 0.0)
	}

	/// 工具栏中间的几组，没有的不占地方。
	fn tools(&self) -> Vec<Node<Self>> {
		let stage = self.stage.borrow();
		let mut groups = Vec::new();
		if let Content::List(list) = &stage.content {
			let arrow = |on: bool| if !on { "" } else if list.descending { " ↓" } else { " ↑" };
			let name = format!("{}{}", t::file_preview_by_name(), arrow(!list.by_size));
			let mut sorts = vec![self.choice(&name, t::file_preview_by_name(), !list.by_size, |v| v.sort(false))];
			if list.has_sizes() {
				let size = format!("{}{}", t::file_preview_by_size(), arrow(list.by_size));
				sorts.push(self.choice(&size, t::file_preview_by_size(), list.by_size, |v| v.sort(true)));
			}
			groups.push(self.group(sorts));
		}
		if self.reading.is_some() && matches!(&*extension(&self.show.thing.path), "md" | "markdown" | "mdown" | "csv" | "tsv") {
			let formatted = if matches!(&*extension(&self.show.thing.path), "csv" | "tsv") { t::file_preview_grid() } else { t::file_preview_reading() };
			groups.push(self.group(vec![self.choice(formatted, formatted, !self.raw, |v| v.see_raw(false)), self.choice(t::file_preview_source(), t::file_preview_source(), self.raw, |v| v.see_raw(true))]));
		}
		if self.paged() {
			let label = match self.kind {
				Kind::Slides => t::file_preview_slide(self.page + 1, self.pages),
				Kind::Spreadsheet => t::file_preview_sheet(self.page + 1, self.pages),
				_ => t::file_preview_page(self.page + 1, self.pages),
			};
			let pages = vec![
				self.icon('\u{E74A}', t::file_preview_previous_page(), self.page > 0, |v| v.turn(-1)),
				self.words(label, self.look.font()).unwrapped().margin(6.0, 0.0, 6.0, 0.0),
				self.icon('\u{E74B}', t::file_preview_next_page(), self.page + 1 < self.pages, |v| v.turn(1)),
			];
			groups.push(self.group(pages).margin(4.0, 1.0, 4.0, 1.0));
		}
		let zoom = match &stage.content {
			Content::View(view) => Some((view.zoom, view.percent())),
			Content::Sheets(sheets) => Some((sheets.zoom, sheets.zoom)),
			_ => None,
		};
		if let Some((zoom, percent)) = zoom {
			let zooms = vec![
				self.icon('\u{E738}', t::file_preview_out(), zoom > ZOOM.0, |v| v.magnify(0.8)),
				self.words(format!("{:.0}%", percent * 100.0), self.look.font()).unwrapped().aligned(Align::Center).at_least(54.0, 0.0),
				self.icon('\u{E710}', t::file_preview_in(), zoom < ZOOM.1, |v| v.magnify(1.25)),
				self.choice(t::file_preview_fit(), t::file_preview_fit(), (zoom - 1.0).abs() < 0.001, Self::fit),
			];
			groups.push(self.group(zooms).margin(4.0, 1.0, 4.0, 1.0));
		}
		groups
	}

	/// 有翻页的一组。
	fn paged(&self) -> bool {
		self.pages > 0 && matches!(self.kind, Kind::Pdf | Kind::Slides | Kind::Spreadsheet) && !matches!(self.stage.borrow().content, Content::None)
	}

	/// 播放、进度和音量。
	fn player(&self, width: f32) -> Option<Node<Self>> {
		let stage = self.stage.borrow();
		let movie = stage.movie.as_ref()?;
		let time = movie.time().filter(|_| movie.ready);
		let (at, whole) = time.unwrap_or((0.0, 1.0));
		let at = self.seeking.unwrap_or(at);
		let play = if movie.playing { ('\u{E769}', t::file_preview_pause()) } else { ('\u{E768}', t::file_preview_play()) };
		let play = self.tool(glyph(play.0, 14.0).tone(Tone::Flip(self.ink.on_accent, self.ink.ink)), play.1, self.ink.accent, Self::play).enabled(movie.ready).faint(if movie.ready { 1.0 } else { 0.38 });
		let seek = slider(0.0, whole, whole / 1000.0, at, |v: &mut Self, (to, done)| {
			v.seeking = (!done).then_some(to);
			if let Some(movie) = &mut v.stage.borrow_mut().movie {
				movie.seek(to);
			}
		});
		let speaker = match self.volume {
			v if v <= 0.0 => '\u{E74F}',
			v if v < 34.0 => '\u{E993}',
			v if v < 67.0 => '\u{E994}',
			_ => '\u{E995}',
		};
		let mute = self.icon(speaker, if self.volume > 0.0 { t::file_preview_mute() } else { t::file_preview_unmute() }, true, |v| v.set_volume(if v.volume > 0.0 { 0.0 } else { v.louder }));
		let volume = slider(0.0, 100.0, 1.0, self.volume, |v: &mut Self, (to, _)| v.set_volume(to)).fixed(if width < 450.0 { 54.0 } else { 76.0 });
		Some(
			row(vec![
				play,
				seek.enabled(time.is_some()).named(t::file_preview_seek()).fill().margin(12.0, 0.0, 12.0, 0.0),
				self.quiet(time.map(|_| clock(at, whole)).unwrap_or_default()).unwrapped(),
				row(vec![mute, volume.named(t::file_preview_volume()).tip(format!("{} {:.0}%", t::file_preview_volume(), self.volume))]).margin(6.0, 0.0, 0.0, 0.0),
			])
			.margin(6.0, 0.0, 6.0, 0.0),
		)
	}

	fn footer(&self, width: f32) -> Node<Self> {
		let font = self.look.font();
		let (tools, player) = (self.tools(), self.player(width));
		let any = !tools.is_empty() || player.is_some();
		let needed = if self.paged() { 654.0 } else if player.is_some() { 640.0 } else { 500.0 } * (font / 14.0).max(1.0);
		let toggle = {
			let stage = self.stage.borrow();
			if stage.side.is_some() && !self.raw {
				let base = if stage.side_shown() { self.ink.selection } else { self.ink.group };
				self.tool(glyph('\u{E700}', 14.0).tone(Tone::Fixed(self.ink.ink)), t::file_preview_toggle(), base, |v| {
					v.side = !v.side;
					v.stage.borrow_mut().open = v.side && !v.raw;
					v.fetch();
				})
			} else {
				nothing()
			}
		};
		let Show { at, total, .. } = self.show;
		let navigation = self.group(vec![
			toggle,
			self.icon('\u{E76B}', t::file_preview_previous(), at > 0, |_| say(&Said::Go(-1))),
			self.words(format!("{}  /  {total}", at + 1), font).bold().unwrapped().margin(9.0, 0.0, 9.0, 0.0),
			self.icon('\u{E76C}', t::file_preview_next(), at + 1 < total, |_| say(&Said::Go(1))),
		]);
		let help = if width > needed + 175.0 || !any && width >= 480.0 { self.quiet(t::file_preview_help()).unwrapped().margin(10.0, 0.0, 6.0, 0.0) } else { nothing() };
		let middle = match player {
			Some(player) => player,
			None if any => stack(vec![wrap(tools, 0.0, 0.0).at(Align::Center)]),
			None => space(0.0, 0.0),
		};
		let footer = if any && width < needed {
			column(vec![row(vec![navigation, space(0.0, 0.0).fill()]), middle.margin(0.0, 5.0, 0.0, 0.0)])
		} else {
			row(vec![navigation, middle.fill().margin(8.0, 0.0, 8.0, 0.0), help])
		};
		footer.margin(2.0, 11.0, 2.0, 11.0)
	}

	fn touched(&mut self, act: Act) {
		match act {
			Act::None => {}
			Act::Section(at) => self.section(at),
			Act::Enter => self.activate(),
		}
		self.crawl = self.crawling().then(|| self.crawl.unwrap_or(now() + CRAWL));
		self.follow();
		self.fetch();
	}

	/// 中间的一块，自己画、自己处理鼠标。
	fn paper(&self) -> Node<Self> {
		let stage = Rc::clone(&self.stage);
		let draw = sketch(0.0, 0.0, Rc::new(move |canvas: &Canvas, area| stage.borrow_mut().draw(canvas, area))).fill().growing().named(&*self.title);
		let node = Node {
			role: Role::Touch(Rc::new(|v: &mut Self, touch| {
				let act = v.stage.borrow_mut().touch(touch);
				v.touched(act);
			})),
			voice: Some(Voice {
				say: |v| v.stage.borrow().aloud(),
				pick: |v, at, open| {
					let act = v.stage.borrow_mut().pick(at, open);
					v.touched(act);
				},
			}),
			..draw
		};
		match self.stage.borrow().tip() {
			Some(tip) => node.tip(tip),
			None => node,
		}
	}
}

/// 请主程序打开文件。现在是这个窗口在最前面，要让打开的程序到前面来得由它放行。
fn hand_over(said: &Said) {
	let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
	say(said);
}

/// 大小，文件夹没有。
fn size_of(thing: &super::Thing) -> String {
	if thing.folder { String::new() } else { file_size(thing.size) }
}

/// 名称后面的五线谱。
fn staff(ink: Color, light: bool) -> Node<Viewer> {
	let draw = move |canvas: &Canvas, area: Area| {
		let scale = canvas.scale();
		let Some(score) = Score::title(area.x * scale, area.right() * scale, area.middle().1 * scale, scale) else {
			return Ok(());
		};
		let tones = title_tones(light);
		let tone = |part: f32| [ink[0], ink[1], ink[2], ink[3] * part];
		let place = |r: &crate::model::Rect| Area::new(r.left as f32 / scale, r.top as f32 / scale, r.width() as f32 / scale, r.height() as f32 / scale);
		for line in &score.lines {
			let line = place(line);
			let fade = Area { width: TITLE_FADE, ..line };
			canvas.blend(fade, 0.0, &[(0.0, tone(0.0)), (1.0, tone(tones.line))])?;
			canvas.fill(line.shrink([TITLE_FADE, 0.0, 0.0, 0.0]), 0.0, tone(tones.line));
		}
		score.bars.iter().for_each(|r| canvas.fill(place(r), 0.0, tone(tones.bar)));
		score.notes.iter().for_each(|r| canvas.fill(place(r), 0.0, tone(tones.note)));
		Ok(())
	};
	sketch(0.0, 20.0, Rc::new(draw))
}

impl App for Viewer {
	fn view(&self) -> Node<Self> {
		let (width, _) = window::size();
		let (ink, corner) = (self.ink, window::corner());
		let border = self.look.border;
		let body = column(vec![
			self.header(width).margin(18.0, 0.0, 13.0, 0.0),
			self.paper().margin(13.0, 0.0, 13.0, 0.0),
			self.footer(width).margin(15.0, 11.0, 15.0, 11.0),
		]);
		let shade = space(0.0, self.look.header()).back(Back::Fill(Tone::Fixed(ink.shade), false));
		let edge = sketch(0.0, 0.0, Rc::new(move |canvas: &Canvas, area| {
			if border {
				canvas.outline(area, corner, ink.rim, canvas.hair());
			}
			Ok(())
		}));
		stack(vec![column(vec![shade]), body, edge.fill().at(Align::Stretch)]).back(Back::Fill(Tone::Fixed(ink.surface), false))
	}

	fn title(&self) -> String {
		t::built_in_preview().to_owned()
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		let what = match what.downcast::<Arrived>() {
			Ok(arrived) => return self.arrived(arrived.0, arrived.1),
			Err(what) => what,
		};
		let what = match what.downcast::<Laid>() {
			Ok(_) => {
				self.time_opening();
				self.follow();
				return self.fetch();
			}
			Err(what) => what,
		};
		let what = match what.downcast::<Heard>() {
			Ok(heard) => return self.played(*heard),
			Err(what) => what,
		};
		let what = match what.downcast::<Poster>() {
			Ok(poster) => {
				let poster = *poster;
				self.poster = Some(poster);
				self.stage.borrow_mut().poster = Some(poster);
				return;
			}
			Err(what) => what,
		};
		match what.downcast::<Sent>() {
			Ok(sent) => match *sent {
				Sent::Show(show) => self.display(show),
				Sent::Look(look) => self.restyle(look),
				Sent::Close(back) => self.dismiss(back),
				Sent::Start(_) | Sent::Probe(_) => {}
			},
			Err(_) => self.dismiss(false),
		}
	}

	fn probed(&mut self, answer: String) {
		say(&Said::Probed(answer));
	}

	fn closing(&mut self) -> bool {
		self.dismiss(true);
		false
	}

	fn deactivated(&mut self) {
		if !self.sandbox {
			self.dismiss(false);
		}
	}

	fn due(&self) -> Option<f64> {
		let playing = self.stage.borrow().movie.as_ref().is_some_and(|m| m.playing || m.ready && m.time().is_none());
		let beat = playing.then_some(self.beat + BEAT);
		let times = [self.flow.begin.map(|b| b.0), self.flow.slow, self.entering.as_ref().and_then(|e| e.slow), self.settled, self.crawl, beat];
		times.into_iter().flatten().min_by(f64::total_cmp).map(|at| (at - now()).max(0.0))
	}

	fn tick(&mut self) {
		let time = now();
		if self.flow.begin.is_some_and(|b| b.0 <= time) {
			self.begin();
		}
		if self.flow.slow.take_if(|s| *s <= time).is_some() {
			self.notice('\u{E8A5}', t::file_preview_loading(), "");
		}
		if self.entering.as_mut().is_some_and(|e| e.slow.take_if(|s| *s <= time).is_some()) {
			t::file_preview_loading().clone_into(&mut self.status);
		}
		if self.settled.take_if(|s| *s <= time).is_some() && unsafe { GetForegroundWindow() } != window::handle() {
			self.dismiss(false);
		}
		if self.crawl.take_if(|c| *c <= time).is_some() {
			if let Content::Sheets(sheets) = &mut self.stage.borrow_mut().content {
				sheets.crawl();
			}
			self.crawl = self.crawling().then_some(time + CRAWL);
			self.follow();
			self.fetch();
		}
		self.beat = self.beat.max(time - BEAT / 2.0);
	}

	fn moving(&self) -> bool {
		self.stage.borrow().movie.as_ref().is_some_and(|m| m.playing && m.has_video() || m.waiting())
	}

	fn fresh(&mut self) -> Fresh {
		let time = now();
		let drawn = self.stage.borrow_mut().movie.as_mut().is_some_and(Movie::step);
		if time >= self.beat + BEAT {
			self.beat = time;
			return Fresh::Layout;
		}
		if drawn { Fresh::Draw } else { Fresh::Same }
	}

	fn renewed(&mut self) {
		let Some(mut movie) = self.stage.borrow_mut().movie.take() else {
			return;
		};
		if window::device().is_some_and(|device| movie.renew(&device)) {
			self.stage.borrow_mut().movie = Some(movie);
			return;
		}
		// 还没打开就又换了的，仍照最早的来。
		self.resume = self.resume.or_else(|| Some((movie.time()?.0, movie.playing)));
		drop(movie);
		self.put_movie();
	}

	fn palette(&self) -> Palette {
		self.ink.palette(&self.look, &Palette::read())
	}

	fn under(&self) -> Under {
		Under { fill: self.look.under.unwrap_or_default(), corner: self.look.corner }
	}

	fn caption(&self) -> f32 {
		self.look.header()
	}

	fn sizing(&mut self, step: Drag) {
		match step {
			Drag::Start => self.moving = true,
			Drag::Edge => (self.manual, self.deferred) = (true, None),
			Drag::End => {
				self.moving = false;
				if let Some(sizing) = self.deferred.take() {
					self.resize(sizing);
				}
			}
		}
	}

	fn wheel(&mut self, turn: &Turn) -> bool {
		// 新的一页还没画好时，滚轮先不翻页。
		if self.flow.busy() && self.kind == Kind::Slides && !turn.control {
			return true;
		}
		let page = self.stage.borrow_mut().wheel(turn);
		if let Some(down) = page
			&& if down { self.page + 1 < self.pages } else { self.page > 0 }
		{
			if let Content::View(view) = &mut self.stage.borrow_mut().content {
				view.turned();
			}
			self.turn(if down { 1 } else { -1 });
		}
		self.follow();
		self.fetch();
		true
	}

	fn menu(&mut self, _at: (f32, f32)) {
		let some = match &self.stage.borrow().content {
			Content::Prose(prose) => prose.copied().is_some(),
			Content::Sheets(sheets) if sheets.readable() => sheets.chosen().is_some(),
			_ => return,
		};
		if self.sandbox {
			return;
		}
		match window::menu(&[(t::file_preview_copy(), some), (menu_select_all(), true)]) {
			Some(0) => self.copy(),
			Some(1) => self.select_all(),
			_ => {}
		}
	}

	fn cursor(&self, at: (f32, f32), over: Option<Sort>) -> Option<PCWSTR> {
		if self.stage.borrow().covers(at) {
			return Some(match self.stage.borrow().pointer(at) {
				Pointer::Arrow => IDC_ARROW,
				Pointer::Hand => IDC_HAND,
				Pointer::Text => IDC_IBEAM,
			});
		}
		Some(if over.is_some() { IDC_HAND } else { IDC_ARROW })
	}

	/// 键都先看一遍，和 WPF 版一样：空格总是收起，不会按到有焦点的按钮上。
	fn intercept(&mut self, stroke: Stroke) -> bool {
		let code = VIRTUAL_KEY(stroke.code);
		let repeated = window::repeated();
		if code == VK_XBUTTON1 || code == VK_LEFT && stroke.alt && !stroke.control && !stroke.shift {
			return self.leave_folder();
		}
		if stroke.control && !stroke.shift && !stroke.alt && matches!(code, VK_A | VK_C) {
			if code == VK_A {
				self.select_all();
			} else if !repeated {
				self.copy();
			}
			return true;
		}
		let focused = matches!(&self.stage.borrow().content, Content::Grid(grid) if grid.focused);
		if focused && !stroke.control && !stroke.alt && !stroke.win && !matches!(code, VK_ESCAPE | VK_SPACE) {
			return self.grid_key(stroke);
		}
		if stroke.control || stroke.shift || stroke.alt || stroke.win {
			return false;
		}
		let listed = matches!(self.stage.borrow().content, Content::List(_));
		if listed && code == VK_RETURN {
			if matches!(&self.stage.borrow().content, Content::List(list) if list.picked().is_none()) {
				return false;
			}
			if !repeated {
				self.activate();
			}
			return true;
		}
		if let Content::List(list) = &mut self.stage.borrow_mut().content {
			let last = list.count() as isize;
			let by = match code {
				VK_UP => -1,
				VK_DOWN => 1,
				VK_PRIOR => -8,
				VK_NEXT => 8,
				VK_HOME => -last,
				VK_END => last,
				_ => 0,
			};
			if by != 0 {
				list.step(by);
				return true;
			}
		}
		let edge = |down: bool| matches!(&self.stage.borrow().content, Content::View(view) if view.pane.y.at_edge(down));
		match code {
			VK_ESCAPE | VK_SPACE => {
				if !repeated {
					self.dismiss(true);
				}
			}
			VK_LEFT => say(&Said::Go(-1)),
			VK_RIGHT => say(&Said::Go(1)),
			VK_BACK => return self.leave_folder(),
			VK_PRIOR | VK_NEXT if self.pages > 0 => self.turn(if code == VK_PRIOR { -1 } else { 1 }),
			VK_UP | VK_DOWN if self.pages > 0 && edge(code == VK_DOWN) => self.turn(if code == VK_UP { -1 } else { 1 }),
			VK_HOME if self.pages > 0 => self.turn(-(self.page as isize)),
			VK_END if self.pages > 0 => self.turn((self.pages - 1 - self.page) as isize),
			VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END => _ = self.roll(code),
			VK_ADD | VK_OEM_PLUS => self.magnify(1.25),
			VK_SUBTRACT | VK_OEM_MINUS => self.magnify(0.8),
			_ => return false,
		}
		self.follow();
		self.fetch();
		true
	}

	fn describe(&self) -> String {
		format!("{}\n读取：{}", self.stage.borrow().describe(), if self.flow.busy() || self.stage.borrow().renewed { "正在读" } else { "读完了" })
	}
}
