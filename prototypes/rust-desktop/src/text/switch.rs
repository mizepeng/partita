//! 经典版和 Rust 版之间更换的文字，和 WPF 版的 `L.Editions.cs` 对称。

use super::{Language, choose, language};
use crate::edition::{Edition, Version};

texts! {
	// 设置「关于」页的卡片
	label: "换回经典版", "Switch back to Classic";
	hint: "经典版是原来用 .NET 写的格律，功能和现在的 Rust 版保持同步。分区和设置都会保留，以后也能再换过来", "Classic is the original Partita built with .NET. It keeps the same features as this Rust version. Your zones and settings are kept, and you can switch again later.";
	button: "换回经典版…", "Switch back…";
	in_trial: "正在试用，没有安装，关掉试用就回到正式版", "You're trying the preview and nothing was installed. End the preview to return to the regular version.";
	not_installed: "这一份不是安装的版本，不能换版本。", "This copy wasn't installed, so it can't switch versions.";
	checking: "正在查找经典版…", "Looking for the Classic version…";
	missing: "没有找到可以换的经典版，请稍后再试。", "Couldn't find a Classic version to switch to. Please try again later.";
	start: "下载并更换", "Download and switch";
	start_ready: "换回经典版", "Switch back";
	verifying: "正在核对安装包…", "Verifying the installer…";
	backing_up: "正在备份分区和设置…", "Backing up your zones and settings…";
	installing: "安装程序已启动，请在系统弹出的确认里点「是」。格律随后会退出，装完自动打开经典版", "The installer has started. Click Yes when Windows asks for permission. Partita will close, and Classic opens when setup is done.";
	canceled: "已取消，还是 Rust 版，什么都没有变", "Canceled. You're still on the Rust version and nothing changed.";
	declined: "没有得到管理员权限，还是 Rust 版，什么都没有变。想换时可以再点一次", "Administrator permission wasn't granted. You're still on the Rust version and nothing changed. Click the button again when you want to switch.";
	refused: "经典版没有通过完整性或签名核对，没有安装，还是 Rust 版。请稍后再试。", "The Classic version failed the integrity or signature check and wasn't installed. You're still on the Rust version. Please try again later.";
	interrupted: "更换的进程意外结束", "the process doing the switch ended unexpectedly";

	// 换过来以后第一次启动、安装中途失败的通知
	arrived_text: "分区和设置都接着用，占用内存更少。想换回经典版，随时可以在「设置 → 关于」里点「换回经典版」。", "Your zones and settings were kept, and Partita now uses less memory. You can switch back to Classic any time under Settings → About.";
	install_failed_title: "安装没有完成", "Setup didn't finish";

	// 召回
	recalled_title: "这一版格律有问题", "This version of Partita has a problem";

	// 设置「备份」页
	section_backups: "换版本前的设置", "Settings from before switching versions";
	backups_hint: "经典版和 Rust 版之间更换时自动备份，只保留最近 5 份。换版本以后设置是接着用的，想回到更换之前的样子时才需要恢复。", "Backed up automatically when you switch between Classic and the Rust version. The latest 5 are kept. Your settings carry over when you switch, so restore one only if you want things back the way they were before.";
	restore_title: "恢复换版本前的设置", "Restore settings from before the switch";
	search_no_backup: "还没有换过版本，换了以后会在这里列出。", "You haven't switched versions yet. Backups appear here after you do.";

	// 连着几次没能正常启动
	rescue_title: "格律连着两次没能正常启动", "Partita didn't start properly twice in a row";
	rescue_text: "可以换回经典版，分区和设置都会保留；也可以再试一次。桌面上的文件没有动过，系统图标已经恢复。", "You can switch back to Classic and keep your zones and settings, or try again. The files on your desktop weren't touched, and the Windows icons are back.";
	rescue_back: "换回经典版\n下载或者用备好的安装包，Windows 会请求管理员权限", "Switch back to Classic\nDownloads the installer or uses the one kept ready. Windows asks for administrator permission.";
	rescue_again: "再试一次\n重新打开现在这一版", "Try again\nOpens the current version again";
	rescue_close: "先不管", "Not now";
	rescue_failed: "没有换成", "Couldn't switch back";
}

pub fn consent_title(version: Version) -> String {
	pick!("换回经典版 {version}", "Switch back to Classic {version}")
}

/// 换之前的说明，一行一条。`size` 是要下载多少 MB，已经备好的没有。
pub fn consent(size: Option<&str>, ready: bool, current: Version) -> String {
	let (chinese, english) = match size {
		_ if ready => ("用已经备好的经典版安装包，先核对一遍。".to_owned(), "Uses the Classic installer that was kept ready, after verifying it.".to_owned()),
		Some(size) => (format!("先下载约 {size} MB 的安装包并核对。"), format!("Downloads and verifies an installer of about {size} MB first.")),
		None => ("先下载经典版的安装包并核对。".to_owned(), "Downloads and verifies the Classic installer first.".to_owned()),
	};
	pick!(
		"经典版会装在现在这一版的位置，代替 Rust 版 {current}。同一时间只有一个版本。\n• {chinese}经典版要用 .NET 桌面运行时，电脑上没有的话安装程序会联网装上。\n• 分区、设置和赞助版激活码都接着用。换之前整套备份一份，可以在「设置 → 备份」里恢复。\n• 桌面上的文件不会动。\n• Windows 会请求管理员权限。随后格律退出，装完自动打开经典版。\n• 下载、核对、备份没有成功，或者管理员权限点了「否」，都会留在 Rust 版，什么都不变。",
		"Classic is installed in the same place and replaces the Rust version {current}. Only one version is installed at a time.\n• {english} Classic needs the .NET Desktop Runtime. If it's missing, setup downloads and installs it.\n• Your zones, settings and supporter activation code are kept. Everything is backed up first and can be restored under Settings → Backup.\n• The files on your desktop aren't touched.\n• Windows asks for administrator permission. Partita then closes, and Classic opens when setup is done.\n• If the download, verification or backup fails, or you click No when Windows asks for permission, you stay on the Rust version and nothing changes."
	)
}

pub fn too_old(version: Version) -> String {
	pick!(
		"现在能换的经典版是 {version}，它不认识 Rust 版的新设置，换过去会丢。等新的经典版发布以后再换。",
		"The available Classic version is {version}. It doesn't understand the newer settings and would lose them. Please wait for a newer Classic release."
	)
}

pub fn downloading(version: Version) -> String {
	pick!("正在下载经典版 {version}", "Downloading Classic {version}")
}

pub fn failed(error: &str) -> String {
	pick!("没有换成，还是 Rust 版：{error}", "Couldn't switch. You're still on the Rust version: {error}")
}

/// 最新的下载不了，可是换过来时备好了一份。
pub fn failed_with_spare(error: &str, spare: Version) -> String {
	pick!(
		"没有换成，还是 Rust 版：{error}。已经备好了经典版 {spare} 的安装包，再点一次「换回经典版」就用它。",
		"Couldn't switch. You're still on the Rust version: {error}. The Classic {spare} installer was kept ready. Click Switch back again to use it."
	)
}

pub fn backup_failed(error: &str) -> String {
	pick!("备份分区和设置失败。{error}", "Couldn't back up your zones and settings. {error}")
}

/// 换之前要先把现在的设置存进 `file`，存不进去就不换。`error` 是系统说的原因，空的是只读或者被占着，系统只会说「拒绝访问」，所以自己说明白。
pub fn settings_unsaved(file: &str, error: Option<&str>) -> String {
	match error {
		None => pick!(
			"设置文件写不进去，可能被设成了只读，或者正被别的程序占着。处理好以后可以再点一次「换回经典版」。文件：{file}",
			"The settings file couldn't be saved. It may be read-only or in use by another app. Fix that and try again. File: {file}"
		),
		Some(error) => pick!("设置文件写不进去，处理好以后可以再点一次「换回经典版」。文件：{file}。原因：{error}", "The settings file couldn't be saved. Fix that and try again. File: {file}. Reason: {error}"),
	}
}

/// 安装程序结束了而本程序还在运行，自动更新和换版本共用。
pub fn installer_exited(code: u32) -> String {
	pick!(
		"安装没有完成（代码 {code}），还是现在这一版，分区和设置没有变。可以稍后再试。",
		"Setup didn't finish (code {code}). You're still on the current version, and your zones and settings are unchanged. Please try again later."
	)
}

pub fn arrived_title(version: Version) -> String {
	pick!("已换成格律 Rust 版 {version}", "You're now on the Rust version of Partita, {version}")
}

pub fn install_failed_text(version: Version) -> String {
	pick!("还是原来的 Rust 版 {version}，分区和设置没有变。可以稍后再试。", "You're still on the Rust version {version}, and your zones and settings are unchanged. Please try again later.")
}

/// 正在用的这一版被召回了，有修好的。
pub fn recalled(current: Version, fixed: Version) -> String {
	pick!("正在用的 {current} 有严重问题，请更新到 {fixed}", "Version {current} has a serious problem. Please update to {fixed}.")
}

/// 正在用的这一版被召回了，还没有修好的。
pub fn recalled_without_fix(current: Version) -> String {
	pick!("正在用的 {current} 有严重问题，修好的版本还没有发布。可以先换回经典版，分区和设置都会保留", "Version {current} has a serious problem, and a fix isn't out yet. You can switch back to Classic for now. Your zones and settings are kept.")
}

/// 清单里最新的一版有问题，正在用的没有。
pub fn newest_paused(newest: Version, current: Version) -> String {
	pick!("最新的 {newest} 有问题，已经暂停提供。现在用的 {current} 不受影响", "The latest version {newest} has a problem and is paused. Your version {current} isn't affected.")
}

fn numbered(version: Version) -> String {
	match version.edition() {
		Edition::Classic => pick!("经典版 {version} ", "Classic {version}"),
		Edition::Rust => pick!(" Rust 版 {version} ", "Rust {version}"),
	}
}

pub fn backup_text(from: Version, to: Version) -> String {
	let (from, to) = (numbered(from), numbered(to));
	pick!("从{from}换到{to}之前", "Before switching from {from} to {to}")
}

pub fn restore_confirm(time: &str) -> String {
	pick!(
		"用 {time} 换版本之前的分区和设置替换现在的，快捷方式分类表也换回那时的，程序会重新启动。版本不会变，还是现在的 Rust 版。\n\n现在的配置会先自动备份一份，恢复错了可以再恢复回来。",
		"Your current zones and settings will be replaced with the ones from before the switch on {time}. The shortcut category list goes back too, and Partita will restart. You stay on the Rust version.\n\nYour current settings are backed up first, so you can go back if needed."
	)
}

pub fn backup_damaged(name: &str) -> String {
	pick!("备份里的 {name} 被改过或者损坏了", "{name} in this backup was changed or is damaged")
}

/// 刚写好的备份读回来对不上，`name` 是哪个文件。
pub fn backup_mismatch(name: &str) -> String {
	pick!("写进备份的 {name} 读回来不一样", "{name} didn't read back correctly from the backup")
}

pub fn backup_unreadable(error: &str) -> String {
	pick!("没有恢复，现在的设置没有变：{error}", "Nothing was restored, and your current settings are unchanged: {error}")
}

#[cfg(test)]
mod tests {
	use super::super::{read, settings};
	use super::*;

	/// 系统的通知最多 255 个字符，文件在哪里写在最后，不能被截掉。
	#[test]
	fn the_notice_about_unsaved_settings_fits() {
		let file = r"C:\Users\firstname.lastname\AppData\Roaming\MyDesktop\settings.json";
		for language in [Language::Chinese, Language::English] {
			let body = read(language, || settings::update_failed_body(&failed(&settings_unsaved(file, None))));
			assert!(body.encode_utf16().count() <= 255, "{} 个字符：{body}", body.encode_utf16().count());
		}
	}
}
