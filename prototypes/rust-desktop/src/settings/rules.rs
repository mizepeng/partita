//! 整理规则和智能分区的筛选条件，行为与 WPF 版 `Models/AppSettings.cs` 里的同名类型一致。

use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::text::{self, Language, same};

/// 一条整理规则。同一类条件写多个，满足一个就行，填了的几类都要满足。什么都没填的规则不匹配任何项目，兜底除外。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct OrganizeRule {
	pub name: String,
	/// 用分号、逗号或空格分开，如 `.jpg; .png`。
	pub extensions: String,
	/// 和扩展名算同一类条件。
	pub match_folders: bool,
	/// 名称条件只用分号和换行分开，名称里常有空格和逗号。
	pub name_patterns: String,
	/// 快捷方式的目标，写法同名称条件。
	pub target_patterns: String,
	/// 分类表里的类别名。
	pub shortcut_category: String,
	pub is_fallback: bool,
	/// 对应的分区，第一次整理时自动创建并记下。
	pub fence_id: Option<String>,
	#[serde(flatten)]
	pub extra: Map<String, Value>,
}

/// 匹配规则时要从外面取的信息。
pub trait RuleContext {
	/// 快捷方式的目标，`.url` 是网址。不是快捷方式或取不到时为空。
	fn target(&self, path: &Path) -> Option<String>;
	/// 某个类别包含的程序。没有这个类别就是空的。
	fn category(&self, name: &str) -> &[String];
}

impl OrganizeRule {
	pub fn matches(&self, path: &Path, folder: bool, context: &impl RuleContext) -> bool {
		let mut any = false;
		if self.match_folders || !self.extensions.trim().is_empty() {
			any = true;
			let matched = if folder { self.match_folders } else { has_extension(&self.extensions, path) };
			if !matched {
				return false;
			}
		}
		let names = patterns(&self.name_patterns);
		if !names.is_empty() {
			any = true;
			if !names.iter().any(|p| name_matches(p, path)) {
				return false;
			}
		}
		let targets = patterns(&self.target_patterns);
		let category = self.shortcut_category.trim();
		if !targets.is_empty() || !category.is_empty() {
			any = true;
			let Some(target) = (if folder { None } else { context.target(path) }).filter(|t| !t.is_empty()) else {
				return false;
			};
			if !targets.is_empty() && !targets.iter().any(|p| target_matches(p, &target)) {
				return false;
			}
			if !category.is_empty() && !context.category(category).iter().any(|p| target_matches(p, &target)) {
				return false;
			}
		}
		any
	}

	/// 按顺序取第一个匹配的规则，都不匹配就用兜底的。返回它在列表里的位置。
	pub fn find(rules: &[Self], path: &Path, folder: bool, context: &impl RuleContext) -> Option<usize> {
		let found = rules.iter().position(|r| !r.is_fallback && r.matches(path, folder, context));
		found.or_else(|| rules.iter().position(|r| r.is_fallback))
	}

	/// 按类别归类的规则，要排在「快捷方式」规则前面。
	pub fn for_categories<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Self> {
		names.into_iter().map(|n| Self { name: n.to_owned(), shortcut_category: n.to_owned(), ..Default::default() }).collect()
	}

	/// 默认的一套规则，名称按当前的界面语言写，之后算用户的内容。
	pub fn defaults<'a>(categories: impl IntoIterator<Item = &'a str>) -> Vec<Self> {
		let kind = |name: &str, extensions: &str| Self { name: name.to_owned(), extensions: extensions.to_owned(), ..Default::default() };
		let mut rules = Self::for_categories(categories);
		rules.extend([
			kind(text::rule_shortcuts(), ".lnk; .url; .appref-ms; .website"),
			Self { name: text::rule_folders().to_owned(), match_folders: true, ..Default::default() },
			kind(
				text::rule_documents(),
				".doc; .docx; .xls; .xlsx; .xlsm; .ppt; .pptx; .pdf; .txt; .md; .rtf; .wps; .et; .dps; .csv; .odt; .ods; .odp; .ofd; .xmind; .vsdx; .epub",
			),
			kind(text::rule_pictures(), ".jpg; .jpeg; .png; .gif; .bmp; .webp; .svg; .ico; .tif; .tiff; .heic; .heif; .psd; .ai; .raw"),
			kind(text::rule_media(), ".mp4; .mkv; .avi; .mov; .wmv; .flv; .webm; .m4v; .rmvb; .mp3; .wav; .flac; .aac; .m4a; .ogg; .wma; .ape"),
			kind(text::rule_archives(), ".zip; .rar; .7z; .tar; .gz; .tgz; .bz2; .xz; .iso; .cab"),
			kind(text::rule_programs(), ".exe; .msi; .bat; .cmd; .ps1; .vbs; .jar; .appx; .msix"),
			Self { name: text::rule_other().to_owned(), is_fallback: true, ..Default::default() },
		]);
		rules
	}
}

/// 智能分区只显示来源文件夹里符合条件的项目，不移动文件。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct SmartFilter {
	pub modified_within_days: Option<i32>,
	/// 双击进到子文件夹以后也按这些条件筛选。
	pub filter_subfolders: bool,
	pub extensions: String,
	pub name_patterns: String,
	#[serde(rename = "MinSizeMB")]
	pub min_size_mb: Option<f64>,
	#[serde(rename = "MaxSizeMB")]
	pub max_size_mb: Option<f64>,
	#[serde(flatten)]
	pub extra: Map<String, Value>,
}

impl SmartFilter {
	/// `size` 只有文件才有，文件夹传空。
	pub fn matches(&self, path: &Path, size: Option<u64>, modified: SystemTime, now: SystemTime) -> bool {
		const MB: f64 = 1024.0 * 1024.0;
		if let Some(days) = self.modified_within_days
			&& now.duration_since(modified).is_ok_and(|age| age > Duration::from_secs(days.max(0) as u64 * 86400))
		{
			return false;
		}
		let typed = parts(&self.extensions).next().is_some();
		match size {
			None if typed || self.min_size_mb.is_some() || self.max_size_mb.is_some() => return false,
			None => {}
			Some(size) => {
				let outside = self.min_size_mb.is_some_and(|min| size as f64 <= min * MB) || self.max_size_mb.is_some_and(|max| size as f64 >= max * MB);
				if outside || (typed && !has_extension(&self.extensions, path)) {
					return false;
				}
			}
		}
		let names = patterns(&self.name_patterns);
		names.is_empty() || names.iter().any(|p| name_matches(p, path))
	}

	/// 条件的简短说明，显示在标题的提示里。
	pub fn describe(&self) -> String {
		let mut result = Vec::new();
		result.extend(self.modified_within_days.map(text::smart_modified_within));
		let extensions: Vec<String> = parts(&self.extensions).map(dotted).collect();
		if !extensions.is_empty() {
			result.push(extensions.join(" "));
		}
		if !self.name_patterns.trim().is_empty() {
			result.push(text::smart_name_is(self.name_patterns.trim()));
		}
		result.extend(self.min_size_mb.map(text::smart_larger_than));
		result.extend(self.max_size_mb.map(text::smart_smaller_than));
		if self.filter_subfolders {
			result.push(text::smart_subfolders_too().to_owned());
		}
		if result.is_empty() { text::smart_all_items().to_owned() } else { result.join(" · ") }
	}
}

fn parts(text: &str) -> impl Iterator<Item = &str> {
	text.split([';', ',', ' ', '；', '，']).filter(|p| !p.is_empty())
}

fn dotted(extension: &str) -> String {
	if extension.starts_with('.') { extension.to_owned() } else { format!(".{extension}") }
}

/// 路径的扩展名在不在这份列表里。`.gitignore` 这种以点开头的名称，整个都算扩展名。
pub fn has_extension(list: &str, path: &Path) -> bool {
	let name = file_name(&path.to_string_lossy()).to_owned();
	let Some(extension) = name.rfind('.').map(|dot| &name[dot + 1..]).filter(|e| !e.is_empty()) else {
		return false;
	};
	parts(list).any(|p| same(p.strip_prefix('.').unwrap_or(p), extension))
}

fn patterns(text: &str) -> Vec<&str> {
	text.split([';', '；', '\r', '\n']).map(str::trim).filter(|p| !p.is_empty()).collect()
}

fn file_name(path: &str) -> &str {
	path.rfind(['\\', '/', ':']).map_or(path, |at| &path[at + 1..])
}

/// 不带通配符就按包含匹配，带通配符时整个名称或去掉扩展名后要符合。
fn name_matches(pattern: &str, path: &Path) -> bool {
	let path = path.to_string_lossy();
	let name = file_name(&path);
	if pattern.contains(['*', '?']) {
		let stem = name.rfind('.').map_or(name, |dot| &name[..dot]);
		wildcard(pattern, name) || wildcard(pattern, stem)
	} else {
		text::fold(name).contains(&text::fold(pattern))
	}
}

/// 含 `\`、`/`、`:` 的按整个目标匹配，其余按文件名匹配。
fn target_matches(pattern: &str, target: &str) -> bool {
	let wild = pattern.contains(['*', '?']);
	if pattern.contains(['\\', '/', ':']) {
		// WPF 版把 `\` 当转义符，用户可能因此写成两个，两种写法都认。
		let single = pattern.replace("\\\\", "\\");
		return if wild { wildcard(pattern, target) || wildcard(&single, target) } else { text::fold(target).contains(&text::fold(pattern)) };
	}
	let name = file_name(target.trim_end_matches(['\\', '/']));
	if wild { wildcard(pattern, name) } else { same(pattern, name) }
}

/// `*` 任意多个字符，`?` 一个字符，不区分大小写。空的名称不匹配任何写法。
fn wildcard(pattern: &str, text: &str) -> bool {
	if text.is_empty() {
		return false;
	}
	let (pattern, text): (Vec<char>, Vec<char>) = (text::fold(pattern).chars().collect(), text::fold(text).chars().collect());
	let (mut p, mut t) = (0, 0);
	let mut star = None;
	while t < text.len() {
		if pattern.get(p) == Some(&'*') {
			star = Some((p, t));
			p += 1;
		} else if pattern.get(p).is_some_and(|c| *c == '?' || *c == text[t]) {
			p += 1;
			t += 1;
		} else if let Some((at, from)) = star {
			star = Some((at, from + 1));
			p = at + 1;
			t = from + 1;
		} else {
			return false;
		}
	}
	pattern[p..].iter().all(|c| *c == '*')
}

/// 内置的快捷方式类别，写进用户能改的分类表。名称是用户的内容，中英两种写法都认。
pub struct Category {
	pub chinese: &'static str,
	pub english: &'static str,
	pub programs: &'static [&'static str],
}

impl Category {
	pub fn name(&self, language: Language) -> &'static str {
		match language {
			Language::Chinese => self.chinese,
			Language::English => self.english,
		}
	}

	pub fn is_named(&self, name: &str) -> bool {
		same(name, self.chinese) || same(name, self.english)
	}
}

#[rustfmt::skip]
pub const CATEGORIES: [Category; 6] = [
	Category {
		chinese: "设计",
		english: "Design",
		programs: &[
			"Photoshop.exe", "Illustrator.exe", "InDesign.exe", "AfterFX.exe", "Adobe Premiere Pro.exe", "Lightroom.exe", "Adobe Lightroom Classic.exe",
			"XD.exe", "Animate.exe", "Dreamweaver.exe", "Figma.exe", "blender.exe", "SketchUp.exe", "CorelDRW.exe", "3dsmax.exe", "maya.exe",
			"Cinema 4D.exe", "ZBrush.exe", "krita.exe", "gimp*.exe", "inkscape.exe", "Pixso.exe", "MasterGo.exe", "acad.exe", "Rhino.exe",
			"CapCut.exe", "JianyingPro.exe", "Resolve.exe", "Affinity*.exe",
		],
	},
	Category {
		chinese: "社交",
		english: "Social",
		programs: &[
			"WeChat.exe", "Weixin.exe", "WXWork.exe", "QQ.exe", "QQNT.exe", "TIM.exe", "DingTalk.exe", "Feishu.exe", "Lark.exe", "Telegram.exe",
			"Discord.exe", "Slack.exe", "Teams.exe", "ms-teams.exe", "Skype.exe", "WhatsApp.exe", "LINE.exe", "KOOK.exe", "YY.exe", "Zoom.exe",
			"wemeetapp.exe",
		],
	},
	Category {
		chinese: "下载",
		english: "Downloads",
		programs: &[
			"Thunder.exe", "IDMan.exe", "Motrix.exe", "qbittorrent.exe", "BitComet.exe", "uTorrent.exe", "fdm.exe", "BaiduNetdisk.exe",
			"aDrive.exe", "115*.exe", "NDM.exe", "FlashGet*.exe",
		],
	},
	Category {
		chinese: "多媒体",
		english: "Media",
		programs: &[
			"PotPlayerMini64.exe", "PotPlayerMini.exe", "PotPlayer*.exe", "vlc.exe", "mpc-hc64.exe", "mpc-be64.exe", "cloudmusic.exe", "QQMusic.exe",
			"KuGou.exe", "KwMusic.exe", "Spotify.exe", "foobar2000.exe", "AIMP.exe", "哔哩哔哩.exe", "QyClient.exe", "QQLive.exe", "YoukuDesktop.exe",
			"obs64.exe", "Kodi.exe", "mpv.exe", "Honeyview.exe", "ImageGlass.exe", "Huya.exe", "DouyuLive*.exe", "FormatFactory.exe",
		],
	},
	Category {
		chinese: "开发",
		english: "Development",
		programs: &[
			"Code.exe", "Code - Insiders.exe", "Cursor.exe", "Windsurf.exe", "devenv.exe", "idea64.exe", "pycharm64.exe", "webstorm64.exe", "clion64.exe",
			"goland64.exe", "rider64.exe", "datagrip64.exe", "phpstorm64.exe", "studio64.exe", "sublime_text.exe", "notepad++.exe", "HBuilderX.exe",
			"wechatdevtools.exe", "git-bash.exe", "WindowsTerminal.exe", "wt.exe", "Postman.exe", "navicat.exe", "dbeaver.exe", "Docker Desktop.exe",
			"Xshell.exe", "MobaXterm*.exe", "Termius.exe", "putty.exe", "WinSCP.exe", "GitHubDesktop.exe", "Fork.exe", "SourceTree.exe", "Apifox.exe",
		],
	},
	Category {
		chinese: "游戏",
		english: "Games",
		programs: &[
			"steam.exe", "steam://*", "EpicGamesLauncher.exe", "com.epicgames.launcher://*", "WeGame.exe", "Battle.net.exe", "Battle.net Launcher.exe",
			"EADesktop.exe", "Origin.exe", "UbisoftConnect.exe", "upc.exe", "GalaxyClient.exe", "MinecraftLauncher.exe", "HYP.exe", "YuanShen.exe",
			"GenshinImpact.exe", "StarRail.exe", "LeagueClient.exe", "NetEase*Launcher*.exe", "XboxPcApp.exe", "PlayniteDesktopApp.exe",
		],
	},
];

#[cfg(test)]
mod tests {
	use super::*;

	struct Nothing;

	impl RuleContext for Nothing {
		fn target(&self, path: &Path) -> Option<String> {
			(path.extension()? == "lnk").then(|| "C:\\Tools\\Code.exe".to_owned())
		}

		fn category(&self, name: &str) -> &[String] {
			static CODE: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec!["code.exe".to_owned()]);
			if name == "开发" { &CODE } else { &[] }
		}
	}

	fn find(rules: &[OrganizeRule], path: &str, folder: bool) -> Option<String> {
		OrganizeRule::find(rules, Path::new(path), folder, &Nothing).map(|i| rules[i].name.clone())
	}

	/// 对照表由 WPF 版自己的代码算出，见 `fixtures/export`。
	/// 同时有 `\` 和通配符的不比：WPF 版把 `\` 当转义符，说明里给的 `D:\Games\*` 其实匹配不到，这里按说明来。
	#[test]
	fn patterns_match_like_the_wpf_version() {
		let cases: Vec<(String, String, bool, bool)> = serde_json::from_str(include_str!("../../fixtures/matches.json")).unwrap();
		let wrong: Vec<_> = cases
			.iter()
			.filter(|(pattern, ..)| !(pattern.contains('\\') && pattern.contains(['*', '?'])))
			.filter(|(pattern, value, name, target)| name_matches(pattern, Path::new(value)) != *name || target_matches(pattern, value) != *target)
			.collect();
		assert!(wrong.is_empty(), "{wrong:#?}");
	}

	#[test]
	fn folders_can_be_targets() {
		for pattern in ["D:\\Games\\*", "D:\\\\Games\\\\*", "d:\\games"] {
			assert!(target_matches(pattern, "D:\\Games\\a\\b.exe"), "{pattern}");
			assert!(!target_matches(pattern, "D:\\Game\\b.exe"), "{pattern}");
		}
	}

	#[test]
	fn the_first_matching_rule_wins() {
		let mut rules = OrganizeRule::defaults(["开发"]);
		assert_eq!(find(&rules, "C:\\x\\Code.lnk", false).as_deref(), Some("开发"));
		assert_eq!(find(&rules, "C:\\x\\a.PNG", false).as_deref(), Some("图片"));
		assert_eq!(find(&rules, "C:\\x\\a.png", true).as_deref(), Some("文件夹"));
		assert_eq!(find(&rules, "C:\\x\\a.unknown", false).as_deref(), Some("其他"));
		rules.pop();
		assert_eq!(find(&rules, "C:\\x\\a.unknown", false), None);
	}

	#[test]
	fn different_kinds_of_conditions_must_all_match() {
		let rule = OrganizeRule { extensions: "docx，pdf".into(), name_patterns: "报告；合同".into(), ..Default::default() };
		let check = |path: &str, folder| rule.matches(Path::new(path), folder, &Nothing);
		assert!(check("C:\\x\\年度报告.PDF", false) && check("C:\\x\\合同.docx", false));
		assert!(!check("C:\\x\\年度报告.txt", false) && !check("C:\\x\\总结.pdf", false) && !check("C:\\x\\报告", true));
		assert!(!OrganizeRule::default().matches(Path::new("C:\\x\\a"), false, &Nothing));
	}

	#[test]
	fn smart_filters() {
		const MB: u64 = 1024 * 1024;
		let now = SystemTime::now();
		let day = Duration::from_secs(86400);
		let filter = SmartFilter { modified_within_days: Some(7), extensions: "zip".into(), min_size_mb: Some(1.0), ..Default::default() };
		let check = |name: &str, size, age| filter.matches(Path::new(name), size, now - day * age, now);
		assert!(check("C:\\x\\a.zip", Some(MB + 1), 6));
		assert!(!check("C:\\x\\a.zip", Some(MB), 6));
		assert!(!check("C:\\x\\a.zip", Some(MB + 1), 8));
		assert!(!check("C:\\x\\a.txt", Some(MB + 1), 1));
		assert!(!check("C:\\x\\a.zip", None, 1));
		assert!(SmartFilter::default().matches(Path::new("C:\\x"), None, now, now));
		assert_eq!(filter.describe(), "最近 7 天修改 · .zip · 大于 1 MB");
		assert_eq!(SmartFilter::default().describe(), "全部项目");
	}
}
