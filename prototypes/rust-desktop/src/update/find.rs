//! 找最新的一版：Rust 版看自己的清单，换回经典版时看经典版的清单、备好的安装包和发行版页面。
//!
//! 清单由发布脚本用安装包的证书签名，只说版本、大小、摘要和召回的版本，不能指定下载地址和文件名。两版的签名开头不同，互相不能冒充。

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::Value;

use super::http::Client;
use super::verify::{self, Key};
use super::{Latest, Places, Rehearsal, Release, Seal, Trouble, client, notes, refused};
use crate::digest;
use crate::edition::{Edition, Version};
use crate::metrics::log;
use crate::text::{self, Language, settings as words};

/// 清单最多多少字节。
const MOST: u64 = 512 * 1024;

/// 镜像和 GitHub 上的清单几秒内要取到。
const PATIENCE: (u32, u32) = (6, 15);

/// 安装包最多多少字节。
pub const LARGEST: u64 = 200 * 1024 * 1024;

/// 一份清单里最多召回这么多个版本。
const MOST_RECALLED: usize = 100;

/// 到这一版为止的经典版不会保留 Rust 版的新设置，也没有换版本的功能，不能换过去。
const UNFIT: Version = Version(1, 27, 1);

/// 跳转后的地址里标签前面的一段。只认这一段，不认仓库名，仓库改名后照样找得到。
const TAG_MARK: &str = "/releases/tag/";

pub struct Finder<'a> {
	pub client: Client,
	pub places: Places,
	pub key: Key<'a>,
	pub current: Version,
	pub rehearsal: Option<&'a Rehearsal>,
}

/// 签过名的清单，字段都核对过。
#[derive(Debug, PartialEq)]
struct Manifest {
	version: Version,
	seal: Seal,
	recalled: Vec<Version>,
	changes: String,
}

/// 只有中文界面取更新内容，更新日志没有英文的。
fn shows_notes() -> bool {
	text::language() == Language::Chinese
}

/// 清单里签名盖住的文字，和发布脚本一致，不依赖 JSON 的排版。
fn payload(edition: Edition, number: &str, seal: &Seal, recalled: &[Version], changes: &str) -> String {
	let Seal { size, sha256 } = seal;
	match edition {
		Edition::Classic => format!("Partita/updates/v1\n{number}\n{size}\n{sha256}\n{changes}"),
		Edition::Rust => format!("Partita/rust/v1\n{number}\n{size}\n{sha256}\n{}\n{changes}", recalled.iter().map(Version::to_string).collect::<Vec<_>>().join(",")),
	}
}

/// 从小到大，不重复，都是 Rust 版，都不高于清单的版本。
fn recalled(list: &Value, newest: Version) -> Option<Vec<Version>> {
	let all = list.as_array().filter(|all| all.len() <= MOST_RECALLED)?;
	let all = all.iter().map(|item| item.as_str().and_then(Version::exact).filter(|v| v.edition() == Edition::Rust && *v <= newest)).collect::<Option<Vec<_>>>()?;
	all.is_sorted_by(|a, b| a < b).then_some(all)
}

impl Manifest {
	/// 读 `edition` 这一版的清单。说不过去时返回原因。
	fn read(edition: Edition, body: &[u8], key: &Key) -> Result<Self, &'static str> {
		const BAD: &str = "清单字段无效";
		let root: Value = serde_json::from_slice(body).map_err(|_| "清单格式无效")?;
		let word = |name: &str| root.get(name).and_then(Value::as_str).ok_or(BAD);
		let (number, sha256, changes) = (word("version")?, word("sha256")?, word("changelog")?);
		let size = root.get("size").and_then(Value::as_u64).filter(|size| (1..=LARGEST).contains(size)).ok_or(BAD)?;
		let version = Version::exact(number).filter(|v| v.edition() == edition).ok_or(BAD)?;
		// 经典版的清单没有写明摘要的大小写，也没有召回。
		let (plain, recalled) = match edition {
			Edition::Classic => (sha256.bytes().all(|b| b.is_ascii_hexdigit()), Vec::new()),
			Edition::Rust => (sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && !changes.contains('\r'), root.get("recalled").and_then(|list| recalled(list, version)).ok_or(BAD)?),
		};
		if sha256.len() != 64 || !plain || changes.trim().is_empty() {
			return Err(BAD);
		}
		let signature = digest::unbase64(word("signature")?).ok_or(BAD)?;
		let seal = Seal { size, sha256: sha256.to_owned() };
		if !verify::stamped(key, &payload(edition, number, &seal, &recalled, changes), &signature) {
			return Err("清单签名无效");
		}
		Ok(Self { version, seal, recalled, changes: changes.to_owned() })
	}
}

impl Finder<'_> {
	/// 取一份清单的内容。每一步各自有时限，加起来可能很久，所以另开线程，到时候就不等了。
	fn fetch(url: &str, seconds: u32) -> Result<Vec<u8>, Trouble> {
		let (sender, receiver) = channel();
		let url = url.to_owned();
		std::thread::spawn(move || {
			let failed = |error: windows::core::Error| Trouble::Failed(error.message());
			let body = client().map_err(failed).and_then(|client| {
				let answer = client.get(&url, "Cache-Control: no-cache\r\nAccept: application/json\r\n", seconds).map_err(failed)?;
				match answer.status {
					// 镜像没有开放匿名读取时，文件不存在也回答 403。
					403 | 404 => Err(Trouble::Missing),
					_ if answer.ok() => answer.body(MOST).map_err(|error| Trouble::Failed(error.to_string())),
					_ => Err(Trouble::Failed(refused(&answer))),
				}
			});
			let _ = sender.send(body);
		});
		receiver.recv_timeout(Duration::from_secs(seconds.into())).unwrap_or_else(|_| Err(Trouble::Failed(words::timed_out().to_owned())))
	}

	/// 先看镜像，再看 GitHub 上固定标签 `rust` 的预发布。比自己还旧的说明那一处没有跟上，接着看下一处。
	///
	/// 都没有可用的时，有没通过核对的先说它，再说还没有发布，最后才是连不上。
	pub fn latest(&self) -> Result<Latest, Trouble> {
		let mirror = self.places.mirror.as_ref().map(|base| (format!("{base}/releases/rust/latest.json"), true));
		let places = mirror.into_iter().chain([(format!("{}/releases/download/rust/latest.json", self.places.web), false)]);
		let (mut best, mut troubles): (Option<(Manifest, bool)>, Vec<Trouble>) = (None, Vec::new());
		for (url, mirrored) in places {
			let found = Self::fetch(&url, if mirrored { PATIENCE.0 } else { PATIENCE.1 }).and_then(|body| {
				Manifest::read(Edition::Rust, &body, &self.key).map_err(|reason| {
					log(format_args!("{url} 没有通过核对：{reason}"));
					Trouble::Refused
				})
			});
			match found {
				Ok(manifest) => {
					log(format_args!("{url} 上最新的是 Rust 版 {}", manifest.version));
					let enough = manifest.version >= self.current;
					if best.as_ref().is_none_or(|(known, _)| known.version < manifest.version) {
						best = Some((manifest, mirrored));
					}
					if enough {
						break;
					}
				}
				Err(trouble) => {
					log(format_args!("从 {url} 取不到 Rust 版的清单：{trouble:?}"));
					troubles.push(trouble);
				}
			}
		}
		let Some((manifest, mirrored)) = best else {
			return Err(worst(troubles));
		};
		let Manifest { version, seal, recalled, changes } = manifest;
		let notes = if shows_notes() && version > self.current { notes::from_changelog(&changes, self.current, version) } else { Some(String::new()) };
		let release = Release { version, notes, seal: Some(seal), mirrored };
		Ok(Latest { recalled: recalled.contains(&self.current), paused: recalled.contains(&version), release })
	}

	/// 能换回去的经典版：清单上最新的，取不到就用备好的，再不行看发行版页面。`spare` 是先看备好的。
	pub fn classic(&self, folder: &Path, spare: bool) -> Result<Release, Trouble> {
		if let Some(found) = spare.then(|| self.spare(folder)).flatten() {
			return Ok(found);
		}
		let mut troubles = Vec::new();
		if let Some(base) = &self.places.mirror {
			let url = format!("{base}/releases/latest.json");
			let found = Self::fetch(&url, PATIENCE.0).and_then(|body| {
				Manifest::read(Edition::Classic, &body, &self.key).map_err(|reason| {
					log(format_args!("{url} 没有通过核对：{reason}"));
					Trouble::Refused
				})
			});
			match found {
				Ok(manifest) if manifest.version > UNFIT => {
					log(format_args!("{url} 上最新的是经典版 {}", manifest.version));
					return Ok(Release { version: manifest.version, notes: Some(String::new()), seal: Some(manifest.seal), mirrored: true });
				}
				Ok(manifest) => troubles.push(Trouble::Old(manifest.version)),
				Err(trouble) => troubles.push(trouble),
			}
			log(format_args!("经典版的清单用不上：{:?}", troubles.last()));
		}
		if let Some(found) = (!spare).then(|| self.spare(folder)).flatten() {
			return Ok(found);
		}
		match self.classic_page() {
			Ok(version) if version > UNFIT => Ok(Release { version, notes: Some(String::new()), seal: None, mirrored: false }),
			Ok(version) => Err(worst(troubles.into_iter().chain([Trouble::Old(version)]).collect())),
			Err(reason) => {
				log(format_args!("从发行版页面也没找到经典版：{reason}"));
				Err(worst(troubles.into_iter().chain([Trouble::Failed(reason)]).collect()))
			}
		}
	}

	/// 备好的经典版安装包，签名、产品名称和版本都对得上的里面最新的一份。没有清单可以对照大小和摘要。
	pub fn spare(&self, folder: &Path) -> Option<Release> {
		let named = |name: &str| name.strip_prefix(Edition::Classic.prefix())?.strip_suffix(".exe").and_then(Version::exact).filter(|v| v.edition() == Edition::Classic && *v > UNFIT);
		let mut all: Vec<Version> = std::fs::read_dir(folder).ok()?.flatten().filter_map(|f| named(f.file_name().to_str()?)).collect();
		all.sort();
		all.into_iter().rev().map(|version| Release { version, notes: Some(String::new()), seal: None, mirrored: false }).find(|release| {
			let verdict = verify::installer(&folder.join(release.version.installer()), release, self.rehearsal.is_some_and(|r| r.fake));
			let good = matches!(verdict, Ok(Ok(())));
			log(format_args!("备好的经典版 {}{}", release.version, if good { "可以用".to_owned() } else { format!("不能用：{verdict:?}") }));
			good
		})
	}

	/// 发行版页面跳转到最新的经典版，版本号取自跳转后的地址。不占接口每小时 60 次的匿名额度。
	fn classic_page(&self) -> Result<Version, String> {
		let answer = self.client.get(&format!("{}/releases/latest", self.places.web), "", PATIENCE.1).map_err(|error| error.message())?;
		if !answer.ok() {
			return Err(refused(&answer));
		}
		let version = tagged(&answer.url).ok_or_else(|| format!("发行版页面跳转到了意料之外的地址：{}", answer.url))?;
		log(format_args!("发行版页面上最新的经典版是 {version}"));
		Ok(version)
	}
}

/// 几处都没有可用的清单时说哪一种。
fn worst(troubles: Vec<Trouble>) -> Trouble {
	let rank = |trouble: &Trouble| match trouble {
		Trouble::Refused => 0,
		Trouble::Old(_) => 1,
		Trouble::Missing => 2,
		Trouble::Failed(_) => 3,
	};
	troubles.into_iter().min_by_key(rank).unwrap_or(Trouble::Missing)
}

/// 从发行版页面跳转后的地址里取经典版的版本，标签要正好是 `v1.x.y`。
fn tagged(url: &str) -> Option<Version> {
	let path = url.split(['?', '#']).next()?;
	let at = path.to_ascii_lowercase().find(TAG_MARK)?;
	Version::exact(path[at + TAG_MARK.len()..].strip_prefix('v')?).filter(|v| v.edition() == Edition::Classic)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 和约定第 2 节的例子一字不差。
	#[test]
	fn the_signed_text_matches_the_agreement() {
		let seal = Seal { size: 5, sha256: "ab".repeat(32) };
		let hash = "ab".repeat(32);
		assert_eq!(payload(Edition::Rust, "2.0.1", &seal, &[Version(2, 0, 0)], "日志"), format!("Partita/rust/v1\n2.0.1\n5\n{hash}\n2.0.0\n日志"));
		assert_eq!(payload(Edition::Rust, "2.0.1", &seal, &[], "日志"), format!("Partita/rust/v1\n2.0.1\n5\n{hash}\n\n日志"));
		assert_eq!(payload(Edition::Rust, "2.1.0", &seal, &[Version(2, 0, 0), Version(2, 0, 3)], "日志"), format!("Partita/rust/v1\n2.1.0\n5\n{hash}\n2.0.0,2.0.3\n日志"));
		assert_eq!(payload(Edition::Classic, "1.28.0", &seal, &[], "日志"), format!("Partita/updates/v1\n1.28.0\n5\n{hash}\n日志"));
	}

	/// 核对发布脚本演练时签出来的清单，文件由 `PARTITA_TEST_MANIFEST` 指明，见 `installer/Test-PublishInstaller.ps1`。
	#[test]
	#[ignore = "要先跑发布的离线演练"]
	fn reads_what_the_publish_script_signs() {
		let body = std::fs::read(std::env::var_os("PARTITA_TEST_MANIFEST").expect("没有指明清单")).unwrap();
		let manifest = Manifest::read(Edition::Rust, &body, &Key::Publisher).unwrap();
		assert_eq!(manifest.version.edition(), Edition::Rust);
		assert_eq!(Manifest::read(Edition::Classic, &body, &Key::Publisher).map(|_| ()), Err("清单字段无效"));
		let changed = String::from_utf8(body).unwrap().replacen("格律", "别的", 1);
		assert_eq!(Manifest::read(Edition::Rust, changed.as_bytes(), &Key::Publisher).map(|_| ()), Err("清单签名无效"));
	}

	#[test]
	fn a_manifest_needs_every_field() {
		let read = |edition: Edition, change: &dyn Fn(&mut Value)| {
			let number = if edition == Edition::Rust { "2.0.1" } else { "1.28.0" };
			let mut root = serde_json::json!({ "version": number, "size": 5, "sha256": "ab".repeat(32), "recalled": ["2.0.0"], "changelog": "## 2.0.1\n- 修复：甲", "signature": "AAAA" });
			change(&mut root);
			Manifest::read(edition, &serde_json::to_vec(&root).unwrap(), &Key::Publisher).unwrap_err()
		};
		// 字段都对，只差签名。不认识的字段不管。
		assert_eq!(read(Edition::Rust, &|_| {}), "清单签名无效");
		assert_eq!(read(Edition::Rust, &|root| root["以后才有的"] = 1.into()), "清单签名无效");
		assert_eq!(read(Edition::Classic, &|root| _ = root.as_object_mut().unwrap().remove("recalled")), "清单签名无效");
		let bad = "清单字段无效";
		for (name, value) in [
			("version", "1.28.0"),
			("version", "2.0"),
			("version", "v2.0.1"),
			("version", "2.0.01"),
			("sha256", "ab"),
			("sha256", &"AB".repeat(32)),
			("changelog", " "),
			("changelog", "## 2.0.1\r\n- 修复：甲"),
			("signature", "不是"),
			("recalled", "2.0.0"),
			("size", "5"),
		] {
			assert_eq!(read(Edition::Rust, &|root| root[name] = value.into()), bad, "{name} 是 {value}");
		}
		assert_eq!(read(Edition::Classic, &|root| root["version"] = "2.0.1".into()), bad);
		for size in [0, LARGEST + 1] {
			assert_eq!(read(Edition::Rust, &|root| root["size"] = size.into()), bad);
		}
		for name in ["version", "size", "sha256", "recalled", "changelog", "signature"] {
			assert_eq!(read(Edition::Rust, &|root| _ = root.as_object_mut().unwrap().remove(name)), bad, "没有 {name}");
		}
		assert_eq!(Manifest::read(Edition::Rust, b"<html>", &Key::Publisher), Err("清单格式无效"));
	}

	#[test]
	fn recalled_versions_are_in_order() {
		let list = |all: &[&str]| recalled(&serde_json::json!(all), Version(2, 1, 0));
		assert_eq!(list(&[]), Some(Vec::new()));
		assert_eq!(list(&["2.0.0", "2.0.10", "2.1.0"]), Some(vec![Version(2, 0, 0), Version(2, 0, 10), Version(2, 1, 0)]));
		for wrong in [&["2.0.1", "2.0.0"][..], &["2.0.0", "2.0.0"], &["2.1.1"], &["1.28.0"], &["2.0"], &["v2.0.0"]] {
			assert_eq!(list(wrong), None, "{wrong:?}");
		}
		assert_eq!(recalled(&serde_json::json!([2]), Version(2, 1, 0)), None);
		let many: Vec<String> = (0..=MOST_RECALLED).map(|i| format!("2.0.{i}")).collect();
		assert_eq!(recalled(&serde_json::json!(many), Version(2, 1, 0)), None);
		assert!(recalled(&serde_json::json!(many[1..]), Version(2, 1, 0)).is_some());
	}

	#[test]
	fn only_classic_release_pages_count() {
		assert_eq!(tagged("https://github.com/mizepeng/partita/releases/tag/v1.28.0"), Some(Version(1, 28, 0)));
		// 仓库改过名也找得到。
		assert_eq!(tagged("https://github.com/别人/新名字/Releases/Tag/v1.28.3?a=b"), Some(Version(1, 28, 3)));
		for other in ["https://github.com/mizepeng/partita/releases", "https://github.com/login", "https://github.com/a/b/releases/tag/v1.2.3/../x", "https://github.com/a/b/releases/tag/rust-v2.0.0", "https://github.com/a/b/releases/tag/v2.0.0"] {
			assert_eq!(tagged(other), None, "{other}");
		}
	}

	/// 约定第 2 节「怎样算还没有发布」的次序。
	#[test]
	fn the_most_telling_trouble_is_reported() {
		let failed = || Trouble::Failed("连不上".into());
		assert_eq!(worst(vec![failed(), Trouble::Missing, Trouble::Refused]), Trouble::Refused);
		assert_eq!(worst(vec![failed(), Trouble::Missing]), Trouble::Missing);
		assert_eq!(worst(vec![failed(), failed()]), failed());
		assert_eq!(worst(vec![Trouble::Missing, Trouble::Old(UNFIT)]), Trouble::Old(UNFIT));
	}
}
