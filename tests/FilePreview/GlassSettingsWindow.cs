using System.Windows.Controls;
using MyDesktop.Models;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	// 仅在隔离测试中注入。加载真实设置页和点击处理，不访问开机自启、外部预览工具或自定义配置。
	internal SettingsWindow(FenceManager manager, SettingsPage page)
	{
		_manager = manager;
		InitializeComponent();
		_rules = [];
		_restartReasons = manager.RestartReasons();
		BackgroundBox.ItemsSource = BackgroundChoices.Select(b => new ComboBoxItem { Content = b.DisplayName() }).ToList();
		BackgroundBox.SelectedIndex = Array.IndexOf(BackgroundChoices, Settings.DefaultEffect);
		LoadGlassMaterial();
		UpdateBlurControls();
		ShowPage(page);
		_loading = false;
	}
}
