using System.Windows.Controls;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	// 仅在赞助版隔离测试中注入：只接上「关于」页和赞助版入口，不读开机自启、外部预览工具和配置文件，不订阅更新
	internal SettingsWindow(FenceManager manager, SettingsPage page, bool sponsorOnly)
	{
		_manager = manager;
		InitializeComponent();
		_rules = [];
		_restartReasons = manager.RestartReasons();
		BackgroundBox.ItemsSource = BackgroundChoices.Select(b => new ComboBoxItem { Content = b.DisplayName() }).ToList();
		BackgroundBox.SelectedIndex = Array.IndexOf(BackgroundChoices, Settings.DefaultEffect);
		LoadGlassMaterial();
		UpdateBlurControls();
		VersionText.Text = L.VersionLabel(typeof(App).Assembly.GetName().Version?.ToString(3) ?? string.Empty);
		if (sponsorOnly)
		{
			InitSponsor();
		}
		ShowPage(page);
		_loading = false;
	}
}
