//! 校验值、随机数和数字签名，都用系统自带的。

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Cryptography::{
	BCRYPT_ALG_HANDLE, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
	CRYPT_STRING_BASE64, CryptStringToBinaryA,
};
use windows::Win32::Security::WinTrust::{
	WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_IGNORE, WTD_UI_NONE, WinVerifyTrust,
};
use windows::core::{HRESULT, HSTRING, PCWSTR};

fn digest(algorithm: BCRYPT_ALG_HANDLE, key: Option<&[u8]>, data: &[u8]) -> Option<[u8; 32]> {
	let mut out = [0; 32];
	unsafe { BCryptHash(algorithm, key, data, &mut out) }.is_ok().then_some(out)
}

pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
	digest(BCRYPT_SHA256_ALG_HANDLE, None, data)
}

/// 带密钥的校验值，没有密钥算不出来。
pub fn keyed(key: &[u8], data: &[u8]) -> Option<[u8; 32]> {
	digest(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), data)
}

/// 不能猜到的随机数。
pub fn random<const N: usize>() -> [u8; N] {
	let mut out = [0; N];
	let made = unsafe { BCryptGenRandom(None, &mut out, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
	assert!(made.is_ok(), "系统给不出随机数");
	out
}

pub fn hex(data: &[u8]) -> String {
	data.iter().map(|b| format!("{b:02X}")).collect()
}

/// 从 Base64 还原，写得不对就是空的。
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
	let mut size = 0;
	unsafe { CryptStringToBinaryA(text.as_bytes(), CRYPT_STRING_BASE64, None, &mut size, None, None) }.ok()?;
	let mut data = vec![0; size as usize];
	unsafe { CryptStringToBinaryA(text.as_bytes(), CRYPT_STRING_BASE64, Some(data.as_mut_ptr()), &mut size, None, None) }.ok()?;
	data.truncate(size as usize);
	Some(data)
}

/// 文件的数字签名有效，没有被改过。
pub fn signed(file: &Path) -> bool {
	verdict(file).is_ok()
}

/// 系统核对文件签名的结果。不联网查吊销。
pub fn verdict(file: &Path) -> HRESULT {
	let path = HSTRING::from(file);
	let mut subject = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(path.as_ptr()), ..Default::default() };
	let mut data = WINTRUST_DATA {
		cbStruct: size_of::<WINTRUST_DATA>() as u32,
		dwUIChoice: WTD_UI_NONE,
		fdwRevocationChecks: WTD_REVOKE_NONE,
		dwUnionChoice: WTD_CHOICE_FILE,
		Anonymous: WINTRUST_DATA_0 { pFile: &raw mut subject },
		dwStateAction: WTD_STATEACTION_IGNORE,
		dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
		..Default::default()
	};
	let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
	HRESULT(unsafe { WinVerifyTrust(HWND::default(), &raw mut action, (&raw mut data).cast()) })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn digests_match_the_standard_examples() {
		assert_eq!(hex(&sha256(b"abc").unwrap()), "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD");
		assert_eq!(hex(&sha256(b"").unwrap()), "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855");
		// RFC 4231 的第二个例子。
		assert_eq!(hex(&keyed(b"Jefe", b"what do ya want for nothing?").unwrap()), "5BDCC146BF60754E6A042426089575C75A003F089D2739839DEC58B964EC3843");
	}

	#[test]
	fn random_numbers_differ() {
		assert_ne!(random::<16>(), random::<16>());
	}

	#[test]
	fn only_signed_files_pass() {
		let own = std::env::current_exe().unwrap();
		assert!(!signed(&own));
		assert!(!signed(Path::new(r"C:\没有这个文件.exe")));
	}
}
