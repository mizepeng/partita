//! 格律的两个版本：经典版（WPF）和 Rust 版（本程序）。装在同一个位置，同时只有一个，共用配置。
//!
//! 名称、版本号、交接步骤的约定见 `docs/dev/requirements/20270101-rust-release/contract.md`，两边要一起改。

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::desktop;

/// 自动检查用：在隔离桌面上当作是这个版本，子进程跟着继承。
const PRETEND: &str = "PARTITA_AS_VERSION";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edition {
	Classic,
	Rust,
}

/// 本程序是哪一版。试用版的编号是 0.x，它的更新和换版本都关着，用不到这一项。
pub const MINE: Edition = Edition::Rust;

impl Edition {
	/// 写在 `switch.json` 里的代号。
	pub const fn code(self) -> &'static str {
		match self {
			Self::Classic => "classic",
			Self::Rust => "rust",
		}
	}

	pub fn from_code(code: &str) -> Option<Self> {
		[Self::Classic, Self::Rust].into_iter().find(|edition| edition.code() == code)
	}

	/// 安装包版本信息里的产品名称，防止同一张证书签的另一版冒充。
	pub const fn product(self) -> &'static str {
		match self {
			Self::Classic => "Partita",
			Self::Rust => "Partita Rust",
		}
	}

	/// 在线安装包的文件名，版本号前面的一段。
	pub const fn prefix(self) -> &'static str {
		match self {
			Self::Classic => "Partita-Setup-",
			Self::Rust => "Partita-Rust-Setup-",
		}
	}
}

/// 主、次、修订三段的版本号。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
	/// 两段到四段都行，只取前三段，前面可以带 v。
	pub fn parse(text: &str) -> Option<Self> {
		let parts = text.trim().trim_start_matches(['v', 'V']).split('.').map(|part| part.trim().parse().ok()).collect::<Option<Vec<u32>>>()?;
		(2..=4).contains(&parts.len()).then(|| Self(parts[0], parts[1], parts.get(2).copied().unwrap_or(0)))
	}

	/// 只认三段、没有多余的零的写法。
	pub fn exact(text: &str) -> Option<Self> {
		Self::parse(text).filter(|version| version.to_string() == text)
	}

	/// 这个程序自己的。
	pub fn own() -> Self {
		static OWN: OnceLock<Version> = OnceLock::new();
		*OWN.get_or_init(|| {
			let pretended = std::env::var(PRETEND).ok().filter(|_| !desktop::host::on_real_desktop()).and_then(|text| Self::exact(&text));
			pretended.or_else(|| Self::parse(env!("APP_VERSION"))).expect("版本号在编译时就定好了")
		})
	}

	/// 主版本号就能分出是哪一版：1 是经典版，2 和以上是 Rust 版。
	pub const fn edition(self) -> Edition {
		if self.0 < 2 { Edition::Classic } else { Edition::Rust }
	}

	/// 在线安装包的文件名。
	pub fn installer(self) -> String {
		format!("{}{self}.exe", self.edition().prefix())
	}
}

impl std::fmt::Display for Version {
	fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
		write!(f, "{}.{}.{}", self.0, self.1, self.2)
	}
}

/// 自动检查用：从现在起当作是 `version`。要在建任何线程之前、问过 [`Version::own`] 之前调用，真实桌面上不算数。
pub fn pretend(version: &str) {
	unsafe { std::env::set_var(PRETEND, version) };
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn versions_are_compared_by_number() {
		let version = |text| Version::parse(text);
		assert_eq!(version("v1.26.1"), Some(Version(1, 26, 1)));
		assert_eq!(version("1.26"), Some(Version(1, 26, 0)));
		assert_eq!(version("1.26.1.9"), Some(Version(1, 26, 1)));
		assert_eq!([version("1"), version("1.2.3.4.5"), version("1.x"), version("")], [None; 4]);
		assert!(version("1.10.0") > version("1.9.9"));
	}

	#[test]
	fn only_plain_numbers_are_exact() {
		assert_eq!(Version::exact("2.0.1"), Some(Version(2, 0, 1)));
		for text in ["2.0", "v2.0.1", "2.0.01", "2.0.1.0", " 2.0.1", "2.0.1 ", "+2.0.1", "2.0.1-rc"] {
			assert_eq!(Version::exact(text), None, "{text}");
		}
	}

	#[test]
	fn the_first_number_tells_the_edition() {
		assert_eq!([Version(1, 99, 0), Version(2, 0, 0), Version(3, 1, 0)].map(Version::edition), [Edition::Classic, Edition::Rust, Edition::Rust]);
		assert_eq!(Version(1, 28, 0).installer(), "Partita-Setup-1.28.0.exe");
		assert_eq!(Version(2, 0, 0).installer(), "Partita-Rust-Setup-2.0.0.exe");
		assert_eq!([Edition::from_code("classic"), Edition::from_code("rust"), Edition::from_code("Rust")], [Some(Edition::Classic), Some(Edition::Rust), None]);
	}
}
