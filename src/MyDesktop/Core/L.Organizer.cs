namespace MyDesktop.Core;

/// <summary>
/// 一键整理、整理规则、快捷方式分类表和智能分区条件的文字。
/// </summary>
internal static partial class L
{
	// 默认整理规则的名字（新建时按当时的界面语言写入，之后是用户数据，不再翻译）
	public static string RuleShortcuts => T("快捷方式", "Shortcuts");

	public static string RuleFolders => T("文件夹", "Folders");

	public static string RuleDocuments => T("文档", "Documents");

	public static string RulePictures => T("图片", "Pictures");

	public static string RuleMedia => T("影音", "Audio & video");

	public static string RuleArchives => T("压缩包", "Archives");

	public static string RulePrograms => T("程序", "Programs");

	public static string RuleOther => T("其他", "Other");

	// 一键整理
	public static string TidyUpTitle => T("一键整理桌面", "Tidy up desktop");

	public static string TidyUpNothing => T("桌面上没有需要整理的图标。", "There are no icons on the desktop to tidy up.");

	public static string TidyUpTableUnreadable(string file, string error)
	{
		return T($"快捷方式分类表 {file} 读不出来，按快捷方式类别的规则这次不会生效：\n\n{error}",
				$"The shortcut category list {file} can't be read, so rules that use shortcut categories won't work this time:\n\n{error}");
	}

	/// <summary>
	/// 整理规则用到的类别分类表里没有（恢复了旧备份、改过分类表等）。
	/// </summary>
	/// <param name="ambiguous">同一个内置类别的两种写法都被规则用到、重建分类表时没法确定用哪个的类别（「游戏 / Games」）。</param>
	public static string TidyUpCategoriesMissing(string file, IReadOnlyList<string> missing, IReadOnlyList<string> ambiguous)
	{
		var zh = $"整理规则用到的这些快捷方式类别在分类表 {file} 里没有，按这些类别的规则这次不会生效：\n\n{string.Join("、", missing.Select(c => $"「{c}」"))}";
		var en = $"These shortcut categories used by your rules aren't in the category list {file}, so those rules won't work this "
				+ $"time:\n\n{string.Join(", ", missing.Select(c => $"\"{c}\""))}";
		if (ambiguous.Count > 0)
		{
			zh += $"\n\n{string.Join("、", ambiguous)} 是同一个内置类别的中英文两种写法，规则两种都用了，生成分类表时没法确定用哪个，就都没有写进去。";
			en += $"\n\n{string.Join(", ", ambiguous)} are the Chinese and English names of the same built-in category. Your rules use both, so neither was added when the list "
					+ "was created.";
		}
		zh += "\n\n可以在设置「整理规则」页点「编辑分类表」加上这些类别，或者修改规则里的类别名。";
		en += "\n\nTo fix this, click \"Edit category list\" on the Rules page in settings and add these categories, or change the category in the rules.";
		return T(zh, en);
	}

	public static string TidyUpAnyway => T("仍然整理", "Tidy up anyway");

	public static string TidyUpConfirm(int total, IReadOnlyList<(string Name, int Count)> groups)
	{
		var zhSummary = string.Join("\n", groups.Select(g => $"    · {g.Name}：{g.Count} 个"));
		var enSummary = string.Join("\n", groups.Select(g => $"    · {g.Name}: {g.Count}"));
		return T($"将把桌面上的 {total} 个图标归入 {groups.Count} 个分区：\n\n{zhSummary}\n\n只是归类显示，文件仍留在桌面文件夹里，不会被移动；随时可以把图标拖回桌面。",
				$"{(total == 1 ? "1 desktop icon" : $"{total} desktop icons")} will be sorted into {(groups.Count == 1 ? "1 zone" : $"{groups.Count} zones")}:\n\n{enSummary}\n\n"
				+ "This only changes how they're shown. The files stay in your Desktop folder and aren't moved, and you can drag icons back to the desktop at any time.");
	}

	public static string TidyUpStart => T("开始整理", "Tidy up");

	public static string TidyUpFailed(string error) => T($"整理时出错：{error}", $"Something went wrong while tidying up: {error}");

	// 从图标右键菜单添加整理规则
	public static string AddRuleTitle => T("添加整理规则", "Add rule");

	public static string AddRuleExtensions(IEnumerable<string> extensions)
	{
		return T($"    · 扩展名为 {string.Join("、", extensions)} 的文件", $"    · Files with the extension {string.Join(", ", extensions)}");
	}

	public static string AddRuleFolders => T("    · 所有文件夹", "    · All folders");

	public static string AddRuleTargets(IEnumerable<string> targets)
	{
		return T($"    · 指向 {string.Join("、", targets)} 的快捷方式", $"    · Shortcuts to {string.Join(", ", targets)}");
	}

	public static string AddRuleNoType => T("这些图标既没有扩展名也不是能读出目标的快捷方式，没法按类型建规则。",
			"These icons have no extension and aren't shortcuts with a readable target, so a rule can't be made from their type.");

	public static string AddRuleConfirm(string title, IEnumerable<string> lines)
	{
		var list = string.Join("\n", lines);
		return T($"以后整理桌面时，下面这些项目归入「{title}」分区：\n\n{list}\n\n新规则排在整理规则的最前面，可以在设置的「整理规则」里修改。已经在桌面上的图标不受影响，下次一键整理或自动整理新文件时才按它归入。",
				$"From now on, tidying up puts these items in the \"{title}\" zone:\n\n{list}\n\n"
				+ "The new rule goes at the top of your rules, and you can change it on the Rules page in settings. Icons already on the desktop aren't affected; the rule "
				+ "applies the next time you tidy up or new files are tidied automatically.");
	}

	public static string AddRuleButton => T("添加规则", "Add rule");

	// 快捷方式分类表文件开头的说明（生成时按当时的界面语言写）
	public static string[] CategoryFileHeader =>
	[
		T($"// {ProductName} 快捷方式分类表：整理规则里的「快捷方式类别」按这里的列表归类快捷方式。",
				$"// {ProductName} shortcut category list: rules with a \"shortcut category\" sort shortcuts by the lists here."),
		T("// 格式：\"类别名\": [ \"目标程序\", ... ]，可以增删类别和程序，保存后下次整理生效。",
				"// Format: \"Category\": [ \"Program\", ... ]. Add or remove categories and programs freely; changes apply the next time you tidy up."),
		T("// 程序写 exe 文件名（如 \"Photoshop.exe\"），可以用 * 和 ? 通配（如 \"gimp*.exe\"）；",
				"// Write programs as exe file names (such as \"Photoshop.exe\"); * and ? are wildcards (such as \"gimp*.exe\")."),
		T("// 含有 \\ / : 的按完整目标匹配，如 \"D:\\\\Games\\\\*\"、网址快捷方式 \"steam://*\"。不区分大小写。",
				"// Entries containing \\ / : match the full target, such as \"D:\\\\Games\\\\*\" or the web shortcut \"steam://*\". Case doesn't matter."),
		T("// 新加的类别要在设置的「整理规则」里建一条规则，「快捷方式类别」填类别名才会用上。",
				"// To use a new category, add a rule on the Rules page in settings and enter the category name as its shortcut category."),
	];

	public static string CategoryTableUnreadable(string file, string error)
	{
		return T($"快捷方式分类表读不出来：\n\n{error}\n\n请先改好 {file}。", $"The shortcut category list can't be read:\n\n{error}\n\nFix {file} first.");
	}

	public static string CategoryTableEmpty => T("文件内容为空", "The file is empty");

	// 智能分区条件的简短说明（分区标题的提示里）
	public static string SmartModifiedWithin(int days) => T($"最近 {days} 天修改", days == 1 ? "Modified in the last day" : $"Modified in the last {days} days");

	public static string SmartNameIs(string patterns) => T($"名称 {patterns}", $"Name {patterns}");

	public static string SmartLargerThan(double mb) => T($"大于 {mb} MB", $"Larger than {mb} MB");

	public static string SmartSmallerThan(double mb) => T($"小于 {mb} MB", $"Smaller than {mb} MB");

	public static string SmartSubfoldersToo => T("子文件夹里也筛选", "Subfolders filtered too");

	public static string SmartAllItems => T("全部项目", "All items");

	// 智能分区模板
	public static string TemplateRecentDownloads => T("最近 7 天的下载", "Downloads from the last 7 days");

	public static string TemplateLargeDownloads => T("下载里大于 1 GB 的文件", "Downloads larger than 1 GB");

	public static string TemplateInstallers => T("下载的安装包", "Downloaded installers");

	public static string TemplateArchives => T("下载的压缩包", "Downloaded archives");

	public static string TemplateRecentDocuments => T("最近 30 天的文档", "Documents from the last 30 days");

	public static string DownloadsFolderUnavailable => T("取不到「下载」文件夹的位置", "Couldn't find the Downloads folder");
}
