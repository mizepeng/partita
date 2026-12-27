//! 界面文字的中英对照，措辞与 WPF 版的 `Core/L*.cs` 一致。别处不写界面文字，也不拿界面文字当判断依据。

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// 启动时定一次，之后不变，改语言要重启。
static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
	Chinese,
	English,
}

/// Windows 的显示语言是中文（含繁体）时用中文，其他都用英文。
pub fn system_language() -> Language {
	const CHINESE: u16 = 0x04;
	if unsafe { GetUserDefaultUILanguage() } & 0x3FF == CHINESE { Language::Chinese } else { Language::English }
}

pub fn set_language(language: Language) {
	ENGLISH.store(language == Language::English, Ordering::Relaxed);
}

pub fn language() -> Language {
	if ENGLISH.load(Ordering::Relaxed) { Language::English } else { Language::Chinese }
}

fn choose<T>(chinese: T, english: T) -> T {
	match language() {
		Language::Chinese => chinese,
		Language::English => english,
	}
}

/// 带参数的文字，两种语言各写整句。
macro_rules! pick {
	($chinese:literal, $english:literal) => {
		match language() {
			Language::Chinese => format!($chinese),
			Language::English => format!($english),
		}
	};
}

macro_rules! texts {
	($($name:ident: $chinese:literal, $english:literal;)*) => {
		$(pub fn $name() -> &'static str {
			choose($chinese, $english)
		})*
	};
}

texts! {
	product: "格律", "Partita";

	// 分区
	new_fence_title: "新建分区", "New zone";
	fallback_folder_name: "分区", "Zone";

	// 整理规则
	rule_shortcuts: "快捷方式", "Shortcuts";
	rule_folders: "文件夹", "Folders";
	rule_documents: "文档", "Documents";
	rule_pictures: "图片", "Pictures";
	rule_media: "影音", "Audio & video";
	rule_archives: "压缩包", "Archives";
	rule_programs: "程序", "Programs";
	rule_other: "其他", "Other";
	category_table_empty: "文件内容为空", "The file is empty";

	// 智能分区的条件
	smart_subfolders_too: "子文件夹里也筛选", "Subfolders filtered too";
	smart_all_items: "全部项目", "All items";
}

pub fn smart_modified_within(days: i32) -> String {
	if days == 1 { pick!("最近 {days} 天修改", "Modified in the last day") } else { pick!("最近 {days} 天修改", "Modified in the last {days} days") }
}

pub fn smart_name_is(patterns: &str) -> String {
	pick!("名称 {patterns}", "Name {patterns}")
}

pub fn smart_larger_than(mb: f64) -> String {
	pick!("大于 {mb} MB", "Larger than {mb} MB")
}

pub fn smart_smaller_than(mb: f64) -> String {
	pick!("小于 {mb} MB", "Smaller than {mb} MB")
}

pub fn not_settings_file() -> String {
	let name = product();
	pick!("这不是{name}的配置文件，或者文件已损坏", "This isn't a {name} settings file, or the file is damaged")
}

/// 快捷方式分类表开头的说明。
pub fn category_file_header() -> String {
	let name = product();
	pick!(
		r#"// {name}快捷方式分类表：整理规则里的「快捷方式类别」按这里的列表归类快捷方式。
// 格式："类别名": [ "目标程序", ... ]，可以增删类别和程序，保存后下次整理生效。
// 程序写 exe 文件名（如 "Photoshop.exe"），可以用 * 和 ? 通配（如 "gimp*.exe"）；
// 含有 \ / : 的按完整目标匹配，如 "D:\\Games\\*"、网址快捷方式 "steam://*"。不区分大小写。
// 新加的类别要在设置的「整理规则」里建一条规则，「快捷方式类别」填类别名才会用上。
"#,
		r#"// {name} shortcut category list: rules with a "shortcut category" sort shortcuts by the lists here.
// Format: "Category": [ "Program", ... ]. Add or remove categories and programs freely; changes apply the next time you tidy up.
// Write programs as exe file names (such as "Photoshop.exe"); * and ? are wildcards (such as "gimp*.exe").
// Entries containing \ / : match the full target, such as "D:\\Games\\*" or the web shortcut "steam://*". Case doesn't matter.
// To use a new category, add a rule on the Rules page in settings and enter the category name as its shortcut category.
"#
	)
}

/// 忽略大小写比较，用于路径、扩展名和用户起的名称。
pub fn same(a: &str, b: &str) -> bool {
	a.eq_ignore_ascii_case(b) || (!(a.is_ascii() && b.is_ascii()) && a.chars().flat_map(char::to_uppercase).eq(b.chars().flat_map(char::to_uppercase)))
}

/// 统一大小写，用来当查找的键。
pub fn fold(text: &str) -> String {
	text.to_uppercase()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn comparing_ignores_case() {
		assert!(same("Notepad.EXE", "notepad.exe"));
		assert!(same("Ärger.txt", "äRGER.TXT"));
		assert!(same("报告.Docx", "报告.docx"));
		assert!(!same("报告", "报告1"));
	}
}
