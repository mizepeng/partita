using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	// 仅在后台测试中注入：只接上「关于」页的 Rust 版卡片，不读开机自启、外部预览工具和配置文件，不检查更新
	internal SettingsWindow(FenceManager manager, bool trialOnly)
	{
		_manager = manager;
		_rules = [];
		_restartReasons = manager.RestartReasons();
		InitializeComponent();
		VersionText.Text = L.VersionLabel(typeof(App).Assembly.GetName().Version?.ToString(3) ?? string.Empty);
		InitRust();
		ShowPage(SettingsPage.About);
		_loading = !trialOnly;
	}

	/// <summary>
	/// 从界面开始试用，和「先试用…」按钮一样先弹出说明，只把最后打开试用版的一步换掉。
	/// </summary>
	internal Task TryFromWindow(Action<string> start) => _manager.RustTrial.BeginAsync(ConfirmTrial, start);
}
