//! 分区密码锁、Windows Hello 和隐私模式的文字，措辞与 WPF 版的 `L.Fence.cs`、`L.Zones.cs`、`L.Dialogs.cs` 一致。

use super::settings as t;
use super::{Language, choose, language};
use crate::hello::Hello;

texts! {
	password_current: "当前密码", "Current password";
	password_new: "新密码", "New password";
	password_confirm: "再输一遍新密码", "Confirm new password";
	password_empty: "新密码不能为空", "The new password can't be empty";
	password_mismatch: "两次输入的新密码不一样", "The new passwords don't match";
	menu_password_lock: "密码锁（验证后才显示内容）", "Password lock (verify to show contents)";
	remove_title: "取消密码锁", "Remove password lock";
	password_lock_title: "密码锁", "Password lock";
	unlock_title: "解锁分区", "Unlock zone";
	unlock_message: "验证后查看分区里的内容。", "Verify to see what's in the zone.";
	clear_backup_message: "输入当前密码。清除后 Windows Hello 用不了时就没有备用的解锁办法了。", "Enter the current password. Once it's cleared, there's no backup way to unlock when Windows Hello isn't available.";
	clear_password_message: "输入当前密码。清除后所有分区的密码锁一起取消。", "Enter the current password. Clearing it removes the password lock from all zones.";
	search_locked_verify: "验证后允许在速览中搜索并打开加锁桌面分区的图标。", "Verify to allow Peek to find and open icons in locked desktop zones.";
	privacy_hotkey_not_active: "隐私模式的快捷键没有生效，可以在格律设置里换一个。", "The privacy mode shortcut isn't working. You can choose another one in Partita settings.";
}

/// 指着锁按钮时的提示。
pub fn lock_tip(away: bool) -> &'static str {
	if away { choose("验证后显示内容", "Verify to show contents") } else { choose("立即锁上", "Lock now") }
}

pub fn password_wrong(fresh: bool) -> &'static str {
	if fresh { choose("当前密码不对", "The current password is incorrect") } else { choose("密码不对，请重新输入", "Incorrect password. Try again.") }
}

pub fn remove_message(title: &str) -> String {
	pick!("验证后取消「{title}」的密码锁。", "Verify to remove the password lock from \"{title}\".")
}

pub fn toggle_failed(error: &str) -> String {
	pick!("开关密码锁时出错：{error}", "Couldn't change the password lock: {error}")
}

pub fn verify_failed(error: &str) -> String {
	pick!("验证时出错：{error}", "Verification failed: {error}")
}

/// Windows Hello 能不能用，或者验证的结果。
pub fn hello(state: Hello) -> &'static str {
	match state {
		Hello::Ready => t::hello_available(),
		Hello::Verified => t::hello_verified(),
		Hello::NoDevice => t::hello_device_not_present(),
		Hello::NotSetUp => t::hello_not_configured(),
		Hello::Disabled => t::hello_disabled_by_policy(),
		Hello::Busy => t::hello_device_busy(),
		Hello::Exhausted => t::hello_retries_exhausted(),
		Hello::Canceled => t::hello_canceled(),
	}
}

/// 嵌进英文句子里时，第一个字母换成小写，产品名除外。
fn inner(state: Hello) -> String {
	let text = hello(state);
	if language() == Language::Chinese || text.starts_with("Windows") {
		return text.to_owned();
	}
	let mut letters = text.chars();
	letters.next().map_or_else(String::new, |first| first.to_lowercase().chain(letters).collect())
}

pub fn cannot_lock(state: Hello) -> String {
	let reason = inner(state);
	pick!(
		"解锁方式选的是 Windows Hello，但{reason}，也没有设备用密码，上了锁就打不开了。\n\n可以在 Windows 设置里设置 Windows Hello，或者在格律设置的「隐私模式」页改用密码解锁、设一个备用密码。",
		"Zones are set to unlock with Windows Hello, but {reason}, and there's no backup password, so a locked zone couldn't be opened.\n\nSet up Windows Hello in Windows Settings, or on the Privacy mode page in Partita settings, switch to a password or set a backup password."
	)
}

pub fn use_backup(state: Hello) -> String {
	let reason = inner(state);
	pick!("Windows Hello 现在用不了（{reason}），请输入备用密码。", "Windows Hello isn't available right now ({reason}). Enter the backup password.")
}

pub fn no_backup(state: Hello) -> String {
	let reason = inner(state);
	pick!(
		"Windows Hello 现在用不了：{reason}。\n\n设置好 Windows Hello 后再试；或者在格律设置的「隐私模式」页设一个备用密码，用密码解锁。",
		"Windows Hello isn't available right now: {reason}.\n\nTry again after setting up Windows Hello, or set a backup password on the Privacy mode page in Partita settings to unlock with a password."
	)
}

pub fn set_up_hint(state: Hello) -> String {
	let reason = hello(state);
	pick!("{reason}。可以在 Windows 设置 → 账户 → 登录选项里设置 PIN、指纹或人脸。", "{reason}. You can set up a PIN, fingerprint or face in Windows Settings > Accounts > Sign-in options.")
}

/// 设置页上，Windows Hello 用不了时的说明。`chosen` 是正选着它，`backup` 是有备用密码。
pub fn hello_status(state: Hello, chosen: bool, backup: bool) -> String {
	let reason = inner(state);
	match (chosen, backup) {
		(false, _) => pick!("Windows Hello 不可选：{reason}", "Windows Hello can't be selected: {reason}"),
		(true, true) => pick!("Windows Hello 现在用不了：{reason}，解锁时会改用备用密码", "Windows Hello isn't available right now: {reason}. The backup password will be used to unlock."),
		(true, false) => pick!(
			"Windows Hello 现在用不了：{reason}，又没设备用密码，上了锁的分区暂时打不开",
			"Windows Hello isn't available right now: {reason}, and there's no backup password, so locked zones can't be opened for now."
		),
	}
}
