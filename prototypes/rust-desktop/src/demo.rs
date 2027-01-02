//! 生成一套虚构的测试文件，自动测试只在这里面增删改。

use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface};

use crate::metrics::log;
use crate::scene::FENCES;

/// 有这个文件的文件夹才是本程序生成的，自动测试才允许改动。
const MARK: &str = ".partita-rust-demo";

/// 每个分区几个文件，共 60 个。第一个放不下，用来测滚动。
const SIZES: [usize; 6] = [18, 10, 10, 8, 8, 6];

/// 各种常见类型，图标由系统里关联的程序决定。
const KINDS: [&str; 14] = ["docx", "xlsx", "pptx", "pdf", "txt", "zip", "mp3", "mp4", "html", "bmp", "ttf", "json", "bmp", "csv"];

/// 快捷方式指向的系统程序，图标各不相同。
const PROGRAMS: [&str; 14] = [
	"notepad.exe", "mspaint.exe", "cmd.exe", "taskmgr.exe", "control.exe", "charmap.exe", "magnify.exe", "osk.exe", "msinfo32.exe", "mmc.exe", "cleanmgr.exe", "dxdiag.exe",
	"perfmon.exe", "SnippingTool.exe",
];

pub fn is_demo(root: &Path) -> bool {
	root.join(MARK).is_file()
}

/// 检查要用的文件夹：还没有，或者是空的，才拿来用，并放上记号。
pub fn claim(root: &Path) -> Result<()> {
	fs::create_dir_all(root)?;
	if fs::read_dir(root)?.next().is_some() {
		return Err(Error::new(ErrorKind::AlreadyExists, "文件夹里已经有东西，没有改动它"));
	}
	fs::write(root.join(MARK), "")
}

/// 检查里删整个文件夹都走这里，没有这个文件夹也算删掉了。往上找得到记号，才说明是检查自己新建的，找不到就停下不删。
pub fn sweep(folder: &Path) -> Result<()> {
	if !folder.ancestors().skip(1).any(is_demo) {
		return Err(Error::new(ErrorKind::PermissionDenied, "不在检查自己建的文件夹里，没有删它"));
	}
	match fs::remove_dir_all(folder) {
		Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
		_ => Ok(()),
	}
}

/// 在 `root` 生成测试文件。目录已经存在就拒绝，不碰里面的东西。
pub fn create(root: &Path) -> Result<()> {
	if root.exists() {
		return Err(Error::new(ErrorKind::AlreadyExists, "目录已经存在，没有改动它"));
	}
	fs::create_dir_all(root)?;
	fs::write(root.join(MARK), "")?;
	let mut names = FENCES.iter().flat_map(|f| f.items);
	let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32");
	let programs: Vec<PathBuf> = PROGRAMS.iter().map(|p| system.join(p)).filter(|p| p.is_file()).collect();
	for (group, (fence, count)) in FENCES.iter().zip(SIZES).enumerate() {
		// 分区按名称排序，加序号才能固定先后。
		let folder = root.join(format!("{} {}", group + 1, fence.title));
		fs::create_dir(&folder)?;
		for (i, name) in names.by_ref().take(count).enumerate() {
			if group == 2 && !programs.is_empty() {
				shortcut(&programs[i % programs.len()], &folder.join(format!("{name}.lnk")))?;
				continue;
			}
			let kind = KINDS[(group * 5 + i) % KINDS.len()];
			let content = if kind == "bmp" { picture(group * 40 + i * 12) } else { Vec::new() };
			fs::write(folder.join(format!("{name}.{kind}")), content)?;
		}
	}
	Ok(())
}

/// 在 `root` 里生成一个假的桌面文件夹，给替身桌面用。返回那个文件夹。
pub fn create_desktop(root: &Path) -> Result<PathBuf> {
	if root.exists() {
		return Err(Error::new(ErrorKind::AlreadyExists, "目录已经存在，没有改动它"));
	}
	let folder = root.join("桌面");
	fs::create_dir_all(&folder)?;
	fs::write(root.join(MARK), "")?;
	let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32");
	let programs = PROGRAMS.iter().map(|p| system.join(p)).filter(|p| p.is_file());
	let names: Vec<&str> = FENCES.iter().flat_map(|f| f.items).copied().collect();
	for (name, program) in names.iter().zip(programs.take(8)) {
		shortcut(&program, &folder.join(format!("{name}.lnk")))?;
	}
	for (i, name) in names.iter().skip(8).take(24).enumerate() {
		let kind = KINDS[i % KINDS.len()];
		let content = if kind == "bmp" { picture(i * 17) } else { Vec::new() };
		fs::write(folder.join(format!("{name}.{kind}")), content)?;
	}
	for name in names.iter().skip(32).take(4) {
		fs::create_dir(folder.join(name))?;
	}
	Ok(folder)
}

/// 在另一个线程里不停地改动前两个分区：新建、删除，并更新已有文件的修改时间。结束时删掉自己建的文件。
pub fn churn(folders: Vec<PathBuf>, seconds: f64) {
	std::thread::spawn(move || {
		let end = Instant::now() + Duration::from_secs_f64(seconds);
		let mut turn = 0;
		while Instant::now() < end {
			let folder = &folders[turn % folders.len().min(2)];
			let extra = folder.join("刷新测试.txt");
			let result = if extra.exists() { fs::remove_file(&extra) } else { fs::write(&extra, "") };
			let touched = fs::read_dir(folder).ok().and_then(|files| files.flatten().nth(turn % 7)).map(|f| f.path());
			let touch = touched.map_or(Ok(()), |path| fs::File::options().write(true).open(path)?.set_modified(SystemTime::now()));
			if let Err(error) = result.and(touch) {
				log(format_args!("改动测试文件失败：{error}"));
			}
			turn += 1;
			std::thread::sleep(Duration::from_millis(60));
		}
		for folder in folders.iter().take(2) {
			let _ = fs::remove_file(folder.join("刷新测试.txt"));
		}
		log(format_args!("改动文件夹结束，共 {turn} 次"));
	});
}

fn shortcut(target: &Path, path: &Path) -> Result<()> {
	unsafe {
		let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
		link.SetPath(&HSTRING::from(target))?;
		link.cast::<IPersistFile>()?.Save(&HSTRING::from(path), true)?;
	}
	Ok(())
}

/// 一张 120×80 的渐变位图，用来测缩略图。`shade` 让每张都不一样。
fn picture(shade: usize) -> Vec<u8> {
	const WIDTH: usize = 120;
	const HEIGHT: usize = 80;
	let size = 54 + WIDTH * HEIGHT * 3;
	let mut file = Vec::with_capacity(size);
	file.extend_from_slice(b"BM");
	for value in [size as u32, 0, 54, 40, WIDTH as u32, HEIGHT as u32, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
		file.extend_from_slice(&value.to_le_bytes());
	}
	for y in 0..HEIGHT {
		for x in 0..WIDTH {
			file.extend_from_slice(&[(x * 2 + shade) as u8, (y * 3) as u8, (255 - shade % 256) as u8]);
		}
	}
	file
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 只删自己建的文件夹里面的。别人的、上一层的、记号所在的那一层，都不动。
	#[test]
	fn only_its_own_folders_are_swept() {
		let root = std::env::temp_dir().join(format!("partita-demo-sweep-{}", std::process::id()));
		let (ours, theirs) = (root.join("检查的"), root.join("别人的"));
		fs::create_dir_all(theirs.join("里面")).unwrap();
		fs::write(theirs.join("里面").join("文件.txt"), "内容").unwrap();
		assert!(claim(&theirs).is_err() && !is_demo(&theirs));
		claim(&ours).unwrap();
		assert!(claim(&ours).is_err());
		let inside = ours.join("数据").join("Switch");
		fs::create_dir_all(&inside).unwrap();
		for refused in [&theirs.join("里面"), &theirs, &root, &ours] {
			assert_eq!(sweep(refused).unwrap_err().kind(), ErrorKind::PermissionDenied, "{}", refused.display());
		}
		assert!(theirs.join("里面").join("文件.txt").is_file() && ours.is_dir());
		sweep(&inside).unwrap();
		sweep(&inside).unwrap();
		assert!(ours.join("数据").is_dir() && !inside.exists());
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn sizes_match_the_sixty_names() {
		assert_eq!(SIZES.iter().sum::<usize>(), FENCES.iter().map(|f| f.items.len()).sum::<usize>());
	}

	#[test]
	fn picture_header_matches_its_length() {
		let file = picture(7);
		assert_eq!(u32::from_le_bytes(file[2..6].try_into().unwrap()) as usize, file.len());
		assert_eq!(u32::from_le_bytes(file[10..14].try_into().unwrap()), 54);
	}
}
