//! 赞助版：在「关于」页粘贴爱发电私信里的激活码，离线验证签名。功能和免费版完全一样，只换一张感谢卡片。
//! 规则与 WPF 版 `Core/SponsorCode.cs`、`Core/SponsorLicense.cs` 一致，激活码和存下来的文件两边通用。
//!
//! 激活码共 70 字节：格式版本 1、密钥编号 1、批次 2、序号 2，后面是 64 字节的 ECDSA P-256 签名，都是高位在前。
//! 编成 112 个 Crockford Base32 字符，写成 `PARTITA-` 加每 8 个一组。这些都是持久格式，发出去的码靠它们，不能改。

use std::collections::{HashMap, HashSet};
use std::path::Path;

use windows::Win32::Globalization::{NormalizationKC, NormalizeString};
use windows::Win32::Security::Cryptography::{
	BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCryptImportKeyPair, BCryptVerifySignature,
};
use windows::core::Owned;

use crate::digest::sha256;
use crate::metrics::log;

/// 赞助版在爱发电的商品页。
pub const PAGE: &str = "https://ifdian.net/item/30ebd84afd5711f1a25552540083324c";

/// 激活码存在数据目录的这个文件里，不进配置文件，恢复备份和导出配置都不影响它。
const FILE_NAME: &str = "sponsor-license.json";

/// 自动检查用的公钥放在这里，只有隔离桌面上才看。
const TEST_KEYS: &str = "sponsor-keys-test.txt";

const KEYS: &str = include_str!("../../../src/MyDesktop/Assets/sponsor-keys.txt");
const REVOKED: &str = include_str!("../../../src/MyDesktop/Assets/sponsor-revoked.txt");

const PREFIX: &str = "PARTITA";
const SYMBOLS: usize = 112;
const BYTES: usize = 70;
const HEADER: usize = 6;
const GROUP: usize = 8;
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SIGNED: &[u8] = b"Partita/sponsor-code/v1\n";

/// P-256 公钥的 DER 编码开头都一样，后面是两个 32 字节的坐标。
const POINT: [u8; 27] = [
	0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
	/// 不够 112 个字符。
	Incomplete,
	/// 后面还有码里的字符，比如粘贴了两个码。
	TooLong,
	/// 夹着字母表以外的字母或数字。
	Characters,
	/// 签名不对，或者不认识的密钥和格式。
	Invalid,
	/// 签名对，但已经停用。
	Revoked,
}

/// 码里带的编号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Supporter {
	pub key: u8,
	pub batch: u16,
	pub serial: u16,
}

impl Supporter {
	/// 卡片上显示的赞助编号。
	pub fn number(self) -> String {
		format!("{}-{:04}", self.batch, self.serial)
	}
}

/// 验证用的公钥和停用名单。
#[derive(Default)]
struct Verifier {
	keys: HashMap<u8, [u8; 64]>,
	revoked: Revoked,
}

#[derive(Debug, Default, PartialEq)]
struct Revoked {
	keys: HashSet<u8>,
	batches: HashSet<u16>,
	ranges: Vec<(u16, u16, u16)>,
}

/// 去掉注释和空行。
fn lines(text: &str) -> impl Iterator<Item = &str> {
	text.lines().map(|l| l.split('#').next().unwrap_or_default().trim()).filter(|l| !l.is_empty())
}

impl Verifier {
	/// 每行「编号 公钥」。写得不对的行跳过。
	fn new(keys: &str, revoked: &str) -> Self {
		let mut all = HashMap::new();
		for line in lines(keys) {
			let mut parts = line.split_whitespace();
			let id = parts.next().and_then(|id| id.parse::<u8>().ok()).filter(|id| *id > 0 && !all.contains_key(id));
			let point = parts.next().and_then(from_base64).and_then(|der| der.strip_prefix(&POINT).and_then(|p| <[u8; 64]>::try_from(p).ok()));
			match id.zip(point).filter(|_| parts.next().is_none()) {
				Some((id, point)) => _ = all.insert(id, point),
				None => log(format_args!("赞助版的公钥有一行不对，已跳过：{line}")),
			}
		}
		Self { keys: all, revoked: Revoked::new(revoked) }
	}

	/// `test` 是在隔离桌面上，用检查自己准备的公钥。
	fn of(folder: &Path, test: bool) -> Self {
		let keys = test.then(|| std::fs::read_to_string(folder.join(TEST_KEYS)).ok()).flatten();
		Self::new(keys.as_deref().unwrap_or(KEYS), REVOKED)
	}

	/// 返回去掉前缀和分隔符的 112 个字符，和里面的编号。
	fn check(&self, input: &str) -> Result<(String, Supporter), Fault> {
		let symbols = normalize(input)?;
		let data = decode(&symbols);
		let supporter = Supporter { key: data[1], batch: u16::from_be_bytes([data[2], data[3]]), serial: u16::from_be_bytes([data[4], data[5]]) };
		let known = data[0] == 1 && supporter.batch > 0 && supporter.serial > 0;
		if !known || !self.keys.get(&supporter.key).is_some_and(|key| signed(key, &data)) {
			return Err(Fault::Invalid);
		}
		if self.revoked.has(supporter) { Err(Fault::Revoked) } else { Ok((symbols, supporter)) }
	}
}

impl Revoked {
	fn new(text: &str) -> Self {
		let mut all = Self::default();
		for line in lines(text) {
			if all.add(line).is_none() {
				log(format_args!("赞助版的停用名单有一行不对，已跳过：{line}"));
			}
		}
		all
	}

	/// `批次/序号`、`批次/起-止`、`批次/*`，或者 `key 编号`。
	fn add(&mut self, line: &str) -> Option<()> {
		let number = |text: &str| text.trim().parse::<u16>().ok().filter(|&n| n > 0);
		let parts: Vec<&str> = line.split_whitespace().collect();
		if let ["key", id] = parts[..] {
			let id = id.parse::<u8>().ok().filter(|&id| id > 0)?;
			return self.keys.insert(id).then_some(());
		}
		let [entry] = parts[..] else {
			return None;
		};
		let (batch, serials) = entry.split_once('/')?;
		let batch = number(batch)?;
		if serials == "*" {
			return self.batches.insert(batch).then_some(());
		}
		let (from, to) = serials.split_once('-').unwrap_or((serials, serials));
		let (from, to) = (number(from)?, number(to)?);
		(from <= to).then(|| self.ranges.push((batch, from, to)))
	}

	fn has(&self, s: Supporter) -> bool {
		self.keys.contains(&s.key) || self.batches.contains(&s.batch) || self.ranges.iter().any(|&(batch, from, to)| batch == s.batch && (from..=to).contains(&s.serial))
	}
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
	use windows::Win32::Security::Cryptography::{CRYPT_STRING_BASE64, CryptStringToBinaryA};
	let mut size = 0;
	unsafe { CryptStringToBinaryA(text.as_bytes(), CRYPT_STRING_BASE64, None, &mut size, None, None) }.ok()?;
	let mut data = vec![0; size as usize];
	unsafe { CryptStringToBinaryA(text.as_bytes(), CRYPT_STRING_BASE64, Some(data.as_mut_ptr()), &mut size, None, None) }.ok()?;
	data.truncate(size as usize);
	Some(data)
}

fn message(data: &[u8]) -> Vec<u8> {
	[SIGNED, &data[..HEADER]].concat()
}

fn signed(point: &[u8; 64], data: &[u8; BYTES]) -> bool {
	let blob = [&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes()[..], &32u32.to_le_bytes(), point].concat();
	let Some(hash) = sha256(&message(data)) else {
		return false;
	};
	unsafe {
		let mut key = BCRYPT_KEY_HANDLE::default();
		if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, &blob, 0).is_err() {
			return false;
		}
		let key = Owned::new(key);
		BCryptVerifySignature(*key, None, &hash, &data[HEADER..], BCRYPT_FLAGS(0)).is_ok()
	}
}

/// 全角转半角，去掉看不见的字符，转成大写。
fn plain(input: &str) -> Vec<char> {
	let wide: Vec<u16> = input.encode_utf16().collect();
	let mut out = vec![0u16; wide.len() * 4 + 16];
	let length = if wide.is_empty() { 0 } else { unsafe { NormalizeString(NormalizationKC, &wide, Some(&mut out)) } };
	let text = if length > 0 { String::from_utf16_lossy(&out[..length as usize]) } else { input.to_owned() };
	let visible: String = text.chars().filter(|c| !matches!(c, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}')).collect();
	crate::text::fold(&visible).chars().collect()
}

/// 从粘贴的文字里读出 112 个字符。有前缀时前后可以带说明文字，前缀出现几次就取第一个读得完整的。
fn normalize(input: &str) -> Result<String, Fault> {
	let text = plain(input);
	if text.iter().all(|c| c.is_whitespace()) {
		return Err(Fault::Incomplete);
	}
	let prefix: Vec<char> = PREFIX.chars().collect();
	let find = |from: usize| text.get(from..)?.windows(prefix.len()).position(|w| w == prefix).map(|at| at + from + prefix.len());
	let Some(mut start) = find(0) else {
		return read(&text, false).map_err(|(fault, _)| fault);
	};
	let mut best: Option<(Fault, usize)> = None;
	loop {
		let from = start + text[start..].iter().take_while(|&&c| separates(c) || c == ':').count();
		match read(&text[from..], true) {
			Ok(symbols) => return Ok(symbols),
			Err((Fault::TooLong, _)) => return Err(Fault::TooLong),
			Err((fault, count)) => {
				// 说明文字里也会有这个词，后面没几个字就碰到不认识的，那不是码。
				let fault = if fault == Fault::Characters && count < GROUP { Fault::Incomplete } else { fault };
				if best.is_none_or(|b| count > b.1) {
					best = Some((fault, count));
				}
			}
		}
		match find(start) {
			Some(next) => start = next,
			None => return Err(best.map_or(Fault::Incomplete, |b| b.0)),
		}
	}
}

/// 有前缀时碰到中文、标点就算码结束了，读满以后隔着分隔符的也不再算。没有前缀时整段只能是码。
/// 没读出来的话，带上读到了几个。
fn read(text: &[char], prefixed: bool) -> Result<String, (Fault, usize)> {
	let (mut symbols, mut separated) = (String::with_capacity(SYMBOLS), false);
	for &c in text {
		if separates(c) {
			separated = true;
			continue;
		}
		let symbol = to_symbol(c);
		if symbols.len() == SYMBOLS {
			if prefixed && separated {
				break;
			}
			if symbol.is_some() || c.is_ascii_alphanumeric() {
				return Err((Fault::TooLong, SYMBOLS));
			}
			if !prefixed {
				return Err((Fault::Characters, SYMBOLS));
			}
			break;
		}
		separated = false;
		match symbol {
			Some(symbol) => symbols.push(symbol),
			None if c.is_ascii_alphanumeric() || !prefixed => return Err((Fault::Characters, symbols.len())),
			None => break,
		}
	}
	if symbols.len() == SYMBOLS { Ok(symbols) } else { Err((Fault::Incomplete, symbols.len())) }
}

fn separates(c: char) -> bool {
	c.is_whitespace() || matches!(c, '-' | '_' | '.')
}

/// 容易看错的几个字母当作数字。
fn to_symbol(c: char) -> Option<char> {
	match c {
		'O' => Some('0'),
		'I' | 'L' => Some('1'),
		_ => (c.is_ascii() && ALPHABET.contains(&(c as u8))).then_some(c),
	}
}

fn decode(symbols: &str) -> [u8; BYTES] {
	let mut data = [0; BYTES];
	for (i, c) in symbols.bytes().enumerate() {
		let value = ALPHABET.iter().position(|&a| a == c).unwrap_or_default();
		for bit in (0..5).filter(|bit| value >> (4 - bit) & 1 != 0) {
			let at = i * 5 + bit;
			data[at / 8] |= 0x80 >> (at % 8);
		}
	}
	data
}

/// 激活过的编号。每次都重新验证，改文件伪造不了。文件坏了、码停用了，就当没有激活。
pub fn current(folder: &Path, test: bool) -> Option<Supporter> {
	let text = std::fs::read_to_string(folder.join(FILE_NAME)).ok()?;
	let stored: Option<serde_json::Value> = serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok();
	let code = stored.filter(|v| v["format"] == 1).and_then(|v| v["code"].as_str().map(str::to_owned));
	let Some(code) = code else {
		log(format_args!("{FILE_NAME} 的格式不认识，按没有激活处理"));
		return None;
	};
	Verifier::of(folder, test).check(&code).map(|(_, supporter)| supporter).inspect_err(|fault| log(format_args!("{FILE_NAME} 里的激活码没有通过，按没有激活处理：{fault:?}"))).ok()
}

/// 没有激活成的原因。
#[derive(Debug, PartialEq)]
pub enum Refusal {
	Fault(Fault),
	/// 码是对的，但没能存下来。
	NotSaved(String),
}

/// 验证粘贴的码，对的就存下来。不对的不动已有的文件。
pub fn activate(folder: &Path, input: &str, test: bool) -> Result<Supporter, Refusal> {
	let (symbols, supporter) = Verifier::of(folder, test).check(input).map_err(Refusal::Fault)?;
	let content = serde_json::json!({ "format": 1, "code": symbols, "activatedAt": time() });
	let saved = std::fs::create_dir_all(folder).and_then(|()| crate::usage::replace(&folder.join(FILE_NAME), &content.to_string()));
	saved.map_err(|error| Refusal::NotSaved(crate::text::reason(&error)))?;
	log(format_args!("赞助版已激活：密钥 {}，批次 {}，第 {} 号", supporter.key, supporter.batch, supporter.serial));
	Ok(supporter)
}

/// 现在的世界时间，精确到秒。
fn time() -> String {
	let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
	format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond)
}

/// 自动检查用：现做一对密钥，把公钥放进数据目录，返回用它签的一个码。
pub fn sample(folder: &Path, batch: u16, serial: u16) -> std::io::Result<String> {
	let (line, code) = made(batch, serial).ok_or_else(|| std::io::Error::other("生成不了测试用的激活码"))?;
	std::fs::write(folder.join(TEST_KEYS), line)?;
	Ok(code)
}

/// 公钥那一行，和签好的码。
fn made(batch: u16, serial: u16) -> Option<(String, String)> {
	use windows::Win32::Security::Cryptography::{BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptSignHash, CRYPT_STRING_BASE64, CRYPT_STRING_NOCRLF, CryptBinaryToStringA};
	use windows::core::PSTR;
	const KEY: u8 = 9;
	let mut data = [0u8; BYTES];
	(data[0], data[1]) = (1, KEY);
	data[2..4].copy_from_slice(&batch.to_be_bytes());
	data[4..6].copy_from_slice(&serial.to_be_bytes());
	let hash = sha256(&message(&data))?;
	unsafe {
		let mut key = BCRYPT_KEY_HANDLE::default();
		BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut key, 256, 0).ok().ok()?;
		let key = Owned::new(key);
		BCryptFinalizeKeyPair(*key, 0).ok().ok()?;
		let (mut blob, mut size) = ([0u8; 72], 0);
		BCryptExportKey(*key, None, BCRYPT_ECCPUBLIC_BLOB, Some(&mut blob), &mut size, 0).ok().ok()?;
		BCryptSignHash(*key, None, &hash, Some(&mut data[HEADER..]), &mut size, BCRYPT_FLAGS(0)).ok().ok()?;
		let mut text = [0u8; 200];
		let mut length = text.len() as u32;
		CryptBinaryToStringA(&[&POINT[..], &blob[8..]].concat(), windows::Win32::Security::Cryptography::CRYPT_STRING(CRYPT_STRING_BASE64.0 | CRYPT_STRING_NOCRLF), Some(PSTR(text.as_mut_ptr())), &mut length).ok().ok()?;
		let line = format!("{KEY} {}  # 只给自动检查用", String::from_utf8_lossy(&text[..length as usize]));
		Some((line, format!("{PREFIX}-{}", encode(&data).as_bytes().chunks(GROUP).map(|g| String::from_utf8_lossy(g).into_owned()).collect::<Vec<_>>().join("-"))))
	}
}

fn encode(data: &[u8; BYTES]) -> String {
	let bit = |at: usize| data[at / 8] >> (7 - at % 8) & 1;
	(0..SYMBOLS).map(|i| char::from(ALPHABET[(0..5).fold(0, |value, b| value << 1 | usize::from(bit(i * 5 + b)))])).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sample_verifier(revoked: &str) -> (Verifier, String) {
		let (line, code) = made(3, 42).unwrap();
		(Verifier::new(&line, revoked), code)
	}

	#[test]
	fn the_built_in_keys_are_all_read() {
		let verifier = Verifier::new(KEYS, REVOKED);
		let mut keys: Vec<u8> = verifier.keys.keys().copied().collect();
		keys.sort_unstable();
		assert_eq!(keys, [1, 2]);
	}

	#[test]
	fn codes_are_read_in_many_shapes() {
		let (verifier, code) = sample_verifier("");
		let bare = code.strip_prefix("PARTITA-").unwrap().to_owned();
		let wide: String = code.chars().map(|c| if c.is_ascii_graphic() { char::from_u32(c as u32 + 0xFEE0).unwrap() } else { c }).collect();
		let supporter = Supporter { key: 9, batch: 3, serial: 42 };
		assert_eq!(supporter.number(), "3-0042");
		for shape in [
			code.clone(),
			bare.clone(),
			bare.replace('-', ""),
			code.to_lowercase(),
			wide,
			code.replace('-', " \r\n"),
			code.replace('0', "O").replace('1', "l"),
			code.replace('-', "\u{200B}-"),
			format!("感谢支持！激活码以 PARTITA- 开头：\n{code}\nPartita Supporter Edition，请妥善保管。"),
			format!("Partita: {bare}\n\nThank you for your support"),
		] {
			assert_eq!(verifier.check(&shape).map(|(_, s)| s), Ok(supporter), "{shape}");
		}
		let symbols = normalize(&code).unwrap();
		assert_eq!(encode(&decode(&symbols)), symbols);
	}

	#[test]
	fn wrong_codes_say_what_is_wrong() {
		let (verifier, code) = sample_verifier("");
		let fault = |text: &str| verifier.check(text).unwrap_err();
		assert_eq!(fault(""), Fault::Incomplete);
		assert_eq!(fault("  \n"), Fault::Incomplete);
		assert_eq!(fault(&code[..60]), Fault::Incomplete);
		assert_eq!(fault("Partita Supporter"), Fault::Incomplete);
		assert_eq!(fault(&format!("{code}{code}")), Fault::TooLong);
		assert_eq!(fault(&format!("{code}7")), Fault::TooLong);
		assert_eq!(fault(&format!("{}U{}", &code[..40], &code[41..])), Fault::Characters);
		assert_eq!(fault("你好"), Fault::Characters);
		// 改一个字，签名就对不上。
		let last = if code.ends_with('7') { "8" } else { "7" };
		assert_eq!(fault(&format!("{}{last}", &code[..code.len() - 1])), Fault::Invalid);
		// 别的密钥签的。
		assert_eq!(Verifier::new(KEYS, "").check(&code).unwrap_err(), Fault::Invalid);
	}

	#[test]
	fn revoked_codes_are_refused() {
		for (list, wanted) in [("3/42", true), ("3/40-50  # 公开了", true), ("3/*", true), ("key 9", true), ("3/41\n4/42\nkey 1", false)] {
			let (verifier, code) = sample_verifier(list);
			assert_eq!(verifier.check(&code).err() == Some(Fault::Revoked), wanted, "{list}");
		}
		// 写错的行都不算。
		assert_eq!(Revoked::new("3\n/4\n0/1\n3/0\n3/5-4\nkey 0\nkey 300\n3/70000\n3/1 2"), Revoked::default());
	}

	#[test]
	fn activation_is_kept_in_the_folder() {
		let folder = std::env::temp_dir().join(format!("partita-sponsor-{}", std::process::id()));
		std::fs::create_dir_all(&folder).unwrap();
		let code = sample(&folder, 1, 7).unwrap();
		assert_eq!(current(&folder, true), None);
		assert_eq!(activate(&folder, "乱写的", true), Err(Refusal::Fault(Fault::Characters)));
		assert!(!folder.join(FILE_NAME).exists());
		let supporter = activate(&folder, &code, true).unwrap();
		assert_eq!(current(&folder, true), Some(supporter));
		// 平时只认内置的公钥。
		assert_eq!(current(&folder, false), None);
		assert_eq!(activate(&folder, "PARTITA-123", true), Err(Refusal::Fault(Fault::Incomplete)));
		assert_eq!(current(&folder, true), Some(supporter));
		std::fs::write(folder.join(FILE_NAME), r#"{"format":2,"code":"x"}"#).unwrap();
		assert_eq!(current(&folder, true), None);
		std::fs::remove_dir_all(&folder).unwrap();
	}
}
