//! ZIP 压缩包的清单，和 Word、Excel、PowerPoint、OpenDocument 的内容。只读包里的部件，不打开外部链接。
//! 规则与 WPF 版 `PreviewArchive.cs` 和 `PreviewArchive.Documents.cs` 一致。

use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Result};

use super::xml::{self, Node};
use super::zip::Zip;
use super::{Ask, Entry, Figure, Kind, LONGEST_EDGE, LONGEST_NAME, MOST_ROWS, MOST_TEXT, Reply, Status, decode, picture, slides};

/// 全部 XML 解开以后最多多少字节，图片最多多少字节。
const MOST_XML: usize = 8 << 20;
const MOST_PICTURES: usize = 24 << 20;
/// 表格最多多少行、多少列。
const MOST_LINES: usize = 300;
const MOST_COLUMNS: usize = 64;
/// 文档里的插图排成一列，每张最宽这么多。
const FIGURE_WIDTH: u32 = 800;

pub struct Package {
	zip: Zip<File>,
	left: usize,
	left_pictures: usize,
	pub partial: bool,
	text: String,
	/// 还能放多少个字。
	room: usize,
}

impl Package {
	pub fn read(file: &File, length: u64, extension: &str, ask: &Ask) -> Result<Reply> {
		let Some(zip) = Zip::open(file.try_clone()?, length)? else {
			return Ok(Reply::info(Status::TooLarge));
		};
		let mut package = Self { zip, left: MOST_XML, left_pictures: MOST_PICTURES, partial: false, text: String::new(), room: MOST_TEXT };
		let reply = match extension {
			"docx" | "docm" => package.document(false),
			"odt" => package.document(true),
			"xlsx" | "xlsm" => package.spreadsheet(ask.page),
			"ods" => package.open_sheets(ask.page),
			"pptx" | "pptm" => slides::power_point(&mut package, ask),
			"odp" => slides::open_document(&mut package, ask),
			_ => Ok(package.list()),
		};
		match reply {
			Err(error) if error.kind() == ErrorKind::FileTooLarge => Ok(Reply::info(Status::TooLarge)),
			reply => reply,
		}
	}

	fn list(&mut self) -> Reply {
		let (mut entries, mut left, mut partial) = (Vec::new(), 28_500usize, false);
		for part in &self.zip.parts {
			let units = part.name.encode_utf16().count();
			if entries.len() == MOST_ROWS || units > left {
				partial = true;
				break;
			}
			left -= units;
			let mut name = part.name.replace(['\r', '\n'], " ");
			if units > LONGEST_NAME {
				name = name.chars().take(LONGEST_NAME / 2).chain(['…']).collect();
				partial = true;
			}
			entries.push(Entry { name, folder: part.folder(), size: Some(u64::from(part.size)) });
		}
		Reply::entries(Kind::Archive, entries).partly(partial)
	}

	pub fn has(&self, name: &str) -> bool {
		self.zip.find(name).is_some()
	}

	/// 读一个 XML 部件，全部加起来不能超过预算。
	pub fn load(&mut self, name: &str) -> Result<Node> {
		let size = self.zip.find(name).ok_or(ErrorKind::InvalidData)?.size as usize;
		self.left = self.left.checked_sub(size).ok_or(ErrorKind::FileTooLarge)?;
		xml::parse(&self.zip.read(name, size)?).ok_or_else(|| ErrorKind::InvalidData.into())
	}

	/// 加一行，放不下时为假。
	pub fn append(&mut self, line: &str) -> bool {
		let count = line.chars().count();
		if count >= self.room {
			self.text.extend(line.chars().take(self.room));
			(self.room, self.partial) = (0, true);
			return false;
		}
		self.room -= count + 1;
		self.text.push_str(line);
		self.text.push('\n');
		true
	}

	pub fn finish(&self, kind: Kind) -> Reply {
		decode::words(kind, &self.text, self.partial)
	}

	pub fn written(&self) -> &str {
		&self.text
	}

	/// 一个部件引用的包里别的部件，编号对应路径。外部的一律不要。
	pub fn links(&mut self, path: &str) -> Result<HashMap<String, String>> {
		let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
		let name = format!("{folder}/_rels/{file}.rels");
		if !self.has(&name) {
			return Ok(HashMap::new());
		}
		let mut links = HashMap::new();
		for link in self.load(&name)?.all("Relationship") {
			let (Some(id), Some(target)) = (link.plain("Id"), link.plain("Target")) else {
				continue;
			};
			if link.plain("TargetMode") == Some("External") || target.contains([':', '\\']) {
				continue;
			}
			let whole = target.strip_prefix('/').map_or_else(|| format!("{folder}/{target}"), str::to_owned);
			let mut steps: Vec<&str> = Vec::new();
			for step in whole.split('/') {
				match step {
					"" | "." => {}
					".." if !steps.is_empty() => {
						steps.pop();
					}
					step => steps.push(step),
				}
			}
			if steps.len() > 1 && matches!(steps[0], "ppt" | "word" | "xl") {
				links.insert(id.to_owned(), steps.join("/"));
			}
		}
		Ok(links)
	}

	/// 主部件里按次序列出的各个部件和它们的名称，隐藏的不要。
	pub fn parts(&mut self, main: &str, element: &str, folder: &str) -> Result<Vec<(String, String)>> {
		let links = self.links(main)?;
		let mut parts = Vec::new();
		for part in self.load(main)?.all(element) {
			let hidden = matches!(part.plain("state"), Some("hidden" | "veryHidden"));
			let id = part.attributes.iter().find(|a| a.name == "id" && a.prefixed).map(|a| a.value.as_str());
			let path = id.and_then(|id| links.get(id)).filter(|p| p.starts_with(folder) && p.ends_with(".xml") && !p.contains(".."));
			match path {
				Some(path) if !hidden => parts.push((path.clone(), part.plain("name").unwrap_or_default().to_owned())),
				_ => self.partial = true,
			}
		}
		Ok(parts)
	}

	/// 读一张图片，缩到最长的边不超过 `edge`。读不了的不算出错，只是内容不全。
	pub fn picture(&mut self, path: Option<&str>, edge: u32) -> Option<picture::Bitmap> {
		let found = path.filter(|p| ["ppt/media/", "word/media/", "Pictures/"].iter().any(|f| p.starts_with(f)) && !p.contains("..") && matches!(super::extension(p).as_str(), "jpg" | "jpeg" | "png" | "bmp" | "gif"));
		let bitmap = found.and_then(|path| {
			let size = self.zip.find(path)?.size as usize;
			self.left_pictures = self.left_pictures.checked_sub(size)?;
			picture::shrunk(&self.zip.read(path, size).ok()?, edge).ok()
		});
		self.partial |= bitmap.is_none();
		bitmap
	}

	/// 段落、标题的级别和表格的每一行，写成 Markdown 的样子，窗口按同一套办法排。插图单独给，记着在第几行。
	fn document(&mut self, open: bool) -> Result<Reply> {
		let main = if open { "content.xml" } else { "word/document.xml" };
		let root = self.load(main)?;
		let links = if open { HashMap::new() } else { self.links(main)? };
		let (mut figures, mut pixels, mut height, mut line) = (Vec::new(), Vec::new(), 0, 0);
		let body = root.first(if open { "text" } else { "body" }).unwrap_or(&root);
		'blocks: for block in &body.children {
			if self.room == 0 {
				self.partial = true;
				break;
			}
			if matches!(block.name.as_str(), "tbl" | "table") {
				for row in block.all(if open { "table-row" } else { "tr" }) {
					let cells = row.children.iter().filter(|c| matches!(c.name.as_str(), "tc" | "table-cell" | "covered-table-cell"));
					let values: Vec<String> = cells.take(12).map(|c| if open { c.value() } else { said(c) }.replace('|', "｜").replace(['\r', '\n'], " ")).collect();
					if !self.append(&format!("|{}|", values.join("|"))) {
						break 'blocks;
					}
					line += 1;
				}
				self.append("");
				line += 1;
				continue;
			}
			if !matches!(block.name.as_str(), "p" | "h") {
				continue;
			}
			let level = level(block, open);
			let text = if open { block.value() } else { said(block) };
			let text = text.replace(['\r', '\n'], " ");
			if !text.trim().is_empty() {
				let mark = if level > 0 { format!("{} ", "#".repeat(level)) } else { String::new() };
				if !self.append(&format!("{mark}{}", text.trim())) {
					break;
				}
				line += 1;
			}
			for figure in block.all(if open { "image" } else { "blip" }) {
				if figures.len() == 10 || height >= LONGEST_EDGE - 50 {
					self.partial = true;
					break;
				}
				let path = if open { figure.attribute("href").map(str::to_owned) } else { figure.attribute("embed").and_then(|id| links.get(id).cloned()) };
				let Some(image) = self.picture(path.as_deref(), FIGURE_WIDTH.min(LONGEST_EDGE - height)) else {
					continue;
				};
				for row in image.pixels.chunks_exact(image.width as usize * 4) {
					pixels.extend_from_slice(row);
					pixels.resize(pixels.len().next_multiple_of(FIGURE_WIDTH as usize * 4), 0);
				}
				figures.push(Figure { line, y: height, width: image.width, height: image.height });
				(height, line) = (height + image.height, line + 1);
				self.append("");
			}
		}
		let reply = self.finish(Kind::Document);
		Ok(if figures.is_empty() { reply } else { Reply { figures, width: FIGURE_WIDTH, height, data: pixels, ..reply } })
	}

	fn spreadsheet(&mut self, page: u32) -> Result<Reply> {
		let mut sheets = self.parts("xl/workbook.xml", "sheet", "xl/worksheets/")?;
		self.partial |= sheets.len() > 128;
		sheets.truncate(128);
		let Some((path, _)) = sheets.get(page as usize).cloned() else {
			return Ok(Reply::info(Status::Unavailable));
		};
		let shared: Vec<String> = if self.has("xl/sharedStrings.xml") { self.load("xl/sharedStrings.xml")?.all("si").into_iter().map(said).collect() } else { Vec::new() };
		let sheet = self.load(&path)?;
		let mut rows = 0;
		for row in sheet.all("row") {
			if matches!(row.plain("hidden"), Some("1" | "true")) {
				self.partial = true;
				continue;
			}
			rows += 1;
			if rows > MOST_LINES {
				self.partial = true;
				break;
			}
			let line = self.cells(row, &shared);
			if !self.append(&line) {
				break;
			}
		}
		let names = sheets.into_iter().map(|(_, name)| name.chars().take(64).collect()).collect::<Vec<_>>();
		Ok(Reply { pages: names.len() as u32, sheets: names, ..self.finish(Kind::Spreadsheet) })
	}

	/// 一行的各个格子，用制表符隔开。空着的格子不写在文件里，照格子的编号补上。
	fn cells(&mut self, row: &Node, shared: &[String]) -> String {
		let (mut line, mut previous) = (String::new(), 0);
		for cell in row.children.iter().filter(|c| c.name == "c") {
			let letters = cell.plain("r").unwrap_or_default().bytes().take_while(u8::is_ascii_uppercase);
			let column = letters.fold(0, |c, b| (c * 26 + usize::from(b - b'A') + 1).min(16_384));
			let column = if column == 0 { previous + 1 } else { column };
			if column > MOST_COLUMNS || line.len() >= 4096 {
				self.partial = true;
				break;
			}
			line.push_str(&"\t".repeat(column.saturating_sub(previous.max(1))));
			previous = column;
			let value = cell.first("v").map(Node::value).unwrap_or_default();
			let value = match cell.plain("t") {
				Some("s") => value.trim().parse::<usize>().ok().and_then(|i| shared.get(i)).unwrap_or(&value).clone(),
				Some("inlineStr") => said(cell),
				_ => value,
			};
			line.push_str(&value.replace(['\t', '\r', '\n'], " "));
		}
		line
	}

	fn open_sheets(&mut self, page: u32) -> Result<Reply> {
		let root = self.load("content.xml")?;
		let sheets: Vec<&Node> = root.all("table").into_iter().filter(|t| t.attribute("display") != Some("false")).take(128).collect();
		let Some(sheet) = sheets.get(page as usize) else {
			return Ok(Reply::info(Status::Unavailable));
		};
		let mut rows = 0;
		for row in sheet.all("table-row") {
			if matches!(row.attribute("visibility"), Some("collapse" | "filter")) {
				continue;
			}
			let mut values: Vec<String> = Vec::new();
			for cell in row.children.iter().filter(|c| matches!(c.name.as_str(), "table-cell" | "covered-table-cell")) {
				let value = cell.all("p").iter().map(|p| p.value()).collect::<Vec<_>>().join(" ").replace(['\t', '\r', '\n'], " ");
				let count = count(cell, "number-columns-repeated", MOST_COLUMNS);
				self.partial |= values.len() + count > MOST_COLUMNS && !value.is_empty();
				values.extend(std::iter::repeat_n(value, count.min(MOST_COLUMNS - values.len())));
			}
			let line = values.join("\t");
			if line.trim_end().is_empty() {
				continue;
			}
			rows += 1;
			if rows > MOST_LINES || !self.append(line.trim_end()) {
				self.partial = true;
				break;
			}
		}
		let names = sheets.iter().enumerate().map(|(i, s)| s.attribute("name").map_or_else(|| (i + 1).to_string(), |n| n.chars().take(64).collect())).collect();
		Ok(Reply { pages: sheets.len() as u32, sheets: names, ..self.finish(Kind::Spreadsheet) })
	}
}

/// 文字部件里的全部文字。
pub fn said(node: &Node) -> String {
	node.all("t").iter().map(|t| t.value()).collect()
}

fn count(node: &Node, name: &str, most: usize) -> usize {
	node.attribute(name).and_then(|v| v.parse::<usize>().ok()).map_or(1, |v| v.clamp(1, most))
}

/// 标题是第几级，0 是正文。文件的大标题算第一级，各级标题从第二级开始。
fn level(block: &Node, open: bool) -> usize {
	let style = if open { block.attribute("style-name") } else { block.first("pStyle").and_then(|s| s.attribute("val")) }.unwrap_or_default();
	if style == "Title" {
		return 1;
	}
	if block.name == "h" {
		return count(block, "outline-level", 5) + 1;
	}
	let number = style.get(..7).filter(|s| s.eq_ignore_ascii_case("heading")).and_then(|_| style[7..].trim().parse::<usize>().ok());
	number.map_or(0, |n| n.min(5) + 1)
}
