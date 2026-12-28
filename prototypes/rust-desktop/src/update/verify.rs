//! 核对更新清单的签名，和下载好的安装包是不是作者签的那一份。

use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::CERT_E_UNTRUSTEDROOT;
use windows::Win32::Security::Cryptography::{
	BCRYPT_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALG_HANDLE, BCRYPT_RSAPUBLIC_BLOB, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALGORITHM, BCryptDestroyKey, BCryptHash,
	BCryptImportKeyPair, BCryptVerifySignature, CERT_CONTEXT, CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED, CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE,
	CMSG_SIGNER_CERT_INFO_PARAM, CRYPT_IMPORT_PUBLIC_KEY_FLAGS, CertCloseStore, CertCreateCertificateContext, CertFindCertificateInStore, CertFreeCertificateContext, CertGetNameStringW, CryptImportPublicKeyInfoEx2, CryptMsgClose,
	CryptMsgGetParam, CryptQueryObject, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows::core::{HRESULT, HSTRING};

use super::{Release, digest_of};
use crate::digest::{self, hex};
use crate::tools;

/// 发布用的证书，和正式版用同一份。
const PUBLISHER: &[u8] = include_bytes!("../../../../installer/MyDesktop.cer");

/// 用谁的公钥核对清单。
pub enum Key<'a> {
	Publisher,
	/// 自动检查现做的 RSA 公钥。
	Made(&'a [u8]),
}

struct Imported(BCRYPT_KEY_HANDLE);

impl Drop for Imported {
	fn drop(&mut self) {
		let _ = unsafe { BCryptDestroyKey(self.0) };
	}
}

impl Key<'_> {
	fn import(&self) -> Option<Imported> {
		let mut key = BCRYPT_KEY_HANDLE::default();
		unsafe {
			match self {
				Self::Publisher => {
					let certificate = CertCreateCertificateContext(X509_ASN_ENCODING, PUBLISHER);
					if certificate.is_null() {
						return None;
					}
					let made = CryptImportPublicKeyInfoEx2(X509_ASN_ENCODING, &raw const (*(*certificate).pCertInfo).SubjectPublicKeyInfo, CRYPT_IMPORT_PUBLIC_KEY_FLAGS(0), None, &mut key);
					let _ = CertFreeCertificateContext(Some(certificate));
					made.ok()?;
				}
				Self::Made(blob) => BCryptImportKeyPair(BCRYPT_RSA_ALG_HANDLE, None, BCRYPT_RSAPUBLIC_BLOB, &mut key, blob, 0).ok().ok()?,
			}
		}
		Some(Imported(key))
	}
}

/// 签名对不对得上 `text`：RSA、PKCS #1、SHA-256。
pub fn stamped(key: &Key, text: &str, signature: &[u8]) -> bool {
	let (Some(key), Some(hash)) = (key.import(), digest::sha256(text.as_bytes())) else {
		return false;
	};
	let padding = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
	unsafe { BCryptVerifySignature(key.0, Some((&raw const padding).cast()), &hash, signature, BCRYPT_PAD_PKCS1) }.is_ok()
}

fn sha1(data: &[u8]) -> [u8; 20] {
	fn digest(algorithm: BCRYPT_ALG_HANDLE, data: &[u8]) -> [u8; 20] {
		let mut out = [0; 20];
		let _ = unsafe { BCryptHash(algorithm, None, data, &mut out) };
		out
	}
	digest(BCRYPT_SHA1_ALG_HANDLE, data)
}

/// 签了这个文件的证书的指纹。
fn signer(file: &Path) -> Option<[u8; 20]> {
	certificate_of(file, |certificate| sha1(unsafe { std::slice::from_raw_parts(certificate.pbCertEncoded, certificate.cbCertEncoded as usize) }))
}

/// 签了这个文件的证书写的是谁。
pub fn publisher(file: &Path) -> Option<String> {
	certificate_of(file, |certificate| {
		let mut name = [0u16; 256];
		let length = unsafe { CertGetNameStringW(certificate, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut name)) } as usize;
		String::from_utf16_lossy(&name[..length.saturating_sub(1)])
	})
}

/// 看一眼签了这个文件的证书，只看里面写的，不管签名对不对。
fn certificate_of<T>(file: &Path, look: impl FnOnce(&CERT_CONTEXT) -> T) -> Option<T> {
	unsafe {
		let path = HSTRING::from(file);
		let (mut store, mut message) = (HCERTSTORE::default(), std::ptr::null_mut::<c_void>());
		CryptQueryObject(
			CERT_QUERY_OBJECT_FILE,
			path.as_ptr().cast(),
			CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
			CERT_QUERY_FORMAT_FLAG_BINARY,
			0,
			None,
			None,
			None,
			Some(&mut store),
			Some(&mut message),
			None,
		)
		.ok()?;
		let mut length = 0;
		let found = CryptMsgGetParam(message, CMSG_SIGNER_CERT_INFO_PARAM, 0, None, &mut length).ok().and_then(|()| {
			// 里面有指针，要对齐。
			let mut info = vec![0u64; (length as usize).div_ceil(8)];
			CryptMsgGetParam(message, CMSG_SIGNER_CERT_INFO_PARAM, 0, Some(info.as_mut_ptr().cast()), &mut length).ok()?;
			let certificate: *mut CERT_CONTEXT = CertFindCertificateInStore(store, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, CERT_FIND_SUBJECT_CERT, Some(info.as_ptr().cast::<CERT_INFO>().cast()), None);
			if certificate.is_null() {
				return None;
			}
			let seen = look(&*certificate);
			let _ = CertFreeCertificateContext(Some(certificate));
			Some(seen)
		});
		let _ = CryptMsgClose(Some(message));
		let _ = CertCloseStore(Some(store), 0);
		found
	}
}

/// 下载好的文件是什么样的。
#[derive(Debug, PartialEq)]
struct Facts {
	size: u64,
	/// 大写的十六进制。
	sha256: String,
	/// 系统核对签名的结果。
	verdict: HRESULT,
	signer: Option<[u8; 20]>,
	version: String,
}

fn look(file: &Path) -> std::io::Result<Facts> {
	let (size, sha256) = digest_of(file)?;
	Ok(Facts { size, sha256: hex(&sha256), verdict: digest::verdict(file), signer: signer(file), version: tools::described(file).map(|d| d.version.trim().to_owned()).unwrap_or_default() })
}

/// 大小、摘要、签名、证书和版本全都对得上才算好，不对时说是哪一样。
///
/// 证书是自签名的，「根证书不受信任」也算签名完好，再看是不是随程序带着的那一张。
fn judge(facts: &Facts, release: &Release) -> Result<(), &'static str> {
	if facts.size != release.size {
		return Err("大小不对");
	}
	if release.sha256.as_ref().is_some_and(|hash| !hash.eq_ignore_ascii_case(&facts.sha256)) {
		return Err("摘要不对");
	}
	if !facts.verdict.is_ok() && facts.verdict != CERT_E_UNTRUSTEDROOT {
		return Err("签名无效");
	}
	if facts.signer != Some(sha1(PUBLISHER)) {
		return Err("不是发布用的证书签的");
	}
	if facts.version != release.version.to_string() {
		return Err("版本号不对");
	}
	Ok(())
}

pub fn installer(file: &Path, release: &Release) -> std::io::Result<Result<(), &'static str>> {
	Ok(judge(&look(file)?, release))
}

#[cfg(test)]
mod tests {
	use super::super::Version;
	use super::*;

	fn release() -> Release {
		Release { version: Version(1, 26, 1), size: 3, sha256: Some("ab".repeat(32)), ..Default::default() }
	}

	fn good() -> Facts {
		Facts { size: 3, sha256: "AB".repeat(32), verdict: CERT_E_UNTRUSTEDROOT, signer: Some(sha1(PUBLISHER)), version: "1.26.1".into() }
	}

	#[test]
	fn everything_has_to_match() {
		assert_eq!(judge(&good(), &release()), Ok(()));
		assert_eq!(judge(&Facts { verdict: HRESULT(0), ..good() }, &release()), Ok(()));
		assert_eq!(judge(&good(), &Release { sha256: None, ..release() }), Ok(()));
		assert_eq!(judge(&Facts { size: 4, ..good() }, &release()), Err("大小不对"));
		assert_eq!(judge(&Facts { sha256: "AC".repeat(32), ..good() }, &release()), Err("摘要不对"));
		// `TRUST_E_BAD_DIGEST`，签名以后又改过。
		assert_eq!(judge(&Facts { verdict: HRESULT(0x8009_6010_u32 as i32), ..good() }, &release()), Err("签名无效"));
		assert_eq!(judge(&Facts { signer: Some([0; 20]), ..good() }, &release()), Err("不是发布用的证书签的"));
		assert_eq!(judge(&Facts { signer: None, ..good() }, &release()), Err("不是发布用的证书签的"));
		assert_eq!(judge(&Facts { version: "1.26.2".into(), ..good() }, &release()), Err("版本号不对"));
	}

	#[test]
	fn a_file_nobody_signed_is_refused() {
		let own = std::env::current_exe().unwrap();
		let size = std::fs::metadata(&own).unwrap().len();
		assert_eq!(installer(&own, &Release { size, sha256: None, ..release() }).unwrap(), Err("签名无效"));
	}

	#[test]
	fn the_publisher_can_be_read() {
		assert!(Key::Publisher.import().is_some());
		assert!(!stamped(&Key::Publisher, "甲", &[0; 384]));
	}
}
