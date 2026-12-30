//! 给 Pulse 装格律自带的预览插件。规则与 WPF 版 `Core/PulseExtension.cs` 一致。
//!
//! 只装打包在程序里的那一个，按 Pulse 1.0.62 存放本地插件的格式做首次安装，不管别的插件、升级、签名策略和重启。
//! 只要有一处和预想的不一样，就让用户自己导入。

use std::fs::File;
use std::io::{Cursor, Error, ErrorKind, Read, Result, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use windows::Win32::Storage::FileSystem::{
	FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::core::HSTRING;

use super::{find, stand_in};
use crate::preview::zip::Zip;
use crate::{digest, text};

/// 导出时叫什么。
pub const FILE: &str = "Partita.PulsePreview.pulse-ext";

const ID: &str = "partita.preview";
const LIBRARY: &str = "Partita.PulsePreview.dll";

/// 会用同样的格式存放插件的版本。
const VERSION: &str = "1.0.62";

/// 清单和登记表最大这么多字节。
const LIST: usize = 64 * 1024;
const MOST: usize = 32;

/// 打包时带上的插件，没带的是空的。
static BUNDLED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pulse-ext"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extension {
	/// 没有带插件，或者没找到 Pulse。
	Unknown,
	/// 可以由格律装上。
	Installable,
	Enabled,
	Disabled,
	/// 要用户自己处理。
	Manual,
}

fn broken() -> Error {
	ErrorKind::InvalidData.into()
}

fn hash(data: &[u8]) -> Result<String> {
	digest::sha256(data).map(|d| digest::hex(&d).to_ascii_lowercase()).ok_or_else(broken)
}

/// 插件包里的内容。
struct Package {
	name: String,
	manifest: Vec<u8>,
	/// 清单和程序的校验值，存放时用来当文件名。
	revision: String,
	library: Vec<u8>,
	digest: String,
}

impl Package {
	fn read(data: &[u8]) -> Result<Self> {
		let mut zip = Zip::open(Cursor::new(data), data.len() as u64)?.filter(|z| z.parts.len() == 3).ok_or_else(broken)?;
		let mut part = |name: &str, limit: usize| zip.read(name, limit).and_then(|data| if data.is_empty() { Err(broken()) } else { Ok(data) });
		let facts: Value = serde_json::from_slice(&part("package.json", 16 * 1024)?)?;
		let manifest = part("manifest.json", LIST)?;
		let library = part(LIBRARY, 4 << 20)?;
		let own: Value = serde_json::from_slice(&manifest)?;
		let (revision, digest) = (hash(&manifest)?, hash(&library)?);
		let expected = [
			facts["id"] == ID,
			facts["format"] == "pulse-extension-local",
			facts["formatVersion"] == 2,
			facts["manifestSha256"] == revision.as_str(),
			facts["native"]["sha256"] == digest.as_str(),
			own["id"] == ID,
			own["activation"] == "startup",
			own["resources"].as_array().is_some_and(Vec::is_empty),
			own["native"]["library"] == LIBRARY,
			own["native"]["architecture"] == "windows-x64",
			own["native"]["sha256"] == digest.as_str(),
		];
		let name = own["name"].as_str().filter(|_| expected.iter().all(|&e| e)).ok_or_else(broken)?.to_owned();
		Ok(Self { name, manifest, revision, library, digest })
	}
}

/// 带着的插件包，没带就没有。
fn bundle() -> Option<&'static [u8]> {
	static GIVEN: OnceLock<Vec<u8>> = OnceLock::new();
	// 自动检查用它自己拼的一个。
	let data = stand_in::folder().map_or(BUNDLED, |folder| GIVEN.get_or_init(|| std::fs::read(folder.join(FILE)).unwrap_or_default()));
	(!data.is_empty()).then_some(data)
}

pub fn available() -> bool {
	bundle().is_some()
}

/// Pulse 登记插件的表。多一个字段、少一个字段、有重复的都不认。
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Registry {
	format_version: u32,
	packages: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
	id: String,
	name: String,
	enabled: bool,
	active_revision: String,
	#[serde(default, deserialize_with = "given", skip_serializing_if = "Option::is_none")]
	previous_revision: Option<String>,
}

/// 可以不写，写了就不能是空的。
fn given<'a, D: Deserializer<'a>>(from: D) -> std::result::Result<Option<String>, D::Error> {
	String::deserialize(from).map(Some)
}

impl Registry {
	fn load(root: &Path) -> Result<Self> {
		let path = root.join("registry.json");
		if !exists(&path, false)? {
			return Ok(Self { format_version: 1, packages: Vec::new() });
		}
		let registry: Self = serde_json::from_slice(&read(&path, LIST)?)?;
		let revision = |r: &str| r.len() == 64 && r.bytes().all(|b| b.is_ascii_hexdigit());
		let mut ids = std::collections::HashSet::new();
		let fine = registry.packages.iter().all(|p| {
			!p.name.is_empty() && !p.id.is_empty() && ids.insert(text::fold(&p.id)) && revision(&p.active_revision) && p.previous_revision.as_deref().is_none_or(revision)
		});
		if registry.format_version == 1 && registry.packages.len() <= MOST && fine { Ok(registry) } else { Err(broken()) }
	}
}

/// 有没有这个文件或者文件夹。类型不对、是链接的都算出错，读不到也不当成没有。
fn exists(path: &Path, folder: bool) -> Result<bool> {
	match std::fs::symlink_metadata(path) {
		Ok(found) => {
			let attributes = found.file_attributes();
			let right = attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 && (attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0) == folder;
			if right { Ok(true) } else { Err(broken()) }
		}
		Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
		Err(error) => Err(error),
	}
}

/// 只在本机的硬盘上，一路上的文件夹都不是链接。
fn check_root(root: &Path) -> Result<()> {
	let Some(Component::Prefix(drive)) = root.components().next() else {
		return Err(broken());
	};
	let Prefix::Disk(letter) = drive.kind() else {
		return Err(broken());
	};
	if !root.is_absolute() || unsafe { GetDriveTypeW(&HSTRING::from(format!("{}:\\", char::from(letter)))) } != DRIVE_FIXED {
		return Err(broken());
	}
	root.ancestors().try_for_each(|folder| exists(folder, true).map(|_| ()))
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
	let mut data = Vec::new();
	File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path)?.take(limit as u64 + 1).read_to_end(&mut data)?;
	if data.len() > limit { Err(broken()) } else { Ok(data) }
}

fn matches(folder: &Path, name: &str, data: &[u8]) -> Result<bool> {
	let path = folder.join(name);
	Ok(exists(&path, false)? && read(&path, data.len()).is_ok_and(|found| found == data))
}

/// Pulse 的插件存放在哪里。
fn store() -> Option<PathBuf> {
	let local = stand_in::folder().map(Path::to_owned).or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))?;
	Some(local.join("Pulse").join("extensions"))
}

/// 是认得的版本，本程序也没有提升过。提升以后写的文件归管理员，Pulse 自己可能改不了。
fn supported(program: &Path) -> bool {
	stand_in::folder().is_some() || find::described(program).is_some_and(|d| d.product == "Pulse" && d.company == "Pulse Project" && d.version == VERSION) && !crate::app::elevated()
}

/// 插件现在怎么样。`program` 是 Pulse 装在哪里。
pub fn inspect(program: Option<&Path>) -> Extension {
	let (Some(data), Some(program)) = (bundle(), program) else {
		return Extension::Unknown;
	};
	let look = || {
		let root = store().filter(|_| supported(program)).ok_or_else(broken)?;
		inspect_store(&root, &Package::read(data)?)
	};
	look().unwrap_or(Extension::Manual)
}

fn inspect_store(root: &Path, package: &Package) -> Result<Extension> {
	check_root(root)?;
	let registry = Registry::load(root)?;
	let (versions, binaries) = (root.join("versions"), root.join("binaries"));
	exists(&versions, true)?;
	exists(&binaries, true)?;
	if let Some(entry) = registry.packages.iter().find(|p| text::same(&p.id, ID)) {
		let same = entry.active_revision == package.revision
			&& entry.name == package.name
			&& matches(&versions, &format!("{}.json", package.revision), &package.manifest)?
			&& matches(&binaries, &format!("{}.dll", package.digest), &package.library)?;
		return Ok(match (same, entry.enabled) {
			(false, _) => Extension::Manual,
			(true, true) => Extension::Enabled,
			(true, false) => Extension::Disabled,
		});
	}
	// 有签名策略的，要用户自己决定信不信任。
	let signed = exists(&root.join("signature-policy.json"), false)? || exists(&versions.join(format!("{}.sig.json", package.revision)), false)?;
	Ok(if registry.packages.len() >= MOST || signed { Extension::Manual } else { Extension::Installable })
}

/// 装上并且启用。`program` 是 Pulse 装在哪里。
pub fn install(program: &Path) -> Result<()> {
	let data = bundle().filter(|_| supported(program)).ok_or(ErrorKind::Unsupported)?;
	install_fresh(&store().ok_or(ErrorKind::NotFound)?, &Package::read(data)?)
}

/// 先写内容固定的文件，最后才换登记表，中途出错不影响 Pulse 已有的插件。
fn install_fresh(root: &Path, package: &Package) -> Result<()> {
	let ready = |root: &Path| if inspect_store(root, package)? == Extension::Installable { Ok(()) } else { Err(Error::from(ErrorKind::AlreadyExists)) };
	ready(root)?;
	std::fs::create_dir_all(root)?;
	check_root(root)?;
	// 和 Pulse 用同一把锁，它正在改就不等。
	let gate = root.join(".registry.lock");
	exists(&gate, false)?;
	let gate = File::options().read(true).write(true).create(true).truncate(false).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0).open(gate)?;
	gate.try_lock()?;
	ready(root)?;
	let mut registry = Registry::load(root)?;
	registry.packages.push(Entry { id: ID.to_owned(), name: package.name.clone(), enabled: true, active_revision: package.revision.clone(), previous_revision: None });
	let list = serde_json::to_vec(&registry)?;
	if list.len() > LIST {
		return Err(broken());
	}
	publish(&root.join("binaries"), &format!("{}.dll", package.digest), &package.library, false)?;
	publish(&root.join("versions"), &format!("{}.json", package.revision), &package.manifest, false)?;
	publish(root, "registry.json", &list, true)
}

/// 写到旁边的临时文件，写完再一次换过去。
fn publish(folder: &Path, name: &str, data: &[u8], replace: bool) -> Result<()> {
	std::fs::create_dir_all(folder)?;
	exists(folder, true)?;
	let target = folder.join(name);
	if exists(&target, false)? && !replace {
		return if matches(folder, name, data)? { Ok(()) } else { Err(broken()) };
	}
	let temporary = folder.join(format!("{}.tmp", digest::hex(&digest::random::<16>())));
	let written = (|| {
		let mut file = File::create_new(&temporary)?;
		file.write_all(data)?;
		file.sync_all()?;
		drop(file);
		let flags = if replace { MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING } else { MOVEFILE_WRITE_THROUGH };
		unsafe { MoveFileExW(&HSTRING::from(temporary.as_path()), &HSTRING::from(target.as_path()), flags) }?;
		Ok(())
	})();
	if written.is_err() {
		let _ = std::fs::remove_file(&temporary);
	}
	written
}

/// 存成文件，让用户自己导入。已经有同名的就不覆盖。
pub fn export(to: &Path) -> Result<()> {
	File::create_new(to)?.write_all(bundle().ok_or(ErrorKind::NotFound)?)
}

/// 自动检查用的插件包，程序是假的，其余和真的一样。
pub fn sample() -> Vec<u8> {
	pack(b"not a real library", |_| {})
}

fn pack(library: &[u8], change: impl Fn(&mut Value)) -> Vec<u8> {
	let digest = hash(library).unwrap_or_default();
	let mut manifest = serde_json::json!({
		"id": ID, "name": "格律预览", "activation": "startup", "resources": [],
		"native": { "library": LIBRARY, "architecture": "windows-x64", "sha256": digest },
	});
	change(&mut manifest);
	let manifest = manifest.to_string().into_bytes();
	let facts = serde_json::json!({
		"id": ID, "format": "pulse-extension-local", "formatVersion": 2,
		"manifestSha256": hash(&manifest).unwrap_or_default(), "native": { "sha256": digest },
	});
	crate::preview::zip::pack(&[("package.json", facts.to_string().as_bytes()), ("manifest.json", &manifest), (LIBRARY, library)])
}

#[cfg(test)]
mod tests {
	use super::*;

	struct Folder(PathBuf);

	impl Folder {
		fn new(name: &str) -> Self {
			Self(std::env::temp_dir().join(format!("partita-pulse-{}-{name}", std::process::id())))
		}
	}

	impl Drop for Folder {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	#[test]
	fn a_package_is_checked() {
		let package = Package::read(&sample()).unwrap();
		assert_eq!((package.name.as_str(), package.library.as_slice()), ("格律预览", &b"not a real library"[..]));
		assert!(Package::read(&pack(b"x", |m| m["activation"] = "manual".into())).is_err());
		assert!(Package::read(&pack(b"x", |m| m["resources"] = serde_json::json!(["多的"]))).is_err());
		assert!(Package::read(&pack(b"x", |m| m["native"]["sha256"] = "0".repeat(64).into())).is_err());
		assert!(Package::read(b"").is_err());
	}

	#[test]
	fn a_fresh_install_can_be_read_back() {
		let (folder, package) = (Folder::new("fresh"), Package::read(&sample()).unwrap());
		let root = folder.0.join("extensions");
		assert_eq!(inspect_store(&root, &package).unwrap(), Extension::Installable);
		install_fresh(&root, &package).unwrap();
		assert_eq!(inspect_store(&root, &package).unwrap(), Extension::Enabled);
		assert_eq!(install_fresh(&root, &package).unwrap_err().kind(), ErrorKind::AlreadyExists);
		let list = std::fs::read_to_string(root.join("registry.json")).unwrap();
		assert_eq!(serde_json::from_str::<Value>(&list).unwrap()["packages"][0]["id"], ID);
		assert!(!std::fs::read_dir(&root).unwrap().any(|f| f.unwrap().path().extension().is_some_and(|e| e == "tmp")));
		// 用户在 Pulse 里停用了。
		std::fs::write(root.join("registry.json"), list.replace("true", "false")).unwrap();
		assert_eq!(inspect_store(&root, &package).unwrap(), Extension::Disabled);
		// 装着的是别的版本。
		assert_eq!(inspect_store(&root, &Package::read(&pack(b"other", |_| {})).unwrap()).unwrap(), Extension::Manual);
		// 文件被改过。
		std::fs::write(root.join("binaries").join(format!("{}.dll", package.digest)), b"changed").unwrap();
		assert_eq!(inspect_store(&root, &package).unwrap(), Extension::Manual);
	}

	#[test]
	fn other_extensions_are_kept() {
		let (folder, package) = (Folder::new("kept"), Package::read(&sample()).unwrap());
		std::fs::create_dir_all(&folder.0).unwrap();
		let other = format!(r#"{{"formatVersion":1,"packages":[{{"id":"other","name":"别的","enabled":false,"activeRevision":"{0}","previousRevision":"{0}"}}]}}"#, "a1".repeat(32));
		std::fs::write(folder.0.join("registry.json"), &other).unwrap();
		install_fresh(&folder.0, &package).unwrap();
		let list: Value = serde_json::from_slice(&std::fs::read(folder.0.join("registry.json")).unwrap()).unwrap();
		assert_eq!(list["packages"][0], serde_json::from_str::<Value>(&other).unwrap()["packages"][0]);
		assert_eq!(list["packages"][1]["id"], ID);
	}

	#[test]
	fn anything_unexpected_is_left_alone() {
		let package = Package::read(&sample()).unwrap();
		let entry = |id: &str, more: &str| format!(r#"{{"id":"{id}","name":"别的","enabled":true,"activeRevision":"{}"{more}}}"#, "0".repeat(64));
		let list = |entries: &[String]| format!(r#"{{"formatVersion":1,"packages":[{}]}}"#, entries.join(","));
		for (i, content) in [
			"不是 JSON".to_owned(),
			r#"{"formatVersion":2,"packages":[]}"#.to_owned(),
			r#"{"formatVersion":1,"packages":[],"more":1}"#.to_owned(),
			list(&[entry("a", ""), entry("A", "")]),
			list(&[entry("a", r#","previousRevision":null"#)]),
			list(&[entry("a", r#","color":"red""#)]),
			list(&[entry("", "")]),
			list(&(0..33).map(|i| entry(&i.to_string(), "")).collect::<Vec<_>>()),
		]
		.into_iter()
		.enumerate()
		{
			let folder = Folder::new(&format!("odd-{i}"));
			std::fs::create_dir_all(&folder.0).unwrap();
			std::fs::write(folder.0.join("registry.json"), &content).unwrap();
			assert!(inspect_store(&folder.0, &package).is_err(), "{content}");
			assert!(install_fresh(&folder.0, &package).is_err());
			assert_eq!(std::fs::read_to_string(folder.0.join("registry.json")).unwrap(), content);
		}
		// 有签名策略。
		let folder = Folder::new("signed");
		std::fs::create_dir_all(&folder.0).unwrap();
		std::fs::write(folder.0.join("signature-policy.json"), "{}").unwrap();
		assert_eq!(inspect_store(&folder.0, &package).unwrap(), Extension::Manual);
		// 不在本机的硬盘上，或者不是完整的路径。
		assert!(check_root(Path::new("\\\\server\\share\\Pulse")).is_err());
		assert!(check_root(Path::new("Pulse")).is_err());
	}

	#[test]
	fn a_busy_store_is_not_waited_for() {
		let (folder, package) = (Folder::new("busy"), Package::read(&sample()).unwrap());
		std::fs::create_dir_all(&folder.0).unwrap();
		let gate = File::create(folder.0.join(".registry.lock")).unwrap();
		gate.try_lock().unwrap();
		assert!(install_fresh(&folder.0, &package).is_err());
		assert!(!folder.0.join("registry.json").exists());
	}
}
