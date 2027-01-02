//! 按用户的语言给文字排先后，不分大小写。次序和 WPF 版的 `StringComparison.CurrentCultureIgnoreCase` 逐对一样。
//!
//! .NET 用系统自带的 ICU 比较，没有的系统上才用 `CompareStringEx`，两种的次序不一样：中文区域里，前一种把汉字排在字母前面，
//! 后一种正好相反。这里照它的做法来，规则见 dotnet/runtime 的 `pal_collation.c`。
//!
//! 只在辅助进程里用：中文的规则要建 50 毫秒左右，还要占几 MB 内存。主进程只比较算好的键。

use std::ffi::{CString, c_char, c_void};

use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{GetUserDefaultLocaleName, LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HSTRING, PCSTR, s, w};

/// 系统规定的区域名称最长这么多，连同结尾的零。
const LOCALE_NAME: usize = 85;

/// 只看字母和声调，不看大小写。
const SECONDARY: i32 = 1;
const STRENGTH: i32 = 5;
/// 规范化按规则自己的默认。
const DEFAULT: i32 = -1;

type Open = unsafe extern "C" fn(*const c_char, *mut i32) -> *mut c_void;
type Rules = unsafe extern "C" fn(*const c_void, *mut i32) -> *const u16;
type OpenRules = unsafe extern "C" fn(*const u16, i32, i32, i32, *mut c_void, *mut i32) -> *mut c_void;
type SetAttribute = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32);
type SortKey = unsafe extern "C" fn(*const c_void, *const u16, i32, *mut u8, i32) -> i32;
type Close = unsafe extern "C" fn(*mut c_void);

/// 系统自带的 ICU，和按用户的语言建好的规则。
struct Icu {
	collator: *mut c_void,
	sort_key: SortKey,
	close: Close,
}

impl Icu {
	/// Windows 10 1903 起才有 `icu.dll`，所以不能直接链接，不然旧系统上启动不了。
	fn new(locale: &str) -> Option<Self> {
		unsafe {
			let library = LoadLibraryExW(w!("icu.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
			let find = |name: PCSTR| GetProcAddress(library, name);
			let open = std::mem::transmute::<unsafe extern "system" fn() -> isize, Open>(find(s!("ucol_open"))?);
			let rules = std::mem::transmute::<unsafe extern "system" fn() -> isize, Rules>(find(s!("ucol_getRules"))?);
			let open_rules = std::mem::transmute::<unsafe extern "system" fn() -> isize, OpenRules>(find(s!("ucol_openRules"))?);
			let set = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetAttribute>(find(s!("ucol_setAttribute"))?);
			let sort_key = std::mem::transmute::<unsafe extern "system" fn() -> isize, SortKey>(find(s!("ucol_getSortKey"))?);
			let close = std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(find(s!("ucol_close"))?);
			// 换过排序方法的区域是 `zh-CN_stroke` 这样的，ICU 有自己的写法。
			let name = CString::new(locale.replacen('_', "@collation=", 1)).ok()?;
			// 大于零才是出错，小于零只是说用了上一级区域的规则。
			let mut status = 0;
			let plain = open(name.as_ptr(), &mut status);
			if status > 0 || plain.is_null() {
				return None;
			}
			let mut length = 0;
			let own = rules(plain, &mut length);
			let mut all = if own.is_null() { Vec::new() } else { std::slice::from_raw_parts(own, length as usize).to_vec() };
			close(plain);
			all.extend(distinctions().encode_utf16());
			let collator = open_rules(all.as_ptr(), all.len() as i32, DEFAULT, SECONDARY, std::ptr::null_mut(), &mut status);
			if status > 0 || collator.is_null() {
				return None;
			}
			let made = Self { collator, sort_key, close };
			set(made.collator, STRENGTH, SECONDARY, &mut status);
			(status <= 0).then_some(made)
		}
	}

	fn key(&self, text: &[u16]) -> Vec<u8> {
		let fill = |into: &mut [u8]| unsafe { (self.sort_key)(self.collator, text.as_ptr(), text.len() as i32, into.as_mut_ptr(), into.len() as i32) } as usize;
		let mut key = vec![0; 128];
		let length = fill(&mut key);
		if length > key.len() {
			key.resize(length, 0);
			fill(&mut key);
		}
		key.truncate(length);
		key
	}
}

impl Drop for Icu {
	fn drop(&mut self) {
		unsafe { (self.close)(self.collator) };
	}
}

/// 不分大小写时，ICU 也不分平假名和片假名、全角和半角。.NET 要分，所以补上这些规则：排在前面的小。
fn distinctions() -> String {
	// 结尾的一条没有作用，少了它，前一条会不算数。
	format!("{}{}{}&a=a", kana(), widths(), wide_cases())
}

/// 平假名小于对应的片假名。带浊音的和系统的规则冲突，不写。
fn kana() -> String {
	const VOICED: &str = "がぎぐげござじずぜぞだぢづでどばぱびぴぶぷべぺぼぽゔ";
	let plain = ('\u{3041}'..='\u{3096}').chain(['\u{309D}']).filter(|c| !VOICED.contains(*c));
	plain.map(|c| format!("&{c}<{}", char::from_u32(c as u32 + 0x60).expect("片假名和平假名一一对应"))).collect()
}

/// 平常宽度的小于另一种宽度的。
fn widths() -> String {
	const KANA: &str = "。「」、・ヲァィゥェォャュョッアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";
	let letters = ('!'..='~').filter(|c| *c != '\\');
	let wide = letters.clone().map(|c| char::from_u32(c as u32 - 0x21 + 0xFF01).expect("全角字母和半角的一一对应"));
	let usual = letters.chain("¢£¬¯¦¥₩".chars()).chain(KANA.chars()).chain(['\u{3164}']).chain('\u{3131}'..='\u{3163}');
	let hangul = ('\u{FFA0}'..='\u{FFBE}').chain('\u{FFC2}'..='\u{FFC7}').chain('\u{FFCA}'..='\u{FFCF}').chain('\u{FFD2}'..='\u{FFD7}').chain('\u{FFDA}'..='\u{FFDC}');
	let other = wide.chain('\u{FFE0}'..='\u{FFE6}').chain(('\u{FF61}'..='\u{FF9D}').filter(|c| *c != '\u{FF70}')).chain(hangul);
	// 标点在规则里有别的意思，前面要加反斜杠。
	usual.zip(other).map(|(a, b)| format!("&{}{a}<{b}", if a.is_ascii_punctuation() { "\\" } else { "" })).collect()
}

/// 上面把全角字母和半角的分开以后，全角的大小写也分开了，补回来。
fn wide_cases() -> String {
	('\u{FF21}'..='\u{FF3A}').map(|c| format!("&{}={c}", char::from_u32(c as u32 + 0x20).expect("全角的小写紧跟着大写"))).collect()
}

pub struct Collator {
	icu: Option<Icu>,
	locale: String,
}

impl Collator {
	/// 按用户在系统里设的区域。
	pub fn user() -> Self {
		let mut name = [0; LOCALE_NAME];
		let length = unsafe { GetUserDefaultLocaleName(&mut name) }.max(1) as usize;
		Self::new(&String::from_utf16_lossy(&name[..length - 1]))
	}

	/// 按指定的区域，名称是 `zh-CN` 这样的。
	pub fn new(locale: &str) -> Self {
		Self { icu: Icu::new(locale), locale: locale.to_owned() }
	}

	/// 排先后用的键，逐个字节比较。一样的文字和空的文字都有自己的键，空的最小。
	pub fn key(&self, text: &str) -> Vec<u8> {
		let wide: Vec<u16> = text.encode_utf16().collect();
		match &self.icu {
			_ if wide.is_empty() => Vec::new(),
			Some(icu) => icu.key(&wide),
			None => old_key(&self.locale, &wide),
		}
	}
}

/// 没有 ICU 的系统上，.NET 也是这样比的。
fn old_key(locale: &str, text: &[u16]) -> Vec<u8> {
	let (locale, flags) = (HSTRING::from(locale), LCMAP_SORTKEY | NORM_IGNORECASE.0);
	let map = |into: Option<&mut [u16]>| unsafe { LCMapStringEx(&locale, flags, text, into, None, None, LPARAM(0)) }.max(0) as usize;
	// 要键的时候，给的和返回的长度都按字节算，所以多备一倍的地方。
	let mut key = vec![0u16; map(None)];
	let length = map(Some(&mut key));
	let mut bytes: Vec<u8> = key.into_iter().flat_map(u16::to_ne_bytes).collect();
	bytes.truncate(length);
	bytes
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 前后两个的先后，用 .NET 10 的 `string.Compare(a, b, StringComparison.CurrentCultureIgnoreCase)` 在同一种区域下核对过。
	fn ordered(locale: &str, names: &[&str]) {
		let collator = Collator::new(locale);
		for pair in names.windows(2) {
			assert!(collator.key(pair[0]) < collator.key(pair[1]), "{locale}：{} 应该在 {} 前面", pair[0], pair[1]);
		}
	}

	#[test]
	fn names_go_by_the_language_of_the_user() {
		ordered("zh-CN", &["", "安装信息", "快捷方式", "文本文档", "文件", "文件夹", "系统文件", "应用程序", "应用程序扩展", "注册表项", "GITIGNORE 文件", "Internet 快捷方式", "ZZZ 文件"]);
		ordered("en-US", &["", "Application", "Application extension", "File", "File folder", "GITIGNORE File", "Internet Shortcut", "Registration Entries", "Setup Information", "Shortcut", "System file", "Text Document", "ZZZ File"]);
		// 英文区域里没有装中文的规则，汉字排在字母后面。
		ordered("en-US", &["ZZZ 文件", "文本文档"]);
	}

	#[test]
	fn cases_are_the_same_but_widths_are_not() {
		for locale in ["zh-CN", "en-US", "ja-JP"] {
			let collator = Collator::new(locale);
			let key = |text: &str| collator.key(text);
			assert_eq!(key("TXT File"), key("txt fILE"));
			assert_eq!(key("ＡＢ"), key("ａｂ"));
			assert!(key("AB") < key("ＡＢ") && key("か") < key("カ") && key("カ") != key("ｶ"), "{locale}");
		}
	}

	/// 没有 ICU 的旧系统上也要能排，不分大小写，空的最小。
	#[test]
	fn old_systems_still_sort() {
		let key = |text: &str| old_key("en-US", &text.encode_utf16().collect::<Vec<_>>());
		assert_eq!(key("TXT File"), key("txt fILE"));
		assert!(!key("a").is_empty() && key("Application") < key("Text Document"));
	}
}
