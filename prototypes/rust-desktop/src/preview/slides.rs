//! 画幻灯片的一页：只画包里静态的形状、图片和文字，主图和侧栏的小图都走这里。
//! 规则与 WPF 版 `PreviewArchive.Slides.cs` 和 `PreviewArchive.Documents.cs` 的 `OpenSlides` 一致。

use std::collections::HashMap;
use std::io::Result;

use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
	D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
	D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
	DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
	DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, IWICBitmap, WICBitmapCacheOnDemand};
use windows::core::{HSTRING, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::office::{Package, said};
use super::picture::{self, Bitmap};
use super::xml::Node;
use super::{Ask, Kind, LONGEST_EDGE, Reply, Status};

/// 红、绿、蓝。
type Color = [u8; 3];
const BLACK: Color = [0; 3];
const WHITE: Color = [255; 3];

/// 一页最多画多少个形状。
const MOST_SHAPES: usize = 400;
/// 文件里的长度单位，一磅是 12700。
const POINT: f64 = 12_700.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
	x: f64,
	y: f64,
	width: f64,
	height: f64,
}

impl Place {
	fn right(&self) -> f64 {
		self.x + self.width
	}

	fn bottom(&self) -> f64 {
		self.y + self.height
	}

	fn edges(&self) -> D2D_RECT_F {
		D2D_RECT_F { left: self.x as f32, top: self.y as f32, right: self.right() as f32, bottom: self.bottom() as f32 }
	}
}

/// 画在内存里的一页，坐标是文件里的。
struct Board {
	target: ID2D1RenderTarget,
	bitmap: IWICBitmap,
	words: IDWriteFactory,
	size: (u32, u32),
	turns: Vec<Matrix3x2>,
}

impl Board {
	fn new(width: f64, height: f64, edge: u32) -> windows::core::Result<Self> {
		let scale = f64::from(edge) / width.max(height);
		let side = |length: f64| ((length * scale).round() as u32).max(1);
		let size = (side(width), side(height));
		unsafe {
			let bitmap = picture::factory()?.CreateBitmap(size.0, size.1, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
			let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
			let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
			let target = factory.CreateWicBitmapRenderTarget(&bitmap, &D2D1_RENDER_TARGET_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, ..Default::default() })?;
			target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
			target.BeginDraw();
			let first = Matrix3x2::scale(scale as f32, scale as f32);
			target.SetTransform(&first);
			Ok(Self { target, bitmap, words: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?, size, turns: vec![first] })
		}
	}

	/// 里面的东西先照 `turn` 变换，再照外面的。
	fn push(&mut self, turn: Matrix3x2) {
		let whole = turn * *self.turns.last().expect("最外面的一层一直在");
		self.turns.push(whole);
		unsafe { self.target.SetTransform(&whole) };
	}

	fn pop(&mut self) {
		self.turns.pop();
		unsafe { self.target.SetTransform(self.turns.last().expect("最外面的一层一直在")) };
	}

	fn clip(&self, place: Place) {
		unsafe { self.target.PushAxisAlignedClip(&place.edges(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
	}

	fn unclip(&self) {
		unsafe { self.target.PopAxisAlignedClip() };
	}

	fn brush(&self, [r, g, b]: Color) -> windows::core::Result<ID2D1SolidColorBrush> {
		let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
		unsafe { self.target.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1.0 }, None) }
	}

	fn shape(&self, form: &str, place: Place, fill: Option<Color>, line: Option<Color>, ink: Color) -> windows::core::Result<()> {
		let (rect, target) = (place.edges(), &self.target);
		let fill = fill.map(|c| self.brush(c)).transpose()?;
		let line = line.or((form == "line").then_some(ink)).map(|c| self.brush(c)).transpose()?;
		unsafe {
			match form {
				"ellipse" => {
					let ellipse = D2D1_ELLIPSE { point: Vector2 { x: (rect.left + rect.right) / 2.0, y: (rect.top + rect.bottom) / 2.0 }, radiusX: (rect.right - rect.left) / 2.0, radiusY: (rect.bottom - rect.top) / 2.0 };
					fill.inspect(|b| target.FillEllipse(&ellipse, b));
					line.inspect(|b| target.DrawEllipse(&ellipse, b, 1.0, None));
				}
				"line" => {
					line.inspect(|b| target.DrawLine(Vector2 { x: rect.left, y: rect.top }, Vector2 { x: rect.right, y: rect.bottom }, b, 1.0, None));
				}
				"roundRect" => {
					let round = D2D1_ROUNDED_RECT { rect, radiusX: 8.0, radiusY: 8.0 };
					fill.inspect(|b| target.FillRoundedRectangle(&round, b));
					line.inspect(|b| target.DrawRoundedRectangle(&round, b, 1.0, None));
				}
				_ => {
					fill.inspect(|b| target.FillRectangle(&rect, b));
					line.inspect(|b| target.DrawRectangle(&rect, b, 1.0, None));
				}
			}
		}
		Ok(())
	}

	fn picture(&self, image: &Bitmap, place: Place) -> windows::core::Result<()> {
		let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
		unsafe {
			let size = D2D_SIZE_U { width: image.width, height: image.height };
			let bitmap = self.target.CreateBitmap(size, Some(image.pixels.as_ptr().cast()), image.width * 4, &D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0 })?;
			self.target.DrawBitmap(&bitmap, Some(&place.edges()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
		}
		Ok(())
	}

	/// 写一段文字，返回占了多高。
	fn write(&self, text: &str, place: Place, color: Color, size: f64, bold: bool, align: DWRITE_TEXT_ALIGNMENT) -> windows::core::Result<f64> {
		let text = HSTRING::from(text.chars().take(4096).collect::<String>());
		let weight = if bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
		let most = place.height.max(size * 1.55) as f32;
		unsafe {
			let format = self.words.CreateTextFormat(w!("Segoe UI"), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size as f32, w!("zh-CN"))?;
			format.SetTextAlignment(align)?;
			format.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &self.words.CreateEllipsisTrimmingSign(&format)?)?;
			let layout = self.words.CreateTextLayout(&text, &format, place.width as f32, most)?;
			self.target.DrawTextLayout(Vector2 { x: place.x as f32, y: place.y as f32 }, &layout, &self.brush(color)?, D2D1_DRAW_TEXT_OPTIONS_CLIP);
			let mut metrics = DWRITE_TEXT_METRICS::default();
			layout.GetMetrics(&mut metrics)?;
			Ok(f64::from(metrics.height.min(most)))
		}
	}

	fn finish(self, reply: Reply, pages: usize) -> windows::core::Result<Reply> {
		let (width, height) = self.size;
		let mut data = vec![0; (width * height * 4) as usize];
		unsafe {
			self.target.EndDraw(None, None)?;
			self.bitmap.CopyPixels(std::ptr::null(), width * 4, &mut data)?;
		}
		Ok(Reply { width, height, pages: pages as u32, data, ..reply })
	}
}

fn number(node: Option<&Node>, name: &str, otherwise: f64) -> f64 {
	node.and_then(|n| n.plain(name)).and_then(|v| v.parse::<i64>().ok()).map_or(otherwise, |v| v.clamp(-100_000_000, 100_000_000) as f64)
}

fn hex(text: &str) -> Option<Color> {
	let value = Some(text).filter(|t| t.len() == 6).and_then(|t| u32::from_str_radix(t, 16).ok())?;
	let [_, r, g, b] = value.to_be_bytes();
	Some([r, g, b])
}

/// 主题里的颜色按名称找。
struct Colors(HashMap<String, Color>);

impl Colors {
	fn of(&self, node: Option<&Node>) -> Option<Color> {
		let color = node?.any(|n| matches!(n.name.as_str(), "srgbClr" | "schemeClr" | "sysClr"))?;
		let value = color.plain("lastClr").or_else(|| color.plain("val"))?;
		hex(value).or_else(|| {
			let name = match value {
				"tx1" => "dk1",
				"tx2" => "dk2",
				"bg1" => "lt1",
				"bg2" => "lt2",
				name => name,
			};
			self.0.get(name).copied()
		})
	}
}

/// 按路径往下找。
fn down<'a>(node: Option<&'a Node>, names: &[&str]) -> Option<&'a Node> {
	names.iter().try_fold(node?, |node, name| node.child(name))
}

/// 版式或母版里对应的占位框。
fn placeholder<'a>(page: Option<&'a Node>, mark: Option<&Node>) -> Option<&'a Node> {
	let mark = mark?;
	let (index, kind) = (mark.plain("idx"), mark.plain("type").unwrap_or("body"));
	page?.all("sp").into_iter().find(|shape| shape.first("ph").is_some_and(|ph| if index.is_some() { ph.plain("idx") == index } else { ph.plain("type") == Some(kind) }))
}

/// 画一页要用到的。
struct Slide<'a> {
	package: &'a mut Package,
	board: Board,
	colors: Colors,
	layout: Option<Node>,
	master: Option<Node>,
	ink: Color,
	page: Place,
	shapes: usize,
	edge: u32,
}

pub fn power_point(package: &mut Package, ask: &Ask) -> Result<Reply> {
	let parts = package.parts("ppt/presentation.xml", "sldId", "ppt/slides/")?;
	let Some((path, _)) = parts.get(ask.page as usize) else {
		return Ok(Reply::info(Status::Unavailable));
	};
	let slide = package.load(path)?;
	let size = package.load("ppt/presentation.xml")?;
	let size = size.first("sldSz");
	let width = (number(size, "cx", 12_192_000.0) / POINT).clamp(64.0, 4096.0);
	let height = (number(size, "cy", 6_858_000.0) / POINT).clamp(64.0, 4096.0);
	for paragraph in slide.all("p") {
		if !package.append(&said(paragraph)) {
			break;
		}
	}
	let links = package.links(path)?;
	let mut near = |links: &HashMap<String, String>, folder: &str| -> Result<Option<(Node, HashMap<String, String>)>> {
		let Some(path) = links.values().find(|p| p.starts_with(folder)) else {
			return Ok(None);
		};
		Ok(Some((package.load(path)?, package.links(path)?)))
	};
	let (layout, layout_links) = near(&links, "ppt/slideLayouts/")?.unzip();
	let (master, master_links) = layout_links.as_ref().map(|l| near(l, "ppt/slideMasters/")).transpose()?.flatten().unzip();
	let theme = master_links.as_ref().and_then(|l| l.values().find(|p| p.starts_with("ppt/theme/")).cloned()).filter(|p| package.has(p));
	let mut colors = Colors([("dk1", BLACK), ("lt1", WHITE), ("accent1", [70, 130, 180])].map(|(n, c)| (n.to_owned(), c)).into());
	if let Some(theme) = theme {
		for color in package.load(&theme)?.first("clrScheme").map_or(&[][..], |s| &s.children) {
			if let Some(value) = colors.of(Some(color)) {
				colors.0.insert(color.name.clone(), value);
			}
		}
	}
	let ground = [Some(&slide), layout.as_ref(), master.as_ref()].into_iter().find_map(|page| down(page, &["cSld", "bg"]));
	let paper = colors.of(ground).unwrap_or(WHITE);
	let bright = f64::from(paper[0]) * 0.21 + f64::from(paper[1]) * 0.72 + f64::from(paper[2]) * 0.07;
	let page = Place { x: 0.0, y: 0.0, width, height };
	let board = Board::new(width, height, ask.edge)?;
	board.shape("rect", page, Some(paper), None, BLACK)?;
	let ink = if bright < 130.0 { WHITE } else { BLACK };
	let mut slide_board = Slide { package, board, colors, layout, master, ink, page, shapes: 0, edge: ask.edge };
	let tree = down(Some(&slide), &["cSld", "spTree"]);
	if let Some(tree) = tree {
		// 母版和版式先画，占位框里的提示文字不画。
		for from_master in [true, false] {
			let page = if from_master { slide_board.master.take() } else { slide_board.layout.take() };
			let links = if from_master { &master_links } else { &layout_links };
			let shown = !from_master || slide.plain("showMasterSp") != Some("0");
			if let (Some(tree), Some(links), true) = (down(page.as_ref(), &["cSld", "spTree"]), links, shown) {
				slide_board.tree(tree, links, true, 0)?;
			}
			*if from_master { &mut slide_board.master } else { &mut slide_board.layout } = page;
		}
		slide_board.tree(tree, &links, false, 0)?;
	}
	let Slide { package, board, shapes, .. } = slide_board;
	if tree.is_none() || shapes == 0 {
		package.partial = true;
		let place = Place { x: width * 0.07, y: height * 0.1, width: width * 0.86, height: height * 0.8 };
		board.write(package.written(), place, ink, 22.0, false, DWRITE_TEXT_ALIGNMENT_LEADING)?;
	}
	Ok(board.finish(package.finish(Kind::Slides), parts.len())?)
}

impl Slide<'_> {
	fn tree(&mut self, tree: &Node, links: &HashMap<String, String>, template: bool, depth: usize) -> windows::core::Result<()> {
		if depth > 8 {
			return Ok(());
		}
		for shape in &tree.children {
			let kind = shape.name.as_str();
			if matches!(kind, "" | "nvGrpSpPr" | "grpSpPr" | "extLst") {
				continue;
			}
			if !matches!(kind, "sp" | "pic" | "grpSp" | "cxnSp" | "graphicFrame") {
				self.package.partial = true;
				continue;
			}
			let mark = shape.first("ph");
			if template && mark.is_some() {
				continue;
			}
			self.shapes += 1;
			if self.shapes > MOST_SHAPES {
				self.package.partial = true;
				return Ok(());
			}
			let looks = shape.child(if kind == "grpSp" { "grpSpPr" } else { "spPr" });
			let placed = [looks, Some(shape), placeholder(self.layout.as_ref(), mark).and_then(|s| s.child("spPr")), placeholder(self.master.as_ref(), mark).and_then(|s| s.child("spPr"))];
			let placed = placed.into_iter().find_map(|n| n?.child("xfrm")).placed();
			let title = matches!(mark.and_then(|m| m.plain("type")), Some("title" | "ctrTitle"));
			let place = placed.as_ref().map_or_else(
				|| {
					let page = self.page;
					let (top, tall) = if title { (0.05, 0.2) } else { (0.26, 0.68) };
					Place { x: page.width * 0.06, y: page.height * top, width: page.width * 0.88, height: page.height * tall }
				},
				|p| p.place,
			);
			if kind == "grpSp" {
				let inner = placed.map_or(place, |p| p.inner);
				let across = (place.width / inner.width).clamp(0.01, 100.0);
				let along = (place.height / inner.height).clamp(0.01, 100.0);
				self.board.push(Matrix3x2 { m11: across as f32, m12: 0.0, m21: 0.0, m22: along as f32, m31: (place.x - inner.x * across) as f32, m32: (place.y - inner.y * along) as f32 });
				let drawn = self.tree(shape, links, template, depth + 1);
				self.board.pop();
				drawn?;
				continue;
			}
			let turn = placed.map_or(0.0, |p| p.turn);
			let middle = Vector2 { x: (place.x + place.width / 2.0) as f32, y: (place.y + place.height / 2.0) as f32 };
			self.board.push(Matrix3x2::rotation_around(turn as f32, middle));
			self.board.clip(place);
			let drawn = if kind == "pic" { self.picture(shape, links, place) } else { self.box_with_text(shape, looks, kind, place, title) };
			self.board.unclip();
			self.board.pop();
			drawn?;
		}
		Ok(())
	}

	fn box_with_text(&mut self, shape: &Node, looks: Option<&Node>, kind: &str, place: Place, title: bool) -> windows::core::Result<()> {
		let fill = self.colors.of(looks.and_then(|l| l.child("solidFill")));
		let line = self.colors.of(down(looks, &["ln", "solidFill"]));
		let form = down(looks, &["prstGeom"]).and_then(|g| g.plain("prst")).unwrap_or_default();
		self.board.shape(form, place, fill, line, self.ink)?;
		// 图表和表格只写得出里面的文字。
		self.package.partial |= kind == "graphicFrame";
		self.paragraphs(shape, place, title)
	}

	fn picture(&mut self, shape: &Node, links: &HashMap<String, String>, place: Place) -> windows::core::Result<()> {
		let path = shape.first("blip").and_then(|b| b.attribute("embed")).and_then(|id| links.get(id));
		let edge = self.edge.min((place.width.max(place.height) * 2.0).clamp(64.0, f64::from(LONGEST_EDGE)) as u32);
		let Some(image) = self.package.picture(path.map(String::as_str), edge) else {
			return Ok(());
		};
		let crop = shape.first("srcRect");
		let cut = |side: &str| number(crop, side, 0.0) / 100_000.0;
		let width = place.width / (1.0 - cut("l") - cut("r")).max(0.05);
		let height = place.height / (1.0 - cut("t") - cut("b")).max(0.05);
		self.board.picture(&image, Place { x: place.x - width * cut("l"), y: place.y - height * cut("t"), width, height })
	}

	fn paragraphs(&mut self, shape: &Node, place: Place, title: bool) -> windows::core::Result<()> {
		let looks = shape.first("bodyPr");
		let x = place.x + number(looks, "lIns", 91_440.0) / POINT;
		let mut y = place.y + number(looks, "tIns", 45_720.0) / POINT;
		let width = place.right() - x - number(looks, "rIns", 91_440.0) / POINT;
		if width <= 1.0 {
			return Ok(());
		}
		for paragraph in shape.all("p").into_iter().take(160) {
			let whole = paragraph.child("pPr");
			let style = paragraph.first("rPr").or_else(|| whole?.child("defRPr"));
			let mut text = said(paragraph);
			let size = (number(style, "sz", if title { 3400.0 } else { 1800.0 }) / 100.0).clamp(5.0, 190.0);
			if text.is_empty() {
				y += size;
				continue;
			}
			if y >= place.bottom() {
				self.package.partial = true;
				break;
			}
			if let Some(bullet) = down(whole, &["buChar"]).and_then(|b| b.plain("char")) {
				text = format!("{bullet}  {text}");
			}
			let bold = title || matches!(style.and_then(|s| s.plain("b")), Some("1" | "true"));
			let color = self.colors.of(style.and_then(|s| s.child("solidFill"))).unwrap_or(self.ink);
			let align = match whole.and_then(|p| p.plain("algn")) {
				Some("ctr") => DWRITE_TEXT_ALIGNMENT_CENTER,
				Some("r") => DWRITE_TEXT_ALIGNMENT_TRAILING,
				_ => DWRITE_TEXT_ALIGNMENT_LEADING,
			};
			y += self.board.write(&text, Place { x, y, width, height: place.bottom() - y }, color, size, bold, align)?;
		}
		Ok(())
	}
}

/// 一个形状摆在哪里：占哪一块、里面用的坐标占哪一块、转了多少度。
struct Placed {
	place: Place,
	inner: Place,
	turn: f64,
}

trait ReadPlace {
	fn placed(self) -> Option<Placed>;
}

impl ReadPlace for Option<&Node> {
	fn placed(self) -> Option<Placed> {
		let node = self?;
		let side = |name: &str, field: &str| number(node.child(name), field, 0.0) / POINT;
		let rect = |at: &str, size: &str| Place { x: side(at, "x"), y: side(at, "y"), width: side(size, "cx").max(1.0), height: side(size, "cy").max(1.0) };
		Some(Placed { place: rect("off", "ext"), inner: rect("chOff", "chExt"), turn: number(Some(node), "rot", 0.0) / 60_000.0 })
	}
}

/// 带单位的长度，换算成磅。
fn length(text: Option<&str>, otherwise: f64) -> f64 {
	let Some((value, unit)) = text.and_then(|t| t.split_at_checked(t.len().checked_sub(2)?)) else {
		return otherwise;
	};
	let Ok(value) = value.trim().parse::<f64>() else {
		return otherwise;
	};
	let points = match unit {
		"cm" => value * 72.0 / 2.54,
		"mm" => value * 72.0 / 25.4,
		"in" => value * 72.0,
		"pt" => value,
		"px" => value * 0.75,
		_ => otherwise,
	};
	points.clamp(-4096.0, 4096.0)
}

pub fn open_document(package: &mut Package, ask: &Ask) -> Result<Reply> {
	let root = package.load("content.xml")?;
	let pages = root.all("page");
	let Some(page) = pages.get(ask.page as usize) else {
		return Ok(Reply::info(Status::Unavailable));
	};
	let styles = root.all("style");
	let looks = |node: &Node, name: &str| -> Option<&Node> {
		let style = node.attribute("style-name")?;
		styles.iter().find(|s| s.attribute("name") == Some(style))?.child(name)
	};
	let color = |text: Option<&str>, otherwise: Color| text.and_then(|t| t.strip_prefix('#')).and_then(hex).unwrap_or(otherwise);
	let sheet = if package.has("styles.xml") { Some(package.load("styles.xml")?) } else { None };
	let format = sheet.as_ref().and_then(|s| s.all("page-layout-properties").into_iter().find(|x| x.attribute("print-orientation") == Some("landscape")));
	let width = length(format.and_then(|f| f.attribute("page-width")), 960.0).max(64.0);
	let height = length(format.and_then(|f| f.attribute("page-height")), 540.0).max(64.0);
	let paper = color(looks(page, "drawing-page-properties").and_then(|p| p.attribute("fill-color")), WHITE);
	let ink = if paper.iter().map(|&v| u32::from(v)).sum::<u32>() > 382 { BLACK } else { WHITE };
	let board = Board::new(width, height, ask.edge)?;
	board.shape("rect", Place { x: 0.0, y: 0.0, width, height }, Some(paper), None, ink)?;
	for part in page.children.iter().filter(|n| matches!(n.name.as_str(), "frame" | "custom-shape" | "rect")).take(MOST_SHAPES) {
		let side = |name: &str| length(part.attribute(name), 0.0);
		let place = Place { x: side("x"), y: side("y"), width: side("width").max(1.0), height: side("height").max(1.0) };
		board.clip(place);
		let drawn = (|| {
			if let Some(image) = part.child("image") {
				return package.picture(image.attribute("href"), ask.edge.min(1600)).map_or(Ok(()), |image| board.picture(&image, place));
			}
			let mut y = place.y;
			for paragraph in part.all("p") {
				let text = paragraph.value();
				let style = looks(paragraph.child("span").unwrap_or(paragraph), "text-properties");
				let size = length(style.and_then(|s| s.attribute("font-size")), 18.0).clamp(5.0, 190.0);
				if y >= place.bottom() || !package.append(&text) {
					package.partial = true;
					break;
				}
				let bold = style.and_then(|s| s.attribute("font-weight")) == Some("bold");
				y += board.write(&text, Place { y, height: place.bottom() - y, ..place }, color(style.and_then(|s| s.attribute("color")), ink), size, bold, DWRITE_TEXT_ALIGNMENT_LEADING)?;
			}
			Ok(())
		})();
		board.unclip();
		drawn?;
	}
	Ok(board.finish(package.finish(Kind::Slides), pages.len())?)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn lengths_are_read_with_their_units() {
		assert_eq!(length(Some("2.54cm"), 0.0), 72.0);
		assert_eq!((length(Some("1in"), 0.0), length(Some("12pt"), 0.0), length(Some("8px"), 0.0)), (72.0, 12.0, 6.0));
		assert_eq!((length(Some("很长"), 5.0), length(None, 5.0), length(Some("3xx"), 5.0), length(Some("9999in"), 0.0)), (5.0, 5.0, 5.0, 4096.0));
	}

	#[test]
	fn colors_come_from_the_theme() {
		let colors = Colors([("dk1".to_owned(), [1, 2, 3])].into());
		let node = |text: &str| super::super::xml::parse(text.as_bytes()).unwrap();
		assert_eq!(colors.of(Some(&node("<a:f xmlns:a='x'><a:srgbClr val='0A0B0C'/></a:f>"))), Some([10, 11, 12]));
		assert_eq!(colors.of(Some(&node("<f><schemeClr val='tx1'/></f>"))), Some([1, 2, 3]));
		assert_eq!(colors.of(Some(&node("<f><sysClr val='windowText' lastClr='000000'/></f>"))), Some([0, 0, 0]));
		assert_eq!(colors.of(Some(&node("<f><schemeClr val='没有'/></f>"))), None);
	}
}
