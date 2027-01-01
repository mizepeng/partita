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
	/// 版本信息里的产品名称和产品版本。
	product: String,
	version: String,
}

fn look(file: &Path) -> std::io::Result<Facts> {
	let (size, sha256) = digest_of(file)?;
	let described = tools::described(file).unwrap_or_default();
	Ok(Facts { size, sha256: hex(&sha256), verdict: digest::verdict(file), signer: signer(file), product: described.product.trim().to_owned(), version: described.version.trim().to_owned() })
}

/// 自动检查里的假安装包：第一行写着产品名称和版本，用 `/` 隔开，签名当作是好的。
fn look_at_fake(file: &Path) -> std::io::Result<Facts> {
	let (size, sha256) = digest_of(file)?;
	let text = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
	let (product, version) = text.lines().next().unwrap_or_default().split_once('/').unwrap_or_default();
	Ok(Facts { size, sha256: hex(&sha256), verdict: CERT_E_UNTRUSTEDROOT, signer: Some(sha1(PUBLISHER)), product: product.to_owned(), version: version.to_owned() })
}

/// 大小、摘要、签名、证书、产品名称和版本全都对得上才算好，不对时说是哪一样。没有清单可以对照的不看前两样。
///
/// 证书是自签名的，「根证书不受信任」也算签名完好，再看是不是随程序带着的那一张。两版用同一张证书，要靠产品名称分清。
fn judge(facts: &Facts, release: &Release) -> Result<(), &'static str> {
	if let Some(seal) = &release.seal {
		if facts.size != seal.size {
			return Err("大小不对");
		}
		if !seal.sha256.eq_ignore_ascii_case(&facts.sha256) {
			return Err("摘要不对");
		}
	}
	if !facts.verdict.is_ok() && facts.verdict != CERT_E_UNTRUSTEDROOT {
		return Err("签名无效");
	}
	if facts.signer != Some(sha1(PUBLISHER)) {
		return Err("不是发布用的证书签的");
	}
	if facts.product != release.version.edition().product() {
		return Err("产品名称不对");
	}
	if facts.version != release.version.to_string() {
		return Err("版本号不对");
	}
	Ok(())
}

/// `file` 是不是 `release` 这一版的安装包。`fake` 是自动检查，见 [`super::Rehearsal`]。
pub fn installer(file: &Path, release: &Release, fake: bool) -> std::io::Result<Result<(), &'static str>> {
	Ok(judge(&if fake { look_at_fake(file) } else { look(file) }?, release))
}

#[cfg(test)]
mod tests {
	use super::super::Seal;
	use super::*;
	use crate::edition::Version;

	fn release() -> Release {
		Release { version: Version(2, 0, 1), seal: Some(Seal { size: 3, sha256: "ab".repeat(32) }), ..Default::default() }
	}

	fn good() -> Facts {
		Facts { size: 3, sha256: "AB".repeat(32), verdict: CERT_E_UNTRUSTEDROOT, signer: Some(sha1(PUBLISHER)), product: "Partita Rust".into(), version: "2.0.1".into() }
	}

	/// 用真的安装包核对：自己那一版的收，另一版的冒充不了。两个文件由 `PARTITA_TEST_RUST` 和 `PARTITA_TEST_CLASSIC` 指明，只读，不运行。
	#[test]
	#[ignore = "要先打好两版签名的安装包"]
	fn real_installers_only_pass_as_their_own_edition() {
		let file = |name| std::path::PathBuf::from(std::env::var_os(name).expect("没有指明安装包"));
		let (rust, classic) = (file("PARTITA_TEST_RUST"), file("PARTITA_TEST_CLASSIC"));
		let numbered = |file: &Path| Version::exact(look(file).unwrap().version.trim()).unwrap();
		let release = |version| Release { version, ..Default::default() };
		let (new, old) = (numbered(&rust), numbered(&classic));
		assert_eq!([new, old].map(Version::edition), [crate::edition::Edition::Rust, crate::edition::Edition::Classic]);
		assert_eq!(installer(&rust, &release(new), false).unwrap(), Ok(()));
		assert_eq!(installer(&classic, &release(old), false).unwrap(), Ok(()));
		// 清单指着另一版的安装包，或者拿它顶替。
		assert_eq!(installer(&classic, &release(new), false).unwrap(), Err("产品名称不对"));
		assert_eq!(installer(&rust, &release(old), false).unwrap(), Err("产品名称不对"));
		// 改过一个字节就不收。
		let changed = std::env::temp_dir().join(format!("partita-changed-{}.exe", std::process::id()));
		let mut data = std::fs::read(&rust).unwrap();
		let middle = data.len() / 2;
		data[middle] ^= 1;
		std::fs::write(&changed, data).unwrap();
		let verdict = installer(&changed, &release(new), false).unwrap();
		std::fs::remove_file(&changed).unwrap();
		assert_eq!(verdict, Err("签名无效"));
	}

	#[test]
	fn everything_has_to_match() {
		assert_eq!(judge(&good(), &release()), Ok(()));
		assert_eq!(judge(&Facts { verdict: HRESULT(0), ..good() }, &release()), Ok(()));
		assert_eq!(judge(&Facts { size: 4, ..good() }, &release()), Err("大小不对"));
		assert_eq!(judge(&Facts { sha256: "AC".repeat(32), ..good() }, &release()), Err("摘要不对"));
		// `TRUST_E_BAD_DIGEST`，签名以后又改过。
		assert_eq!(judge(&Facts { verdict: HRESULT(0x8009_6010_u32 as i32), ..good() }, &release()), Err("签名无效"));
		assert_eq!(judge(&Facts { signer: Some([0; 20]), ..good() }, &release()), Err("不是发布用的证书签的"));
		assert_eq!(judge(&Facts { signer: None, ..good() }, &release()), Err("不是发布用的证书签的"));
		assert_eq!(judge(&Facts { version: "2.0.2".into(), ..good() }, &release()), Err("版本号不对"));
	}

	/// 同一张证书签的另一版、试用版和别的文件都不能冒充。
	#[test]
	fn the_other_edition_cannot_pose_as_this_one() {
		for product in ["Partita", "partita rust", "Partita Rust Preview", ""] {
			assert_eq!(judge(&Facts { product: product.into(), ..good() }, &release()), Err("产品名称不对"), "{product}");
		}
		let classic = Release { version: Version(1, 28, 0), seal: None, ..Default::default() };
		let facts = Facts { product: "Partita".into(), version: "1.28.0".into(), ..good() };
		// 备好的没有清单，不看大小和摘要，别的照样核对。
		assert_eq!(judge(&facts, &classic), Ok(()));
		assert_eq!(judge(&Facts { product: "Partita Rust".into(), ..facts }, &classic), Err("产品名称不对"));
	}

	#[test]
	fn a_file_nobody_signed_is_refused() {
		let own = std::env::current_exe().unwrap();
		assert_eq!(installer(&own, &Release { seal: None, ..release() }, false).unwrap(), Err("签名无效"));
	}

	#[test]
	fn the_publisher_can_be_read() {
		assert!(Key::Publisher.import().is_some());
		assert!(!stamped(&Key::Publisher, "甲", &[0; 384]));
	}
}
