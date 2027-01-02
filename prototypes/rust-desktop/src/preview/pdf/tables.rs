//! 抽取文字用的固定表：常用字形名、标准编码和 Symbol 编码，还有没有宽度表时两款基础字体的字宽。
//! 字形名只收西文、希腊文和常用符号，别的靠 `uniXXXX`、`uXXXX` 和字体自带的对照表补足。

use std::collections::HashMap;
use std::sync::LazyLock;

use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MB_ERR_INVALID_CHARS, MultiByteToWideChar};

use crate::preview::decode::{GB18030, ready_gb18030};

/// 字形名和它的 Unicode。
const NAMES: &str = "\
	space 20 exclam 21 quotedbl 22 numbersign 23 dollar 24 percent 25 ampersand 26 quotesingle 27 parenleft 28 parenright 29 asterisk 2A plus 2B comma 2C hyphen 2D period 2E \
	slash 2F zero 30 one 31 two 32 three 33 four 34 five 35 six 36 seven 37 eight 38 nine 39 colon 3A semicolon 3B less 3C equal 3D greater 3E question 3F at 40 \
	bracketleft 5B backslash 5C bracketright 5D asciicircum 5E underscore 5F grave 60 braceleft 7B bar 7C braceright 7D asciitilde 7E exclamdown A1 cent A2 sterling A3 \
	currency A4 yen A5 brokenbar A6 section A7 dieresis A8 copyright A9 ordfeminine AA guillemotleft AB logicalnot AC sfthyphen AD registered AE macron AF degree B0 \
	plusminus B1 twosuperior B2 threesuperior B3 acute B4 mu B5 paragraph B6 periodcentered B7 cedilla B8 onesuperior B9 ordmasculine BA guillemotright BB onequarter BC \
	onehalf BD threequarters BE questiondown BF Agrave C0 Aacute C1 Acircumflex C2 Atilde C3 Adieresis C4 Aring C5 AE C6 Ccedilla C7 Egrave C8 Eacute C9 Ecircumflex CA \
	Edieresis CB Igrave CC Iacute CD Icircumflex CE Idieresis CF Eth D0 Ntilde D1 Ograve D2 Oacute D3 Ocircumflex D4 Otilde D5 Odieresis D6 multiply D7 Oslash D8 Ugrave D9 \
	Uacute DA Ucircumflex DB Udieresis DC Yacute DD Thorn DE germandbls DF agrave E0 aacute E1 acircumflex E2 atilde E3 adieresis E4 aring E5 ae E6 ccedilla E7 egrave E8 \
	eacute E9 ecircumflex EA edieresis EB igrave EC iacute ED icircumflex EE idieresis EF eth F0 ntilde F1 ograve F2 oacute F3 ocircumflex F4 otilde F5 odieresis F6 divide F7 \
	oslash F8 ugrave F9 uacute FA ucircumflex FB udieresis FC yacute FD thorn FE ydieresis FF nbspace A0 nonbreakingspace A0 Amacron 100 amacron 101 Abreve 102 abreve 103 \
	Aogonek 104 aogonek 105 Cacute 106 cacute 107 Ccaron 10C ccaron 10D Dcaron 10E dcaron 10F Dcroat 110 dcroat 111 Emacron 112 emacron 113 Edotaccent 116 edotaccent 117 \
	Eogonek 118 eogonek 119 Ecaron 11A ecaron 11B Gbreve 11E gbreve 11F Gcommaaccent 122 gcommaaccent 123 Imacron 12A imacron 12B Iogonek 12E iogonek 12F Idotaccent 130 \
	dotlessi 131 Kcommaaccent 136 kcommaaccent 137 Lacute 139 lacute 13A Lcommaaccent 13B lcommaaccent 13C Lcaron 13D lcaron 13E Lslash 141 lslash 142 Nacute 143 nacute 144 \
	Ncommaaccent 145 ncommaaccent 146 Ncaron 147 ncaron 148 Omacron 14C omacron 14D Ohungarumlaut 150 ohungarumlaut 151 OE 152 oe 153 Racute 154 racute 155 Rcommaaccent 156 \
	rcommaaccent 157 Rcaron 158 rcaron 159 Sacute 15A sacute 15B Scedilla 15E scedilla 15F Scaron 160 scaron 161 Tcommaaccent 162 tcommaaccent 163 Tcaron 164 tcaron 165 \
	Umacron 16A umacron 16B Uring 16E uring 16F Uhungarumlaut 170 uhungarumlaut 171 Uogonek 172 uogonek 173 Ydieresis 178 Zacute 179 zacute 17A Zdotaccent 17B zdotaccent 17C \
	Zcaron 17D zcaron 17E florin 192 Scommaaccent 218 scommaaccent 219 circumflex 2C6 caron 2C7 breve 2D8 dotaccent 2D9 ring 2DA ogonek 2DB tilde 2DC hungarumlaut 2DD \
	Alpha 391 Beta 392 Gamma 393 Epsilon 395 Zeta 396 Eta 397 Theta 398 Iota 399 Kappa 39A Lambda 39B Mu 39C Nu 39D Xi 39E Omicron 39F Pi 3A0 Rho 3A1 Sigma 3A3 Tau 3A4 \
	Upsilon 3A5 Phi 3A6 Chi 3A7 Psi 3A8 alpha 3B1 beta 3B2 gamma 3B3 delta 3B4 epsilon 3B5 zeta 3B6 eta 3B7 theta 3B8 iota 3B9 kappa 3BA lambda 3BB nu 3BD xi 3BE omicron 3BF \
	pi 3C0 rho 3C1 sigma1 3C2 sigma 3C3 tau 3C4 upsilon 3C5 phi 3C6 chi 3C7 psi 3C8 omega 3C9 endash 2013 emdash 2014 quoteleft 2018 quoteright 2019 quotesinglbase 201A \
	quotedblleft 201C quotedblright 201D quotedblbase 201E dagger 2020 daggerdbl 2021 bullet 2022 ellipsis 2026 perthousand 2030 minute 2032 second 2033 guilsinglleft 2039 \
	guilsinglright 203A fraction 2044 Euro 20AC trademark 2122 Omega 2126 arrowleft 2190 arrowup 2191 arrowright 2192 arrowdown 2193 partialdiff 2202 Delta 2206 product 220F \
	summation 2211 minus 2212 radical 221A infinity 221E integral 222B approxequal 2248 notequal 2260 lessequal 2264 greaterequal 2265 lozenge 25CA ff FB00 fi FB01 fl FB02 \
	ffi FB03 ffl FB04";

/// 标准编码里和 ASCII 不同的位置。
const STANDARD: &str = "\
	27 quoteright 60 quoteleft A1 exclamdown A2 cent A3 sterling A4 fraction A5 yen A6 florin A7 section A8 currency A9 quotesingle AA quotedblleft AB guillemotleft \
	AC guilsinglleft AD guilsinglright AE fi AF fl B1 endash B2 dagger B3 daggerdbl B4 periodcentered B6 paragraph B7 bullet B8 quotesinglbase B9 quotedblbase \
	BA quotedblright BB guillemotright BC ellipsis BD perthousand BF questiondown C1 grave C2 acute C3 circumflex C4 tilde C5 macron C6 breve C7 dotaccent C8 dieresis CA ring \
	CB cedilla CD hungarumlaut CE ogonek CF caron D0 emdash E1 AE E3 ordfeminine E8 Lslash E9 Oslash EA OE EB ordmasculine F1 ae F5 dotlessi F8 lslash F9 oslash FA oe \
	FB germandbls";

/// Symbol 字体自己的编码。
const SYMBOL: &str = "\
	20 20 21 21 22 2200 23 23 24 2203 25 25 26 26 27 220B 28 28 29 29 2A 2217 2B 2B 2C 2C 2D 2212 2E 2E 2F 2F 30 30 31 31 32 32 33 33 34 34 35 35 36 36 37 37 38 38 39 39 \
	3A 3A 3B 3B 3C 3C 3D 3D 3E 3E 3F 3F 40 2245 41 391 42 392 43 3A7 44 394 45 395 46 3A6 47 393 48 397 49 399 4A 3D1 4B 39A 4C 39B 4D 39C 4E 39D 4F 39F 50 3A0 51 398 52 3A1 \
	53 3A3 54 3A4 55 3A5 56 3C2 57 3A9 58 39E 59 3A8 5A 396 5B 5B 5C 2234 5D 5D 5E 22A5 5F 5F 61 3B1 62 3B2 63 3C7 64 3B4 65 3B5 66 3C6 67 3B3 68 3B7 69 3B9 6A 3D5 6B 3BA \
	6C 3BB 6D 3BC 6E 3BD 6F 3BF 70 3C0 71 3B8 72 3C1 73 3C3 74 3C4 75 3C5 76 3D6 77 3C9 78 3BE 79 3C8 7A 3B6 7B 7B 7C 7C 7D 7D 7E 223C A1 3D2 A2 2032 A3 2264 A4 2044 A5 221E \
	A6 192 A7 2663 A8 2666 A9 2665 AA 2660 AB 2194 AC 2190 AD 2191 AE 2192 AF 2193 B0 B0 B1 B1 B2 2033 B3 2265 B4 D7 B5 221D B6 2202 B7 2022 B8 F7 B9 2260 BA 2261 BB 2248 \
	BC 2026 C0 2135 C1 2111 C2 211C C3 2118 C4 2297 C5 2295 C6 2205 C7 2229 C8 222A C9 2283 CA 2287 CB 2284 CC 2282 CD 2286 CE 2208 CF 2209 D0 2220 D1 2207 D5 220F D6 221A \
	D7 22C5 D8 AC D9 2227 DA 2228 DB 21D4 DC 21D0 DD 21D1 DE 21D2 DF 21D3 E0 25CA E1 2329 E5 2211 F1 232A F2 222B";

/// Helvetica 从空格到波浪号的字宽，千分之一字号，来自 Adobe 公开的字体度量。
const HELVETICA: [u16; 95] = [
	278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667,
	667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500,
	556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// Times-Roman 的，同上。
const TIMES: [u16; 95] = [
	250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722,
	667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444,
	500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

/// 每个编码对应的文字，UTF-16。
pub type Table = Vec<Option<Vec<u16>>>;

fn pairs(text: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
	let mut parts = text.split(' ');
	std::iter::from_fn(move || parts.next().zip(parts.next()))
}

fn number(text: &str) -> Option<u32> {
	// `from_str_radix` 认得正负号，这里不认。
	text.bytes().all(|b| b.is_ascii_hexdigit()).then(|| u32::from_str_radix(text, 16).ok())?
}

static GLYPHS: LazyLock<HashMap<&'static str, u16>> = LazyLock::new(|| pairs(NAMES).filter_map(|(name, code)| Some((name, number(code)? as u16))).collect());

/// 字形名转成文字。去掉 `.sc` 这样的后缀，下划线连着的连字逐个转。
pub fn glyph(name: &str) -> Option<Vec<u16>> {
	if let &[letter] = name.as_bytes()
		&& letter.is_ascii_alphabetic()
	{
		return Some(vec![letter.into()]);
	}
	if let Some(&code) = GLYPHS.get(name) {
		return Some(vec![code]);
	}
	if let Some((name, _)) = name.split_once('.').filter(|(name, _)| !name.is_empty()) {
		return glyph(name);
	}
	if name.contains('_') {
		return name.split('_').map(glyph).collect::<Option<Vec<_>>>().map(|parts| parts.concat());
	}
	if !name.is_ascii() {
		return None;
	}
	if let Some(units) = name.strip_prefix("uni").filter(|units| units.len() >= 4 && units.len() % 4 == 0) {
		return units.as_bytes().chunks(4).map(|unit| Some(number(std::str::from_utf8(unit).ok()?)? as u16)).collect();
	}
	let point = name.strip_prefix('u').filter(|point| (4..=6).contains(&point.len()))?;
	Some(char::from_u32(number(point)?)?.encode_utf16(&mut [0; 2]).to_vec())
}

/// 按系统的代码页转成文字，转不了时为空。
pub fn legacy(page: u32, bytes: &[u8]) -> Option<Vec<u16>> {
	if page == GB18030 {
		ready_gb18030();
	}
	let mut units = [0; 8];
	let flags = if page == 10_000 { MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0) } else { MB_ERR_INVALID_CHARS };
	let count = unsafe { MultiByteToWideChar(page, flags, bytes, Some(&mut units)) };
	(count > 0).then(|| units[..count as usize].to_vec())
}

/// 内置的编码。`symbol` 是没有写编码的符号字体。
pub fn base(name: Option<&str>, symbol: bool) -> Table {
	let mut table = vec![None; 256];
	match name {
		Some("WinAnsiEncoding" | "MacRomanEncoding") => {
			let windows = name == Some("WinAnsiEncoding");
			for (code, place) in table.iter_mut().enumerate().skip(0x20) {
				let missing = code == 0x7F || windows && matches!(code, 0x81 | 0x8D | 0x8F | 0x90 | 0x9D);
				if !missing {
					*place = legacy(if windows { 1252 } else { 10_000 }, &[code as u8]);
				}
			}
		}
		None if symbol => {
			for (code, value) in pairs(SYMBOL) {
				if let (Some(code), Some(value)) = (number(code), number(value)) {
					table[code as usize] = Some(vec![value as u16]);
				}
			}
		}
		_ => {
			for (code, place) in table.iter_mut().enumerate().take(0x7F).skip(0x20) {
				*place = Some(vec![code as u16]);
			}
			for (code, name) in pairs(STANDARD) {
				if let Some(code) = number(code) {
					table[code as usize] = glyph(name);
				}
			}
		}
	}
	table
}

/// 没有宽度表时按基础字体估计字宽，单位是字号。
pub fn width(font: &str, text: &[u16]) -> f64 {
	let font = font.to_ascii_lowercase();
	if font.contains("courier") {
		return 0.6;
	}
	let (widths, other) = if font.contains("times") {
		(&TIMES, 0.5)
	} else if font.contains("helvetica") || font.contains("arial") {
		(&HELVETICA, 0.556)
	} else {
		return 0.5;
	};
	match *text {
		[unit @ 0x20..=0x7E] => f64::from(widths[usize::from(unit) - 0x20]) / 1000.0,
		_ => other,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn text(units: Option<Vec<u16>>) -> Option<String> {
		units.map(|u| String::from_utf16_lossy(&u))
	}

	#[test]
	fn glyph_names() {
		for (name, expected) in [
			("A", "A"),
			("zero", "0"),
			("eacute.sc", "é"),
			("f_i", "fi"),
			("fi", "\u{FB01}"),
			("uni4E2D6587", "中文"),
			("u1F600", "😀"),
			("u4E2D", "中"),
		] {
			assert_eq!(text(glyph(name)).as_deref(), Some(expected), "{name}");
		}
		for name in ["", ".notdef", "g12", "uni12", "uD800", "f_g12", "u+123", "中"] {
			assert_eq!(glyph(name), None, "{name}");
		}
	}

	#[test]
	fn encodings() {
		let at = |name, symbol, code: usize| text(base(name, symbol)[code].clone());
		assert_eq!(at(Some("WinAnsiEncoding"), false, 0x80).as_deref(), Some("€"));
		assert_eq!(at(Some("WinAnsiEncoding"), false, 0x81), None);
		// WPF 版把 Windows 编码里空着的位置也套在 Mac 编码上，这几个带音标的字母读不出来。
		assert_eq!(at(Some("MacRomanEncoding"), false, 0x8D).as_deref(), Some("ç"));
		assert_eq!(at(None, false, 0x27).as_deref(), Some("’"));
		assert_eq!(at(None, false, 0xAE).as_deref(), Some("\u{FB01}"));
		assert_eq!(at(None, true, 0x61).as_deref(), Some("α"));
	}

	#[test]
	fn estimated_widths() {
		assert_eq!(width("ABCDEF+Arial-BoldMT", &[0x41]), 0.667);
		assert_eq!(width("TimesNewRoman", &[0x4E2D]), 0.5);
		assert_eq!((width("Courier", &[0x41]), width("别的", &[0x41])), (0.6, 0.5));
	}
}
