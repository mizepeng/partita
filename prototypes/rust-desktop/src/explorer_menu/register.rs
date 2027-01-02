//! 把右键菜单登记到系统里和撤掉，规则与 WPF 版 `Core/DesktopMenu.cs`、`Core/DesktopMenuPackage.cs` 一致。
//!
//! 优先用和程序放在一起的扩展包，Windows 11 的新式菜单和「显示更多选项」里都会有。没有包或者装不上时，
//! 改成写当前用户的注册表，只出现在「显示更多选项」里。只有安装好的程序才登记，开发时编译出来的不动系统。
//!
//! Windows 10 上两样都要：扩展包登记的是文件夹空白处（`Directory\Background`），Windows 11 连桌面一起算，Windows 10 不算
//! （19045 实测），专指桌面的 `DesktopBackground` 要 Windows 11 22H2 才有。文件夹的菜单扩展包已经有，不往注册表里写，免得有两个。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::clock::is_windows_10;
use crate::metrics::log;
use crate::single::Order;
use crate::{autostart, registry, text, usage};

const PACKAGE: &str = "MyDesktop.DesktopMenu";
const KEY: &str = r"Software\Classes\DesktopBackground\Shell\MyDesktop";

/// 注册表菜单里的一项上面加分隔线。
const SEPARATOR: u32 = 0x20;

/// 登记到哪里、用什么做。检查时换成测试文件夹、单独的注册表文件和替身。
struct Place<'a> {
	program: PathBuf,
	/// 记着装过的是哪个文件夹里的哪个包，都没变就不重复装。
	marker: PathBuf,
	root: HKEY,
	/// 不是默认位置的数据文件夹，写进注册表菜单的命令里。
	data: Option<PathBuf>,
	/// 扩展包管不到桌面空白处。在 Windows 10 上它也登记得成功，从结果看不出来，所以按系统版本判断。
	windows_10: bool,
	/// 运行一段 PowerShell，没成功时给出它说的原因。
	run: &'a dyn Fn(&str) -> Result<(), String>,
}

/// 在后台登记或者撤掉。装包要调用 PowerShell，要一两秒。
pub fn apply(enabled: bool, data: Option<PathBuf>) {
	static BUSY: Mutex<()> = Mutex::new(());
	std::thread::spawn(move || {
		let _one = BUSY.lock();
		let (Ok(program), Some(local)) = (std::env::current_exe(), std::env::var_os("LOCALAPPDATA")) else {
			return;
		};
		let marker = Path::new(&local).join(r"MyDesktop\desktop-menu-package.txt");
		if let Err(error) = (Place { program, marker, root: HKEY_CURRENT_USER, data, windows_10: is_windows_10(), run: &power_shell }).apply(enabled) {
			log(format_args!("更新桌面右键菜单失败：{error}"));
		}
	});
}

impl Place<'_> {
	/// 每次启动都做一遍，所以老用户更新以后菜单自己出来，Windows 10 升到 Windows 11 以后注册表那份自己删掉。
	fn apply(&self, enabled: bool) -> std::io::Result<()> {
		let packaged = if enabled {
			self.install()?
		} else {
			self.uninstall()?;
			false
		};
		// Windows 11 上两种同时在的话，「显示更多选项」里会有两个格律。
		registry::remove(self.root, KEY);
		if enabled && (self.windows_10 || !packaged) { self.write() } else { Ok(()) }
	}

	fn folder(&self) -> &Path {
		self.program.parent().unwrap_or(Path::new(""))
	}

	/// 装上扩展包。没有包、装不上（比如证书没有受信任）时返回假。
	fn install(&self) -> std::io::Result<bool> {
		let (folder, package) = (self.folder(), self.folder().join(format!("{PACKAGE}.msix")));
		let Ok(written) = std::fs::metadata(&package).and_then(|m| m.modified()) else {
			return Ok(false);
		};
		let folder = folder.to_string_lossy();
		// 和 WPF 版写的一样，两个版本换着用时不用重装。
		let marker = format!("{folder}|{}", ticks(written));
		let previous = std::fs::read_to_string(&self.marker).ok();
		if previous.as_deref() == Some(&marker) {
			return Ok(true);
		}
		let moved = previous.is_some_and(|p| !text::fold(&p).starts_with(&text::fold(&format!("{folder}|"))));
		if let Err(reason) = (self.run)(&installing(&package.to_string_lossy(), &folder, moved)) {
			log(format_args!("安装桌面右键菜单扩展包失败：{reason}"));
			// 没更新成但原来的还在，菜单仍由它提供。这时再写注册表就会有两个。不写记录，下次启动再试。
			let kept = (self.run)(&format!("if (-not (Get-AppxPackage -Name {PACKAGE})) {{ exit 1 }}")).is_ok();
			if kept {
				log("沿用原来的桌面右键菜单扩展包");
			}
			return Ok(kept);
		}
		if let Some(folder) = self.marker.parent() {
			std::fs::create_dir_all(folder)?;
		}
		usage::replace(&self.marker, &marker)?;
		log("已安装桌面右键菜单扩展包");
		Ok(true)
	}

	/// 只撤掉本程序装过的。
	fn uninstall(&self) -> std::io::Result<()> {
		if !self.marker.exists() {
			return Ok(());
		}
		if let Err(reason) = (self.run)(&format!("Get-AppxPackage -Name {PACKAGE} | Remove-AppxPackage")) {
			log(format_args!("撤掉桌面右键菜单扩展包失败：{reason}"));
			return Ok(());
		}
		std::fs::remove_file(&self.marker)?;
		log("已撤掉桌面右键菜单扩展包");
		Ok(())
	}

	/// 写成注册表里固定的菜单。子项按名称排，用数字开头定次序。
	fn write(&self) -> std::io::Result<()> {
		let program = self.program.to_string_lossy();
		let put = |path: &str, name: &str, value: &str| registry::write_text(self.root, path, name, value);
		put(KEY, "MUIVerb", text::product())?;
		put(KEY, "Icon", &format!("\"{program}\",0"))?;
		// 空的表示各项写在下面的 `shell` 里。
		put(KEY, "SubCommands", "")?;
		let items = [
			("1NewFence", text::tray_new_fence(), Order::NewFence),
			("2NewPortalFence", text::tray_new_portal_fence(), Order::NewPortal),
			("3NewSmartFence", text::menu_new_smart_zone(), Order::NewSmart),
			("4Organize", text::menu_tidy_up(), Order::Organize),
			("5Privacy", text::menu_toggle_privacy(), Order::Privacy),
			("6Settings", text::menu_settings(), Order::Settings),
		];
		for (name, title, order) in items {
			let path = format!(r"{KEY}\shell\{name}");
			put(&path, "MUIVerb", title)?;
			if order == Order::Privacy {
				registry::write_number(self.root, &path, "CommandFlags", SEPARATOR)?;
			}
			let data = self.data.as_ref().map_or_else(String::new, |data| format!(" --data {}", autostart::enclosed(&data.to_string_lossy())));
			put(&format!(r"{path}\command"), "", &format!("\"{program}\" --command {}{data}", order.name()))?;
		}
		Ok(())
	}
}

/// .NET 记时间的办法：从公元元年起，每格 100 纳秒。
fn ticks(time: std::time::SystemTime) -> u64 {
	const EPOCH: u64 = 621_355_968_000_000_000;
	EPOCH + time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100)
}

fn quote(text: &str) -> String {
	format!("'{}'", text.replace('\'', "''"))
}

/// 装包的 PowerShell。
///
/// 一律装到系统盘：「新应用的保存位置」是别的盘时，包的数据会放在那个盘上，原来的地方只留一个联接，以后系统不肯穿过它，就再也更新不了。
/// 升级时直接换，不先撤掉。只有程序换了文件夹（同一版的包换了位置时系统不会更新），或者原来那个的数据在别的盘上，才先撤掉。
fn installing(package: &str, folder: &str, moved: bool) -> String {
	let moved = if moved { "$true" } else { "$false" };
	[
		"$system = @{}; $volume = Get-AppxVolume | Where-Object IsSystemVolume | Select-Object -First 1; if ($volume) { $system.Volume = $volume }; ",
		&format!("$package = Get-AppxPackage -Name {PACKAGE}; "),
		"$state = if ($package) { Join-Path $env:LOCALAPPDATA \"Packages\\$($package.PackageFamilyName)\\LocalState\" }; ",
		"$elsewhere = $state -and (Test-Path $state) -and ((Get-Item $state -Force).Attributes -band [IO.FileAttributes]::ReparsePoint); ",
		&format!("if ($package -and ({moved} -or $elsewhere)) {{ $package | Remove-AppxPackage }}; "),
		&format!("Add-AppxPackage -Path {} -ExternalLocation {} @system -ForceUpdateFromAnyVersion -ForceApplicationShutdown", quote(package), quote(folder)),
	]
	.concat()
}

/// 出错的原因改成 UTF-8 从标准输出交回来，不然中文系统上是乱码。
fn wrapped(script: &str) -> String {
	format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; $ErrorActionPreference = 'Stop'; try {{ {script}; exit 0 }} catch {{ [Console]::Out.Write($_.Exception.Message); exit 1 }}")
}

fn power_shell(script: &str) -> Result<(), String> {
	let mut command = Command::new("powershell.exe");
	command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &wrapped(script)]).creation_flags(CREATE_NO_WINDOW.0);
	let output = command.output().map_err(|error| text::reason(&error))?;
	if output.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&output.stdout).trim().to_owned()) }
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;

	use windows::Win32::System::Registry::{KEY_ALL_ACCESS, RegCloseKey, RegLoadAppKeyW};
	use windows::core::HSTRING;

	use super::*;

	/// 放测试文件的文件夹和一份只有本进程看得见的注册表，用完删掉。
	struct Bench {
		folder: PathBuf,
		root: HKEY,
	}

	impl Bench {
		fn new(name: &str) -> Self {
			let folder = std::env::temp_dir().join(format!("partita-menu-{name}-{}", std::process::id()));
			std::fs::create_dir_all(folder.join("程序")).expect("能建");
			let mut root = HKEY::default();
			unsafe { RegLoadAppKeyW(&HSTRING::from(folder.join("hive").as_os_str()), &mut root, KEY_ALL_ACCESS.0, 0, None) }.ok().expect("能建一份");
			// 下面的测试会删里面的键。先确认是刚建的空的一份，不是用户的。
			assert!(registry::children(root, "").is_empty(), "不是新建的注册表");
			Self { folder, root }
		}

		fn place<'a>(&self, run: &'a dyn Fn(&str) -> Result<(), String>, data: Option<&str>) -> Place<'a> {
			Place { program: self.folder.join(r"程序\MyDesktop.exe"), marker: self.folder.join(r"记录\包.txt"), root: self.root, data: data.map(Into::into), windows_10: false, run }
		}

		fn read(&self, path: &str, name: &str) -> Option<String> {
			registry::text(self.root, &format!(r"{KEY}{path}"), name)
		}
	}

	impl Drop for Bench {
		fn drop(&mut self) {
			let _ = unsafe { RegCloseKey(self.root) };
			let _ = std::fs::remove_dir_all(&self.folder);
		}
	}

	#[test]
	fn without_a_package_the_registry_has_the_menu() {
		let bench = Bench::new("registry");
		let place = bench.place(&|_| panic!("没有包就不该运行"), Some("D:\\我的 数据\\"));
		place.apply(true).expect("写得进");
		let program = bench.folder.join(r"程序\MyDesktop.exe").display().to_string();
		assert_eq!((bench.read("", "MUIVerb").as_deref(), bench.read("", "Icon"), bench.read("", "SubCommands").as_deref()), (Some("格律"), Some(format!("\"{program}\",0")), Some("")));
		assert_eq!(registry::children(bench.root, &format!(r"{KEY}\shell")), ["1NewFence", "2NewPortalFence", "3NewSmartFence", "4Organize", "5Privacy", "6Settings"]);
		assert_eq!(bench.read(r"\shell\5Privacy", "MUIVerb").as_deref(), Some("开关隐私模式"));
		assert_eq!(registry::number(bench.root, windows::core::PCWSTR(HSTRING::from(format!(r"{KEY}\shell\5Privacy")).as_ptr()), windows::core::w!("CommandFlags")), Some(0x20));
		assert_eq!(bench.read(r"\shell\2NewPortalFence\command", ""), Some(format!("\"{program}\" --command new-portal-fence --data \"D:\\我的 数据\\\\\"")));
		// 再来一次不会多出来，关掉就全没了。
		place.apply(true).expect("写得进");
		place.apply(false).expect("撤得掉");
		assert_eq!((bench.read("", "MUIVerb"), registry::children(bench.root, r"Software\Classes\DesktopBackground\Shell").len()), (None, 0));
	}

	#[test]
	fn the_package_is_installed_once() {
		let bench = Bench::new("package");
		std::fs::write(bench.folder.join(r"程序\MyDesktop.DesktopMenu.msix"), "包").expect("能写");
		let ran = RefCell::new(Vec::new());
		let run = |script: &str| {
			ran.borrow_mut().push(script.to_owned());
			Ok(())
		};
		let place = bench.place(&run, None);
		place.write().expect("先留着旧的注册表菜单");
		place.apply(true).expect("装得上");
		assert_eq!((ran.borrow().len(), bench.read("", "MUIVerb")), (1, None));
		assert!(ran.borrow()[0].contains("($false -or $elsewhere)") && ran.borrow()[0].contains("MyDesktop.DesktopMenu.msix' -ExternalLocation '"));
		place.apply(true).expect("不用再装");
		assert_eq!(ran.borrow().len(), 1);
		// 原来装的是别的文件夹里的，要先撤掉。
		std::fs::write(&place.marker, "C:\\别处|1").expect("能写");
		place.apply(true).expect("装得上");
		assert!(ran.borrow()[1].contains("($true -or $elsewhere)"));
		place.apply(false).expect("撤得掉");
		assert_eq!((ran.borrow().len(), place.marker.exists()), (3, false));
		place.apply(false).expect("没有装过就不用撤");
		assert_eq!(ran.borrow().len(), 3);
	}

	#[test]
	fn a_failed_package_falls_back() {
		let bench = Bench::new("fallback");
		std::fs::write(bench.folder.join(r"程序\MyDesktop.DesktopMenu.msix"), "包").expect("能写");
		let nothing = |_: &str| Err("证书不受信任".to_owned());
		let place = bench.place(&nothing, None);
		place.apply(true).expect("改写注册表");
		assert_eq!((bench.read("", "MUIVerb").as_deref(), place.marker.exists()), (Some("格律"), false));
		// 原来的包还在，只是没更新成。
		let kept = |script: &str| if script.starts_with("if (-not") { Ok(()) } else { Err("同一版的内容变了".to_owned()) };
		bench.place(&kept, None).apply(true).expect("沿用");
		assert_eq!(bench.read("", "MUIVerb"), None);
	}

	/// 扩展包在 Windows 10 上登记得成功，桌面空白处却没有菜单，要另外写一份。文件夹的不写，扩展包已经有了。
	#[test]
	fn windows_10_gets_both() {
		let bench = Bench::new("old");
		std::fs::write(bench.folder.join(r"程序\MyDesktop.DesktopMenu.msix"), "包").expect("能写");
		let ran = RefCell::new(Vec::new());
		let run = |script: &str| {
			ran.borrow_mut().push(script.to_owned());
			Ok(())
		};
		let old = Place { windows_10: true, ..bench.place(&run, None) };
		old.apply(true).expect("第一次安装");
		assert_eq!((ran.borrow().len(), old.marker.exists()), (1, true));
		assert_eq!(registry::children(bench.root, &format!(r"{KEY}\shell")), ["1NewFence", "2NewPortalFence", "3NewSmartFence", "4Organize", "5Privacy", "6Settings"]);
		assert_eq!(registry::children(bench.root, r"Software\Classes"), ["DesktopBackground"]);
		// 关掉设置，两样都撤掉。
		old.apply(false).expect("撤得掉");
		assert_eq!((ran.borrow().len(), old.marker.exists(), bench.read("", "MUIVerb")), (2, false, None));
		assert!(ran.borrow()[1].contains("Remove-AppxPackage"));
	}

	/// 以前的版本在 Windows 10 上只登记了扩展包，更新以后不用重装，菜单也要出来。系统升到 Windows 11 以后再删掉。
	#[test]
	fn the_menu_follows_the_system() {
		let bench = Bench::new("follow");
		std::fs::write(bench.folder.join(r"程序\MyDesktop.DesktopMenu.msix"), "包").expect("能写");
		let ran = RefCell::new(0);
		let run = |_: &str| {
			*ran.borrow_mut() += 1;
			Ok(())
		};
		let new = bench.place(&run, None);
		new.apply(true).expect("以前的版本");
		assert_eq!((*ran.borrow(), bench.read("", "MUIVerb")), (1, None));
		Place { windows_10: true, ..bench.place(&run, None) }.apply(true).expect("更新以后");
		assert_eq!((*ran.borrow(), bench.read("", "MUIVerb").as_deref(), bench.read(r"\shell\6Settings", "MUIVerb").is_some()), (1, Some("格律"), true));
		new.apply(true).expect("升到 Windows 11 以后");
		assert_eq!((*ran.borrow(), bench.read("", "MUIVerb")), (1, None));
	}

	/// 只让系统自带的 PowerShell 分析一遍语法，不运行。
	#[test]
	fn the_script_can_be_parsed() {
		let folder = std::env::temp_dir().join(format!("partita-script-{}.ps1", std::process::id()));
		for script in [installing(r"D:\It's 格律\a.msix", r"D:\It's 格律", true), format!("Get-AppxPackage -Name {PACKAGE} | Remove-AppxPackage")] {
			std::fs::write(&folder, format!("\u{feff}{}", wrapped(&script))).expect("能写");
			let parse = format!("$e = $null; [void][Management.Automation.Language.Parser]::ParseFile({}, [ref]$null, [ref]$e); if ($e) {{ throw $e[0].Message }}", quote(&folder.to_string_lossy()));
			assert_eq!(power_shell(&parse), Ok(()));
		}
		let _ = std::fs::remove_file(&folder);
	}

	#[test]
	fn time_is_written_like_dotnet() {
		assert_eq!(ticks(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(1_766_966_400_123_456_700)), 639_025_632_001_234_567);
		assert_eq!(quote("D:\\It's"), "'D:\\It''s'");
	}
}
