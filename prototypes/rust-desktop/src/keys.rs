//! 按键对应什么命令、方向键和字母键选中哪一个。桌面和分区共用，与 WPF 版 `Core/DesktopMouseWatcher.cs`、`Services/DesktopTakeover.cs` 一致。

use windows::Win32::UI::Input::KeyboardAndMouse::{
	VK_APPS, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F2, VK_F5, VK_F10, VK_HOME, VK_LEFT, VK_NEXT, VK_NUMPAD0, VK_NUMPAD9, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};

use crate::model::Point;
use crate::text;

/// 按着哪些修饰键。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
	pub control: bool,
	pub shift: bool,
	pub alt: bool,
}

impl Mods {
	/// 多选：在原来选中的上面增减。
	pub const fn adds(self) -> bool {
		self.control || self.shift
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
	Left,
	Up,
	Right,
	Down,
	Home,
	End,
	PageUp,
	PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
	Open,
	Properties,
	Preview,
	Delete,
	/// 不经过回收站。
	Erase,
	Rename,
	SelectAll,
	Copy,
	Cut,
	Paste,
	Undo,
	Redo,
	Menu,
	Go(Toward),
	Refresh,
	Escape,
	/// 回到上一级文件夹。
	Parent,
	Filter,
}

impl Key {
	/// 资源管理器的桌面在前台时要拦下来。不拦的话会作用到藏起来的图标上，或者没有反应。
	pub const fn caught(self) -> bool {
		!matches!(self, Self::Refresh | Self::Escape | Self::Parent | Self::Filter | Self::Go(Toward::PageUp | Toward::PageDown))
	}
}

/// 按住不放时只算一次的物理键：打开、属性、预览和菜单。按着 Alt+回车先松开 Alt，剩下的回车也不能变成打开。
pub fn is_once(code: u16) -> bool {
	[VK_RETURN, VK_SPACE, VK_APPS, VK_F10].iter().any(|k| k.0 == code)
}

/// 按下 `code` 是哪个命令，空的由别人处理。
pub fn command(code: u16, mods: Mods) -> Option<Key> {
	let Mods { control, shift, alt } = mods;
	let plain = !control && !alt;
	let go = |toward| plain.then_some(Key::Go(toward));
	let with_control = |key| (control && !alt).then_some(key);
	Some(match code {
		c if c == VK_SPACE.0 && plain && !shift => Key::Preview,
		c if c == VK_DELETE.0 => {
			if shift {
				Key::Erase
			} else {
				Key::Delete
			}
		}
		c if c == VK_RETURN.0 => {
			if alt {
				Key::Properties
			} else {
				Key::Open
			}
		}
		c if c == VK_F2.0 && plain => Key::Rename,
		c if c == VK_F5.0 => Key::Refresh,
		c if c == VK_ESCAPE.0 => Key::Escape,
		c if c == VK_BACK.0 => Key::Parent,
		c if c == VK_LEFT.0 && alt => Key::Parent,
		c if c == VK_APPS.0 || (c == VK_F10.0 && shift) => Key::Menu,
		c if c == VK_LEFT.0 => return go(Toward::Left),
		c if c == VK_UP.0 => return go(Toward::Up),
		c if c == VK_RIGHT.0 => return go(Toward::Right),
		c if c == VK_DOWN.0 => return go(Toward::Down),
		c if c == VK_HOME.0 => return go(Toward::Home),
		c if c == VK_END.0 => return go(Toward::End),
		c if c == VK_PRIOR.0 => return go(Toward::PageUp),
		c if c == VK_NEXT.0 => return go(Toward::PageDown),
		// 资源管理器里 Ctrl+D 也是删除。
		0x44 => return with_control(Key::Delete),
		0x41 => return with_control(Key::SelectAll),
		0x43 => return with_control(Key::Copy),
		0x46 => return with_control(Key::Filter),
		0x56 => return with_control(Key::Paste),
		0x58 => return with_control(Key::Cut),
		0x59 => return with_control(Key::Redo),
		0x5A => return with_control(Key::Undo),
		_ => return None,
	})
}

/// 不带 Ctrl、Alt 的字母和数字，含小键盘。
pub fn letter(code: u16, mods: Mods) -> Option<char> {
	let pad = VK_NUMPAD0.0..=VK_NUMPAD9.0;
	if mods.control || mods.alt {
		return None;
	}
	match code {
		0x30..=0x39 | 0x41..=0x5A => char::from_u32(u32::from(code)),
		c if pad.contains(&c) => char::from_digit(u32::from(c - VK_NUMPAD0.0), 10),
		_ => None,
	}
}

/// 从第 `from` 个往一个方向走是哪一个。`cells` 是各格的左上角，`page` 是翻一页走多远。
///
/// 上下只在同一列里找；左右先找同一行，没有时找那个方向上最近的。
pub fn neighbor(cells: &[Point], from: usize, toward: Toward, spacing: Point, page: i32) -> Option<usize> {
	let start = *cells.get(from)?;
	let offsets = || cells.iter().enumerate().filter(|&(i, _)| i != from).map(|(i, c)| (i, i64::from(c.x - start.x), i64::from(c.y - start.y)));
	let same_column = |dx: i64| dx.abs() < i64::from(spacing.x / 2);
	let column = |sign: i64| offsets().filter(move |&(_, dx, dy)| dy.signum() == sign && same_column(dx));
	let row = |sign: i64| {
		let score = |dx: i64, dy: i64| if dy.abs() < i64::from(spacing.y / 2) { dx.abs() } else { 1_000_000 + dx * dx + dy * dy };
		offsets().filter(|&(_, dx, _)| dx.signum() == sign).min_by_key(|&(_, dx, dy)| score(dx, dy)).map(|(i, ..)| i)
	};
	// 翻页走到最接近一页的那个，一样近时取近的，不到一页就走到头。
	let paged = |sign: i64| column(sign).min_by_key(|&(_, _, dy)| ((dy.abs() - i64::from(page)).abs(), dy.abs())).map(|(i, ..)| i);
	let next = |sign: i64| column(sign).min_by_key(|&(_, _, dy)| dy.abs()).map(|(i, ..)| i);
	match toward {
		Toward::Home => Some(0),
		Toward::End => Some(cells.len() - 1),
		Toward::Up => next(-1),
		Toward::Down => next(1),
		Toward::PageUp => paged(-1),
		Toward::PageDown => paged(1),
		Toward::Left => row(-1),
		Toward::Right => row(1),
	}
}

/// 打字找图标：停下超过一秒就重新开始。
#[derive(Default)]
pub struct Typing {
	typed: String,
	at: f64,
}

impl Typing {
	const PAUSE: f64 = 1.0;

	/// 又打了一个字，该选中第几个。
	///
	/// 连着按同一个字母依次往下跳；打出一串时按整个开头找，从现在这个找起。
	pub fn add(&mut self, letter: char, at: f64, names: &[&str], current: Option<usize>) -> Option<usize> {
		if at - self.at > Self::PAUSE {
			self.typed.clear();
		}
		self.at = at;
		self.typed.push(letter);
		let typed = text::fold(&self.typed);
		let first = typed.chars().next()?;
		let repeated = typed.chars().all(|c| c == first);
		let head = if repeated { first.to_string() } else { typed };
		let start = current.map_or(0, |c| c + usize::from(repeated));
		(0..names.len()).map(|i| (start + i) % names.len()).find(|&i| text::fold(names[i]).starts_with(&head))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const NONE: Mods = Mods { control: false, shift: false, alt: false };
	const CONTROL: Mods = Mods { control: true, ..NONE };
	const SHIFT: Mods = Mods { shift: true, ..NONE };
	const ALT: Mods = Mods { alt: true, ..NONE };

	#[test]
	fn keys_map_to_commands() {
		assert_eq!(command(VK_DELETE.0, NONE), Some(Key::Delete));
		assert_eq!(command(VK_DELETE.0, SHIFT), Some(Key::Erase));
		assert_eq!(command(VK_RETURN.0, ALT), Some(Key::Properties));
		assert_eq!(command(VK_LEFT.0, ALT), Some(Key::Parent));
		assert_eq!(command(VK_LEFT.0, SHIFT), Some(Key::Go(Toward::Left)));
		assert_eq!(command(VK_LEFT.0, CONTROL), None);
		assert_eq!(command(0x41, CONTROL), Some(Key::SelectAll));
		assert_eq!(command(0x41, NONE), None);
		assert_eq!(command(VK_F10.0, NONE), None);
		// Ctrl+Alt 是输入特殊字符用的。
		assert_eq!(command(0x56, Mods { alt: true, ..CONTROL }), None);
		assert!(!Key::Refresh.caught() && Key::Paste.caught());
	}

	#[test]
	fn letters_come_without_modifiers() {
		assert_eq!(letter(0x41, SHIFT), Some('A'));
		assert_eq!(letter(VK_NUMPAD0.0 + 7, NONE), Some('7'));
		assert_eq!(letter(0x41, CONTROL), None);
		assert_eq!(letter(VK_SPACE.0, NONE), None);
	}

	/// 三行三列，中间一列第二行空着。
	const CELLS: [Point; 8] = [
		Point { x: 0, y: 0 }, Point { x: 0, y: 100 }, Point { x: 0, y: 200 }, Point { x: 80, y: 0 }, Point { x: 80, y: 200 }, Point { x: 160, y: 0 }, Point { x: 160, y: 100 }, Point { x: 160, y: 200 },
	];

	fn walk(from: usize, toward: Toward) -> Option<usize> {
		neighbor(&CELLS, from, toward, Point { x: 80, y: 100 }, 150)
	}

	#[test]
	fn arrows_follow_the_grid() {
		assert_eq!(walk(0, Toward::Down), Some(1));
		assert_eq!(walk(3, Toward::Down), Some(4));
		assert_eq!(walk(0, Toward::Up), None);
		// 同一行里隔着空格也优先。
		assert_eq!(walk(1, Toward::Right), Some(6));
		assert_eq!(walk(6, Toward::Left), Some(1));
		assert_eq!(walk(7, Toward::Right), None);
		assert_eq!(walk(4, Toward::Home), Some(0));
		assert_eq!(walk(0, Toward::End), Some(7));
	}

	#[test]
	fn sideways_goes_to_the_nearest_when_the_row_ends() {
		let cells = [Point { x: 0, y: 0 }, Point { x: 0, y: 100 }, Point { x: 80, y: 0 }];
		assert_eq!(neighbor(&cells, 1, Toward::Right, Point { x: 80, y: 100 }, 0), Some(2));
	}

	#[test]
	fn pages_stop_at_the_ends() {
		assert_eq!(walk(0, Toward::PageDown), Some(1));
		assert_eq!(neighbor(&CELLS, 0, Toward::PageDown, Point { x: 80, y: 100 }, 900), Some(2));
		assert_eq!(walk(2, Toward::PageUp), Some(1));
	}

	#[test]
	fn typing_finds_names() {
		let names = ["Alpha", "beta", "Bravo", "bride", "文档"];
		let mut typing = Typing::default();
		assert_eq!(typing.add('b', 1.0, &names, None), Some(1));
		// 连着按同一个字母往下跳，到头再从前面找起。
		assert_eq!(typing.add('B', 1.2, &names, Some(1)), Some(2));
		assert_eq!(typing.add('b', 1.4, &names, Some(3)), Some(1));
		// 停一会儿重新开始，打出一串时从现在这个找起。
		assert_eq!(typing.add('b', 3.0, &names, Some(1)), Some(2));
		assert_eq!(typing.add('r', 3.2, &names, Some(2)), Some(2));
		assert_eq!(typing.add('i', 3.4, &names, Some(2)), Some(3));
		assert_eq!(typing.add('z', 3.6, &names, Some(3)), None);
		assert_eq!(typing.add('a', 9.0, &[], None), None);
	}
}
