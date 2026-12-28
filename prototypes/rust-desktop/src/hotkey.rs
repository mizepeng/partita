//! 全局快捷键：修饰键加一个按键，在设置里存成「Ctrl+Alt+Space」这样的文字。写法与 WPF 版 `Core/Hotkey.cs` 相同，两边的配置可以互换。

use std::fmt;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey};
use windows::core::Result;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hotkey {
	pub control: bool,
	pub alt: bool,
	pub shift: bool,
	pub win: bool,
	/// 虚拟键码。
	pub key: u16,
}

/// 除了字母、数字、`F1`～`F24` 和小键盘以外的按键。同一个键有几种写法时第一种用来显示。
const NAMES: &[(&str, u16)] = &[
	("Cancel", 3),
	("Back", 8),
	("Tab", 9),
	("Clear", 12),
	("Return", 13),
	("Enter", 13),
	("Pause", 19),
	("Capital", 20),
	("CapsLock", 20),
	("Escape", 27),
	("Space", 32),
	("PageUp", 33),
	("Prior", 33),
	("Next", 34),
	("PageDown", 34),
	("End", 35),
	("Home", 36),
	("Left", 37),
	("Up", 38),
	("Right", 39),
	("Down", 40),
	("Select", 41),
	("Print", 42),
	("Execute", 43),
	("Snapshot", 44),
	("PrintScreen", 44),
	("Insert", 45),
	("Delete", 46),
	("Help", 47),
	("Apps", 93),
	("Sleep", 95),
	("Multiply", 106),
	("Add", 107),
	("Separator", 108),
	("Subtract", 109),
	("Decimal", 110),
	("Divide", 111),
	("NumLock", 144),
	("Scroll", 145),
	("BrowserBack", 166),
	("BrowserForward", 167),
	("BrowserRefresh", 168),
	("BrowserStop", 169),
	("BrowserSearch", 170),
	("BrowserFavorites", 171),
	("BrowserHome", 172),
	("VolumeMute", 173),
	("VolumeDown", 174),
	("VolumeUp", 175),
	("MediaNextTrack", 176),
	("MediaPreviousTrack", 177),
	("MediaStop", 178),
	("MediaPlayPause", 179),
	("LaunchMail", 180),
	("SelectMedia", 181),
	("LaunchApplication1", 182),
	("LaunchApplication2", 183),
	("Oem1", 186),
	("OemSemicolon", 186),
	("OemPlus", 187),
	("OemComma", 188),
	("OemMinus", 189),
	("OemPeriod", 190),
	("OemQuestion", 191),
	("Oem2", 191),
	("Oem3", 192),
	("OemTilde", 192),
	("OemOpenBrackets", 219),
	("Oem4", 219),
	("Oem5", 220),
	("OemPipe", 220),
	("Oem6", 221),
	("OemCloseBrackets", 221),
	("OemQuotes", 222),
	("Oem7", 222),
	("Oem8", 223),
	("OemBackslash", 226),
	("Oem102", 226),
];

const fn is_modifier(key: u16) -> bool {
	matches!(key, 0 | 16..=18 | 91 | 92 | 160..=165)
}

fn name(key: u16) -> Option<String> {
	Some(match key {
		48..=57 | 65..=90 => char::from(key as u8).to_string(),
		96..=105 => format!("NumPad{}", key - 96),
		112..=135 => format!("F{}", key - 111),
		_ => NAMES.iter().find(|n| n.1 == key)?.0.to_owned(),
	})
}

fn code(text: &str) -> Option<u16> {
	if let [one] = text.as_bytes()
		&& one.is_ascii_alphanumeric()
	{
		return Some(one.to_ascii_uppercase().into());
	}
	let numbered = |prefix: &str, count: u16, first: u16| {
		let (head, tail) = text.split_at_checked(prefix.len())?;
		let number: u16 = head.eq_ignore_ascii_case(prefix).then(|| tail.parse().ok())??;
		(number < count).then_some(first + number)
	};
	// WPF 里主键盘的数字叫 D0～D9。
	let special = numbered("NumPad", 10, 96).or_else(|| numbered("F", 25, 111).filter(|&k| k > 111)).or_else(|| numbered("D", 10, 48));
	special.or_else(|| NAMES.iter().find(|n| n.0.eq_ignore_ascii_case(text)).map(|n| n.1))
}

impl Hotkey {
	/// 为空或者写错时没有。
	pub fn parse(text: &str) -> Option<Self> {
		let mut all = Self::default();
		for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
			match part.to_ascii_lowercase().as_str() {
				"ctrl" => all.control = true,
				"alt" => all.alt = true,
				"shift" => all.shift = true,
				"win" => all.win = true,
				_ => all.key = code(part).unwrap_or(0),
			}
		}
		all.is_valid().then_some(all)
	}

	/// 至少带 Ctrl、Alt、Win 中的一个，`F1`～`F24` 单独也行，否则平时打字的按键会被抢走。
	pub fn is_valid(self) -> bool {
		!is_modifier(self.key) && name(self.key).is_some() && (self.control || self.alt || self.win || matches!(self.key, 112..=135))
	}

	const fn modifiers(self) -> HOT_KEY_MODIFIERS {
		let mut all = MOD_NOREPEAT.0;
		if self.control {
			all |= MOD_CONTROL.0;
		}
		if self.alt {
			all |= MOD_ALT.0;
		}
		if self.shift {
			all |= MOD_SHIFT.0;
		}
		if self.win {
			all |= MOD_WIN.0;
		}
		HOT_KEY_MODIFIERS(all)
	}

	/// 按下以后 `window` 收到编号是 `id` 的 `WM_HOTKEY`。已经被别的程序占用时出错。
	pub fn register(self, window: HWND, id: i32) -> Result<()> {
		unsafe { RegisterHotKey(Some(window), id, self.modifiers(), self.key.into()) }
	}
}

pub fn unregister(window: HWND, id: i32) {
	let _ = unsafe { UnregisterHotKey(Some(window), id) };
}

impl fmt::Display for Hotkey {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		for (on, text) in [(self.control, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+"), (self.win, "Win+")] {
			if on {
				f.write_str(text)?;
			}
		}
		f.write_str(&name(self.key).unwrap_or_default())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn shown(text: &str) -> Option<String> {
		Hotkey::parse(text).map(|h| h.to_string())
	}

	#[test]
	fn text_survives_a_round_trip() {
		for text in ["Ctrl+Alt+Space", "Alt+A", "Ctrl+0", "Win+Shift+F24", "F1", "Ctrl+NumPad9", "Ctrl+OemQuestion", "Ctrl+Alt+Shift+Win+PageUp"] {
			let wanted = if text == "Win+Shift+F24" { "Shift+Win+F24" } else { text };
			assert_eq!(shown(text).as_deref(), Some(wanted), "{text}");
		}
	}

	#[test]
	fn spelling_is_forgiving() {
		assert_eq!(shown(" alt + ctrl + space ").as_deref(), Some("Ctrl+Alt+Space"));
		assert_eq!(shown("ctrl+d5").as_deref(), Some("Ctrl+5"));
		assert_eq!(shown("ctrl+pagedown").as_deref(), Some("Ctrl+Next"));
	}

	#[test]
	fn keys_used_for_typing_are_refused() {
		for text in ["", "  ", "A", "Shift+A", "Ctrl", "Ctrl+Alt", "Ctrl+LeftShift", "Ctrl+没有", "F0", "F25", "Ctrl+NumPad10", "Ctrl+D"] {
			assert_eq!(shown(text).is_some(), text == "Ctrl+D", "{text}");
		}
	}
}
