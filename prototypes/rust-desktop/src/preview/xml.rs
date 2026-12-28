//! 把办公文档里的 XML 读成树。不认 DTD 和自定义实体，名称都去掉命名空间的前缀。

/// 最多嵌套多少层，再深的不是正常的文档。
const DEEPEST: usize = 256;

#[derive(Debug, Default)]
pub struct Node {
	/// 去掉前缀的名称，文字节点是空的。
	pub name: String,
	pub attributes: Vec<Attribute>,
	pub children: Vec<Self>,
	/// 只有文字节点才有。
	pub text: String,
}

#[derive(Debug)]
pub struct Attribute {
	pub name: String,
	/// 写着前缀，`r:id` 和 `id` 要分开。
	pub prefixed: bool,
	pub value: String,
}

impl Node {
	/// 去掉前缀以后叫这个名称的属性。
	pub fn attribute(&self, name: &str) -> Option<&str> {
		self.attributes.iter().find(|a| a.name == name).map(|a| a.value.as_str())
	}

	/// 不带前缀的属性。
	pub fn plain(&self, name: &str) -> Option<&str> {
		self.attributes.iter().find(|a| a.name == name && !a.prefixed).map(|a| a.value.as_str())
	}

	/// 第一个叫这个名称的下一级。
	pub fn child(&self, name: &str) -> Option<&Self> {
		self.children.iter().find(|n| n.name == name)
	}

	/// 所有下级里叫这个名称的，按先后次序。
	pub fn all<'a>(&'a self, name: &str) -> Vec<&'a Self> {
		let mut found = Vec::new();
		self.collect(&|n| n.name == name, usize::MAX, &mut found);
		found
	}

	pub fn first(&self, name: &str) -> Option<&Self> {
		self.any(|n| n.name == name)
	}

	/// 所有下级里第一个合要求的。
	pub fn any(&self, wanted: impl Fn(&Self) -> bool) -> Option<&Self> {
		let mut found = Vec::new();
		self.collect(&wanted, 1, &mut found);
		found.pop()
	}

	fn collect<'a>(&'a self, wanted: &impl Fn(&Self) -> bool, most: usize, found: &mut Vec<&'a Self>) {
		for child in &self.children {
			if found.len() < most && !child.name.is_empty() {
				if wanted(child) {
					found.push(child);
				}
				if found.len() < most {
					child.collect(wanted, most, found);
				}
			}
		}
	}

	/// 里面的全部文字。
	pub fn value(&self) -> String {
		let mut out = String::new();
		self.write(&mut out);
		out
	}

	fn write(&self, out: &mut String) {
		out.push_str(&self.text);
		self.children.iter().for_each(|n| n.write(out));
	}
}

/// 读不懂时为空。`Node` 是最外面的那个元素。
pub fn parse(data: &[u8]) -> Option<Node> {
	let owned;
	let source = match data {
		[0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok()?,
		[0xFF, 0xFE, rest @ ..] => {
			owned = String::from_utf16(&rest.as_chunks().0.iter().map(|&b| u16::from_le_bytes(b)).collect::<Vec<_>>()).ok()?;
			&owned
		}
		_ => std::str::from_utf8(data).ok()?,
	};
	let mut rest = source;
	// 最外面垫一个空的，最后把它唯一的下级交出去。
	let mut open = vec![Node::default()];
	while let Some(at) = rest.find('<') {
		let text = &rest[..at];
		if open.len() > 1 && !text.is_empty() {
			push_text(open.last_mut()?, unescape(text)?);
		}
		rest = &rest[at..];
		if let Some(after) = rest.strip_prefix("<!--") {
			rest = &after[after.find("-->")? + 3..];
		} else if let Some(after) = rest.strip_prefix("<![CDATA[") {
			let end = after.find("]]>")?;
			if open.len() > 1 {
				push_text(open.last_mut()?, after[..end].to_owned());
			}
			rest = &after[end + 3..];
		} else if let Some(after) = rest.strip_prefix("<?") {
			rest = &after[after.find("?>")? + 2..];
		} else if let Some(after) = rest.strip_prefix("</") {
			let end = after.find('>')?;
			let done = open.pop()?;
			if after[..end].trim_end().rsplit(':').next() != Some(done.name.as_str()) || done.name.is_empty() {
				return None;
			}
			open.last_mut()?.children.push(done);
			rest = &after[end + 1..];
		} else if rest.starts_with("<!") {
			// DTD 能定义实体，一层套一层就会撑爆内存。
			return None;
		} else {
			let (node, closed, after) = element(&rest[1..])?;
			rest = after;
			if closed {
				open.last_mut()?.children.push(node);
			} else if open.len() < DEEPEST {
				open.push(node);
			} else {
				return None;
			}
		}
	}
	let mut root = open.pop().filter(|_| open.is_empty())?;
	(root.children.len() == 1).then(|| root.children.pop())?
}

fn push_text(node: &mut Node, text: String) {
	match node.children.last_mut().filter(|n| n.name.is_empty()) {
		Some(last) => last.text.push_str(&text),
		None => node.children.push(Node { text, ..Default::default() }),
	}
}

/// 读一个开始标签，返回它、是不是自己就结束了，和后面的。
fn element(source: &str) -> Option<(Node, bool, &str)> {
	let end = source.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
	let name = source[..end].rsplit(':').next()?.to_owned();
	if name.is_empty() {
		return None;
	}
	let mut node = Node { name, ..Default::default() };
	let mut rest = &source[end..];
	loop {
		rest = rest.trim_start();
		if let Some(after) = rest.strip_prefix('>') {
			return Some((node, false, after));
		}
		if let Some(after) = rest.strip_prefix("/>") {
			return Some((node, true, after));
		}
		let (name, after) = rest.split_once('=')?;
		let after = after.trim_start();
		let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
		let (value, after) = after[1..].split_once(quote)?;
		let name = name.trim_end();
		let (prefix, local) = name.rsplit_once(':').unwrap_or(("", name));
		node.attributes.push(Attribute { name: local.to_owned(), prefixed: !prefix.is_empty(), value: unescape(value)? });
		rest = after;
	}
}

fn unescape(text: &str) -> Option<String> {
	if !text.contains('&') {
		return Some(text.to_owned());
	}
	let mut out = String::with_capacity(text.len());
	let mut rest = text;
	while let Some((before, after)) = rest.split_once('&') {
		out.push_str(before);
		let (name, after) = after.split_once(';')?;
		out.push(match name {
			"lt" => '<',
			"gt" => '>',
			"amp" => '&',
			"quot" => '"',
			"apos" => '\'',
			_ => {
				let number = name.strip_prefix('#')?;
				let code = number.strip_prefix('x').map_or_else(|| number.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
				char::from_u32(code)?
			}
		});
		rest = after;
	}
	out.push_str(rest);
	Some(out)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_document_becomes_a_tree() {
		let root = parse("\u{FEFF}<?xml version=\"1.0\"?><!-- 说明 --><w:doc xmlns:w='x'><w:p r:id=\"r1\" id='2'><w:t>甲&amp;&#x4E59;</w:t><w:t/><![CDATA[<丙>]]></w:p></w:doc>".as_bytes()).unwrap();
		assert_eq!(root.name, "doc");
		let p = root.child("p").unwrap();
		assert_eq!((p.attribute("id"), p.plain("id")), (Some("r1"), Some("2")));
		assert_eq!((p.value().as_str(), root.all("t").len()), ("甲&乙<丙>", 2));
		assert!(root.first("t").is_some_and(|t| t.value() == "甲&乙") && root.first("没有").is_none());
	}

	#[test]
	fn hostile_documents_are_refused() {
		assert!(parse(b"<!DOCTYPE a [<!ENTITY b 'c'>]><a>&b;</a>").is_none());
		assert!(parse(b"<a>&b;</a>").is_none());
		assert!(parse(b"<a><b></a></b>").is_none());
		assert!(parse(b"<a>").is_none() && parse(b"").is_none() && parse(b"<a/><b/>").is_none());
		assert!(parse("<a>".repeat(1000).as_bytes()).is_none());
	}
}
