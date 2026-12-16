using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;

namespace MyDesktop.Services;

/// <summary>
/// 由正式桌面启动流程接入。只持久化自动取景偏好，具体显示器、壁纸句柄和系统权限不写入设置。
/// </summary>
internal sealed class GlassCaptureController
{
	readonly FenceManager _manager;
	readonly GlassRenderer _renderer;
	readonly DispatcherTimer _delay = new(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(350) };
	bool _started;
	bool? _borderless;

	public GlassCaptureController(FenceManager manager)
	{
		_manager = manager;
		_renderer = manager.Glass;
		_delay.Tick += (_, _) => Refresh();
	}

	public void Start()
	{
		if (_started || _manager.ShuttingDown)
		{
			return;
		}
		_started = true;
		_renderer.ZonesChanged += Schedule;
		Schedule();
	}

	public void Shutdown()
	{
		_started = false;
		_renderer.ZonesChanged -= Schedule;
		_delay.Stop();
		_renderer.Stop();
	}

	// 合并启动时多个分区连续出现及标签切换的通知，不在窗口布局或渲染锁内开始取景。
	public void Schedule()
	{
		if (_started && _manager.Settings.GlassAutoCapture && !_delay.IsEnabled)
		{
			_delay.Start();
		}
	}

	bool CanConnect(bool allowPreview = false) => _started && !_manager.ShuttingDown && !_manager.Settings.PrivacyMode && !_manager.GlassSuppressed
			&& _manager.Settings.HardwareAcceleration
			&& (_manager.Windows.Any(w => w.IsVisible && w.UsesGlass && !w.IsLockedAway) || allowPreview && _manager.Settings.UsesPreviewCapture())
			&& !_manager.Windows.Any(w => w.IsVisible && w.UsesGlass && w.IsLockedAway) && SessionState.Query().IsActiveAndUnlocked;

	// 已有来源仍覆盖分区时不随悬停、展开或临时的面积变化反复切屏。
	public void Refresh()
	{
		_delay.Stop();
		if (!_started || !_manager.Settings.GlassAutoCapture || _renderer.Pending || _renderer.CaptureFailure is { Stage: not GlassCaptureStage.Source })
		{
			return;
		}
		var areas = _renderer.VisibleAreas();
		if (areas.Length == 0 || _renderer.Source is { } current && GlassLive.ScreenFor([current], areas) != null)
		{
			return;
		}
		if (!CanConnect())
		{
			return;
		}
		var display = GlassLive.ScreenFor(GlassLive.Choices(), areas);
		if (display != null)
		{
			Connect(display, true);
		}
	}

	// 主动停止要跨重启保留。锁屏、断开连接、隐私和系统暂停只停止会话，不修改偏好。
	public void SetAutomatic(bool enabled)
	{
		_delay.Stop();
		if (_manager.Settings.GlassAutoCapture != enabled)
		{
			_manager.Settings.GlassAutoCapture = enabled;
			_manager.SaveSoon();
		}
		_renderer.Select(null);
		if (enabled)
		{
			Refresh();
		}
	}

	public bool SelectManual(GlassSource source)
	{
		if (!Valid(source, true))
		{
			return false;
		}
		// 手动指定的显示器只用于本次运行。来源失效或重启后不改用其他显示器。
		SetAutomatic(false);
		Connect(source, false);
		return true;
	}

	bool Valid(GlassSource source, bool allowPreview) => source.Monitor && CanConnect(allowPreview)
			&& GlassLive.Choices().Contains(source.ForLookup());

	async void Connect(GlassSource source, bool automatic)
	{
		int version = _renderer.BeginConsent();
		bool borderless = _borderless == true;
		if (_borderless == null && OperatingSystem.IsWindowsVersionAtLeast(10, 0, 20348))
		{
			nint operation = 0;
			try
			{
				// 保留 Windows 自己的无边框授权流程。系统拒绝时保留边框，本次运行不重复申请。
				operation = GlassDevice.Capture.RequestBorderless();
				while (_renderer.ConsentCurrent(version))
				{
					if (GlassDevice.Capture.BorderlessResult(operation) is bool allowed)
					{
						_borderless = borderless = allowed;
						break;
					}
					await Task.Delay(50);
				}
			}
			catch (Exception ex) when (ex is not OutOfMemoryException)
			{
				_borderless = false;
				Log.Warn($"无法申请无边框取景，保留系统边框，返回值=0x{ex.HResult:X8}");
			}
			finally
			{
				if (operation != 0)
				{
					System.Runtime.InteropServices.Marshal.Release(operation);
				}
			}
		}
		if (!_renderer.ConsentCurrent(version))
		{
			return;
		}
		if (!Valid(source, !automatic) || automatic && (!_manager.Settings.GlassAutoCapture || GlassLive.ScreenFor([source], _renderer.VisibleAreas()) == null))
		{
			_renderer.EndConsent(version);
			return;
		}
		_renderer.Select(source with { Borderless = borderless }, version, allowPreview: !automatic && _manager.Settings.UsesPreviewCapture());
	}
}
