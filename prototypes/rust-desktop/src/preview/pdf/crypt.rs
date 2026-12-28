//! 解开加密的 PDF。只管打开时不用密码的：要密码才能打开的，系统的渲染器也打不开。
//! 认得 RC4（第 2～4 版）、AES-128 和 AES-256（第 5、6 版）。

use std::rc::Rc;

use windows::Win32::Security::Cryptography::{
	BCRYPT_AES_CBC_ALG_HANDLE, BCRYPT_ALG_HANDLE, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_MD5_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_SHA384_ALG_HANDLE, BCRYPT_SHA512_ALG_HANDLE, BCryptDecrypt,
	BCryptDestroyKey, BCryptEncrypt, BCryptGenerateSymmetricKey, BCryptHash,
};

use super::file::File;
use super::syntax::{Dict, Object};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
	None,
	Rc4,
	Aes128,
	Aes256,
}

const PADDING: [u8; 32] = [
	0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

#[derive(Clone)]
pub struct Crypt {
	key: Vec<u8>,
	streams: Method,
	strings: Method,
}

fn hash<const N: usize>(algorithm: BCRYPT_ALG_HANDLE, data: &[u8]) -> [u8; N] {
	let mut out = [0; N];
	// 算不出来时密钥核对不上，当作打不开。
	let _ = unsafe { BCryptHash(algorithm, None, data, &mut out) };
	out
}

fn md5(data: &[u8]) -> [u8; 16] {
	hash(BCRYPT_MD5_ALG_HANDLE, data)
}

fn sha256(data: &[u8]) -> [u8; 32] {
	hash(BCRYPT_SHA256_ALG_HANDLE, data)
}

/// 按 AES-CBC 加密或者解密，长度须是 16 的倍数，不处理末尾的填充。
fn aes(key: &[u8], start: &[u8], data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
	let mut handle = BCRYPT_KEY_HANDLE::default();
	let (mut start, mut out, mut length) = (start.to_vec(), vec![0; data.len()], 0);
	unsafe {
		BCryptGenerateSymmetricKey(BCRYPT_AES_CBC_ALG_HANDLE, &mut handle, None, key, 0).ok().ok()?;
		let work = if encrypt { BCryptEncrypt } else { BCryptDecrypt };
		let done = work(handle, Some(data), None, Some(&mut start), Some(&mut out), &mut length, BCRYPT_FLAGS(0));
		let _ = BCryptDestroyKey(handle);
		done.is_ok().then_some(out)
	}
}

fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
	let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
	let mut j = 0u8;
	for i in 0..256 {
		j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
		state.swap(i, j.into());
	}
	let (mut i, mut j) = (0u8, 0u8);
	data.iter()
		.map(|b| {
			i = i.wrapping_add(1);
			j = j.wrapping_add(state[usize::from(i)]);
			state.swap(i.into(), j.into());
			b ^ state[usize::from(state[usize::from(i)].wrapping_add(state[usize::from(j)]))]
		})
		.collect()
}

/// 第 6 版算密钥的办法（ISO 32000-2 算法 2.B），密码是空的。
fn hardened(salt: &[u8]) -> Option<[u8; 32]> {
	let mut key = sha256(salt).to_vec();
	let mut round = 0;
	loop {
		let last = aes(&key[..16], &key[16..32], &key.repeat(64), true)?;
		key = match last[..16].iter().map(|&b| u32::from(b)).sum::<u32>() % 3 {
			0 => sha256(&last).to_vec(),
			1 => hash::<48>(BCRYPT_SHA384_ALG_HANDLE, &last).to_vec(),
			_ => hash::<64>(BCRYPT_SHA512_ALG_HANDLE, &last).to_vec(),
		};
		round += 1;
		if round >= 64 && i32::from(*last.last()?) <= round - 32 {
			return key.first_chunk().copied();
		}
	}
}

impl Crypt {
	/// 要密码，或者加密的办法不认识时为空。
	pub fn new(encrypt: &Dict, id: &[u8], file: &mut File) -> Option<Self> {
		if file.name(encrypt.get("Filter")).as_deref() != Some("Standard") {
			return None;
		}
		let mut number = |key: &str| file.number(encrypt.get(key));
		let version = number("V").unwrap_or(0.0) as i32;
		let revision = number("R").unwrap_or(2.0) as i32;
		let permissions = number("P").unwrap_or(0.0) as i64 as i32;
		let mut bits = number("Length").unwrap_or(if version >= 4 { 128.0 } else { 40.0 }) as i32;
		// 少数生成器把长度写成字节数。
		if (1..=16).contains(&bits) {
			bits *= 8;
		}
		let mut bytes = |key: &str| file.resolve(encrypt.get(key)).text().map(<[u8]>::to_vec).unwrap_or_default();
		let (owner, user, wrapped) = (bytes("O"), bytes("U"), bytes("UE"));
		let metadata = !matches!(file.resolve(encrypt.get("EncryptMetadata")), Object::Bool(false));
		let mut method = |key: &str| {
			if version < 4 {
				return Method::Rc4;
			}
			let Some(name) = file.name(encrypt.get(key)).filter(|name| &**name != "Identity") else {
				return Method::None;
			};
			let filter = file.dict(encrypt.get("CF")).and_then(|all| file.dict(all.get(&name)));
			match filter.and_then(|f| file.name(f.get("CFM"))).as_deref() {
				Some("V2") => Method::Rc4,
				Some("AESV2") => Method::Aes128,
				Some("AESV3") => Method::Aes256,
				_ => Method::None,
			}
		};
		let (streams, strings) = (method("StmF"), method("StrF"));
		if revision >= 5 {
			let derive = |salt: &[u8]| if revision == 5 { Some(sha256(salt)) } else { hardened(salt) };
			if user.len() < 48 || wrapped.len() < 32 || derive(&user[32..40])? != user[..32] {
				return None;
			}
			let key = aes(&derive(&user[40..48])?, &[0; 16], &wrapped[..32], false)?;
			return Some(Self { key, streams, strings });
		}
		let length = if revision == 2 { 5 } else { (bits / 8).clamp(5, 16) as usize };
		let mut input = PADDING.to_vec();
		input.extend(owner.iter().take(32));
		input.extend(permissions.to_le_bytes());
		input.extend(id);
		if revision >= 4 && !metadata {
			input.extend([0xFF; 4]);
		}
		let mut digest = md5(&input);
		if revision >= 3 {
			for _ in 0..50 {
				digest = md5(&digest[..length]);
			}
		}
		let key = digest[..length].to_vec();
		matches(&key, &user, revision, id).then_some(Self { key, streams, strings })
	}

	pub fn stream(&self, data: Vec<u8>, owner: (u32, u32)) -> Vec<u8> {
		self.apply(self.streams, data, owner)
	}

	/// 解开一个对象里的全部文字。
	pub fn strings(&self, value: Object, owner: (u32, u32)) -> Object {
		if self.strings == Method::None { value } else { self.within(value, owner, 0) }
	}

	fn within(&self, value: Object, owner: (u32, u32), depth: u32) -> Object {
		if depth > 32 {
			return value;
		}
		let deeper = |value: &Object| self.within(value.clone(), owner, depth + 1);
		match value {
			Object::Text(text) => Object::Text(self.apply(self.strings, text.to_vec(), owner).into()),
			Object::Array(array) => Object::Array(Rc::new(array.iter().map(deeper).collect())),
			Object::Dict(dict) => Object::Dict(Rc::new(Dict(dict.0.iter().map(|(key, value)| (key.clone(), deeper(value))).collect()))),
			other => other,
		}
	}

	fn apply(&self, method: Method, data: Vec<u8>, (number, generation): (u32, u32)) -> Vec<u8> {
		if method == Method::None {
			return data;
		}
		let mut key = self.key.clone();
		if method != Method::Aes256 {
			key.extend(&number.to_le_bytes()[..3]);
			key.extend(&generation.to_le_bytes()[..2]);
			if method == Method::Aes128 {
				key.extend(b"sAlT");
			}
			key = md5(&key)[..(self.key.len() + 5).min(16)].to_vec();
		}
		if method == Method::Rc4 {
			return rc4(&key, &data);
		}
		if data.len() < 32 {
			return Vec::new();
		}
		let (start, body) = data.split_at(16);
		let mut plain = aes(&key, start, &body[..body.len() / 16 * 16], false).unwrap_or_default();
		if let Some(&pad @ 1..=16) = plain.last() {
			plain.truncate(plain.len() - usize::from(pad));
		}
		plain
	}
}

/// 用空密码算出的密钥和文件里记的对不对得上（ISO 32000-1 算法 6），对不上就是设了打开密码。
fn matches(key: &[u8], user: &[u8], revision: i32, id: &[u8]) -> bool {
	if revision == 2 {
		return user.starts_with(&rc4(key, &PADDING));
	}
	let mut value = rc4(key, &md5(&[&PADDING, id].concat()));
	for round in 1..=19 {
		value = rc4(&key.iter().map(|k| k ^ round).collect::<Vec<_>>(), &value);
	}
	user.starts_with(&value)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::digest::hex;

	#[test]
	fn ciphers_match_the_standard_examples() {
		assert_eq!(hex(&rc4(b"Key", b"Plaintext")), "BBF316E8D940AF0AD3");
		assert_eq!(hex(&md5(b"abc")), "900150983CD24FB0D6963F7D28E17F72");
		// NIST SP 800-38A 的 CBC-AES128 第一块。
		let key: [u8; 16] = [0x2B, 0x7E, 0x15, 0x16, 0x28, 0xAE, 0xD2, 0xA6, 0xAB, 0xF7, 0x15, 0x88, 0x09, 0xCF, 0x4F, 0x3C];
		let start: [u8; 16] = std::array::from_fn(|i| i as u8);
		let plain = [0x6B, 0xC1, 0xBE, 0xE2, 0x2E, 0x40, 0x9F, 0x96, 0xE9, 0x3D, 0x7E, 0x11, 0x73, 0x93, 0x17, 0x2A];
		let secret = aes(&key, &start, &plain, true).unwrap();
		assert_eq!(hex(&secret), "7649ABAC8119B246CEE98E9B12E9197D");
		assert_eq!(aes(&key, &start, &secret, false).unwrap(), plain);
	}
}
