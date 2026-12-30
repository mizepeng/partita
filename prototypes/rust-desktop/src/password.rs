//! 分区密码锁的密码。配置里只有「pbkdf2-sha256$迭代次数$盐$校验值」，不存明文，和 WPF 版的 `FenceLockPassword` 互相认得。

use windows::Win32::Security::Cryptography::{BCRYPT_HMAC_SHA256_ALG_HANDLE, BCryptDeriveKeyPBKDF2};

use crate::digest;
use crate::usage::{decode, encode};

const SCHEME: &str = "pbkdf2-sha256";
const ROUNDS: u64 = 200_000;

fn derive(password: &str, salt: &[u8], rounds: u64, length: usize) -> Option<Vec<u8>> {
	let mut out = vec![0; length];
	unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(password.as_bytes()), Some(salt), rounds, &mut out, 0) }.is_ok().then_some(out)
}

/// 存进配置的校验串，每次的盐都不同。
pub fn hash(password: &str) -> String {
	let salt = digest::random::<16>();
	let value = derive(password, &salt, ROUNDS, 32).expect("系统自带的算法");
	format!("{SCHEME}${ROUNDS}${}${}", encode(&salt), encode(&value))
}

/// 和存着的校验串对不对得上。校验串的格式不对时为空，这是配置被改坏了，不能当成密码错误。
pub fn verify(password: &str, stored: &str) -> Option<bool> {
	let parts: Vec<&str> = stored.split('$').collect();
	let [SCHEME, rounds, salt, value] = parts[..] else {
		return None;
	};
	let rounds = rounds.parse().ok().filter(|&r: &i32| r > 0)?;
	let (salt, value) = (decode(salt)?, decode(value).filter(|v| !v.is_empty())?);
	let made = derive(password, &salt, rounds as u64, value.len())?;
	// 每一位都比完，花的时间和差在哪里无关。
	Some(made.iter().zip(&value).fold(0, |different, (a, b)| different | (a ^ b)) == 0)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn matches_the_standard_example() {
		let value = derive("password", b"salt", 4096, 32).unwrap();
		assert_eq!(digest::hex(&value), "C5E478D59288C841AA530DB6845C4C8D962893A001CE4E11A4963873AA98134A");
	}

	/// 校验串用 WPF 版的 C# 源码生成。
	#[test]
	fn reads_what_the_old_version_wrote() {
		let stored = "pbkdf2-sha256$200000$AQIDBAUGBwgJCgsMDQ4PEA==$6j/VhuM7n+GwH8OHOFsBTB4clSeQbIo+R+Kz2AewpAc=";
		assert_eq!((verify("钥匙 Key#1", stored), verify("钥匙 key#1", stored)), (Some(true), Some(false)));
	}

	#[test]
	fn hashes_are_salted() {
		let (one, other) = (hash("甲"), hash("甲"));
		assert!(one != other && one.starts_with("pbkdf2-sha256$200000$"));
		assert_eq!((verify("甲", &one), verify("乙", &one), verify("", &other)), (Some(true), Some(false), Some(false)));
	}

	#[test]
	fn broken_records_are_not_wrong_passwords() {
		for stored in ["", "甲", "md5$1$AAAA$AAAA", "pbkdf2-sha256$0$AAAA$AAAA", "pbkdf2-sha256$-3$AAAA$AAAA", "pbkdf2-sha256$1$AAAA", "pbkdf2-sha256$1$A!AA$AAAA", "pbkdf2-sha256$1$AAAA$"] {
			assert_eq!(verify("甲", stored), None, "{stored}");
		}
	}
}
