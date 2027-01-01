using System.Windows.Controls;
using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	// 仅在后台测试中注入：只接上「关于」页的 Rust 版卡片和「备份」页的列表，不读开机自启、外部预览工具和配置文件，不检查更新
	internal SettingsWindow(FenceManager manager, SettingsPage page)
	{
		_manager = manager;
		_rules = [.. manager.Settings.Rules];
		_restartReasons = manager.RestartReasons();
		InitializeComponent();
		foreach (var name in Enum.GetValues<SettingsPage>())
		{
			((ListBoxItem)NavList.Items[(int)name]).Content = L.SettingsPageName(name);
		}
		VersionText.Text = L.VersionLabel(typeof(App).Assembly.GetName().Version?.ToString(3) ?? string.Empty);
		InitRust();
		LoadBackups();
		ShowPage(page);
		_loading = true;
	}

	/// <summary>
	/// 和点「换成 Rust 版…」一样，能等到结束。
	/// </summary>
	internal Task SwitchFromWindow() => _manager.EditionSwitch.BeginAsync(ConfirmSwitch);
}
