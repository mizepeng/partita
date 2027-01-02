//! 给程序带上清单（对话框用新样式的公共控件）、图标和版本信息。
//!
//! 资源直接按 `.res` 的格式写出来，不用再装资源编译器。

use std::path::Path;
use std::{env, fs, io};

/// 图标和 WPF 版用同一个文件。
const ICON: &str = "../../src/MyDesktop/Assets/app.ico";

/// 打安装包时给出产品名称，任务管理器里显示正式的名称。平时编译出来的写明是原型。
const PRODUCT: &str = "PARTITA_PRODUCT";

/// 打安装包和试用包时给出各自的版本号，写在 `Cargo.toml` 的 `[package.metadata]` 里，互不影响。平时编译出来的原型用 `[package]` 的。
const VERSION: &str = "PARTITA_VERSION";

/// 给 Pulse 用的预览插件，由 `src/PulsePreview/Build-PulsePreview.ps1` 生成。指明在哪里才带上，不带也能编译。
const EXTENSION: &str = "PARTITA_PULSE_EXT";

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;

fn main() -> io::Result<()> {
	println!("cargo:rerun-if-changed=build.rs");
	println!("cargo:rerun-if-changed={ICON}");
	println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
	println!(
		"cargo:rustc-link-arg-bins=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
	);
	let mut all = entry(0, 0, &[]);
	icons(&fs::read(ICON)?, &mut all);
	let number = env::var(VERSION).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| env::var("CARGO_PKG_VERSION").expect("cargo 会给"));
	if number.split('.').filter(|part| part.parse::<u16>().is_ok()).count() != 3 {
		return Err(io::Error::other(format!("版本号要写成三段数字：{number}")));
	}
	// 程序里一律用这个，不用 `CARGO_PKG_VERSION`。
	println!("cargo:rustc-env=APP_VERSION={number}");
	all.extend(entry(RT_VERSION, 1, &version(&number)));
	let out = env::var("OUT_DIR").expect("cargo 会给");
	let to = Path::new(&out).join("partita.res");
	fs::write(&to, all)?;
	println!("cargo:rerun-if-env-changed={EXTENSION}");
	println!("cargo:rerun-if-env-changed={PRODUCT}");
	println!("cargo:rerun-if-env-changed={VERSION}");
	let extension = env::var_os(EXTENSION).map(fs::read).transpose()?.unwrap_or_default();
	fs::write(Path::new(&out).join("pulse-ext"), extension)?;
	println!("cargo:rustc-link-arg-bins={}", to.display());
	Ok(())
}

fn word(at: &[u8]) -> u16 {
	u16::from_le_bytes([at[0], at[1]])
}

fn double(at: &[u8]) -> usize {
	u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize
}

/// 一项资源，类型和名称都用编号。全是零的一项放在最前面，表示是 32 位格式。
fn entry(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
	let mut all = Vec::new();
	all.extend((data.len() as u32).to_le_bytes());
	all.extend(32u32.to_le_bytes());
	for part in [0xFFFF, kind, 0xFFFF, name] {
		all.extend(part.to_le_bytes());
	}
	all.extend([0; 4]);
	// 只读、可以共享，语言不限。
	all.extend(if kind == 0 { [0; 4] } else { [0x30, 0x10, 0, 0] });
	all.extend([0; 8]);
	all.extend(data);
	pad(&mut all);
	all
}

fn pad(all: &mut Vec<u8>) {
	all.resize(all.len().next_multiple_of(4), 0);
}

/// 图标文件里每种大小是一项资源，另有一项目录指向它们。
fn icons(file: &[u8], all: &mut Vec<u8>) {
	let count = word(&file[4..]);
	let mut group = file[..6].to_vec();
	for i in 0..count {
		let one = &file[6 + usize::from(i) * 16..][..16];
		let (size, offset) = (double(&one[8..]), double(&one[12..]));
		all.extend(entry(RT_ICON, i + 1, &file[offset..offset + size]));
		group.extend(&one[..12]);
		group.extend((i + 1).to_le_bytes());
	}
	all.extend(entry(RT_GROUP_ICON, 1, &group));
}

fn wide(text: &str) -> Vec<u8> {
	text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// 版本信息里的一段。`length` 是值的长度，文字按字数算。
fn block(key: &str, text: bool, length: usize, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
	let mut all = vec![0, 0];
	all.extend((length as u16).to_le_bytes());
	all.extend(u16::from(text).to_le_bytes());
	all.extend(wide(key));
	pad(&mut all);
	all.extend(value);
	for child in children {
		pad(&mut all);
		all.extend(child);
	}
	let size = (all.len() as u16).to_le_bytes();
	all[..2].copy_from_slice(&size);
	all
}

fn version(number: &str) -> Vec<u8> {
	let parts: Vec<u32> = number.split('.').map(|p| p.parse().unwrap_or(0)).collect();
	let (high, low) = (parts[0] << 16 | parts[1], parts[2] << 16);
	// 固定的一段：标志、结构版本、文件版本、产品版本，其余是操作系统和文件类型。
	let fixed: Vec<u8> = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
	let string = |key: &str, value: &str| block(key, true, value.encode_utf16().count() + 1, &wide(value), &[]);
	let product = env::var(PRODUCT).ok().filter(|p| !p.is_empty());
	// 任务管理器里显示的名称不写哪一版，和经典版一样。
	let shown = product.as_ref().map_or_else(|| "格律 Rust 原型".to_owned(), |p| format!("格律 {}", p.strip_suffix(" Rust").unwrap_or(p)));
	let product = product.as_deref().unwrap_or("格律");
	let strings = [string("FileDescription", &shown), string("CompanyName", "Partita"), string("ProductName", product), string("FileVersion", number), string("ProductVersion", number)];
	let table = block("080404B0", true, 0, &[], &strings);
	let language = block("Translation", false, 4, &[0x04, 0x08, 0xB0, 0x04], &[]);
	block("VS_VERSION_INFO", false, fixed.len(), &fixed, &[block("StringFileInfo", true, 0, &[], &[table]), block("VarFileInfo", true, 0, &[], &[language])])
}
