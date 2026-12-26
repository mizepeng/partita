using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Views;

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

	// 供启动日志使用。等待授权、已选源和真正取得可用画面是不同阶段。
	internal string StartupStatus()
	{
		if (!_manager.Settings.HardwareAcceleration)
		{
			return "硬件加速关闭";
		}
		if (_manager.Settings.PrivacyMode)
		{
			return "隐私模式暂停";
		}
		if (_renderer.Pending)
		{
			return "等待系统授权";
		}
		if (FlyingIcon.DeferCapture && (_manager.Settings.GlassAutoCapture || _renderer.Source != null))
		{
			return "动画降级，延后取景";
		}
		return _renderer.Status switch
		{
			GlassFeedStatus.Off when !_manager.Settings.GlassAutoCapture => "已关闭",
			GlassFeedStatus.Off when !_started => "尚未启动",
			GlassFeedStatus.Off => _delay.IsEnabled ? "等待自动取景" : "未连接",
			GlassFeedStatus.Starting => "已选源，等待可用画面",
			GlassFeedStatus.Running => "运行中",
			GlassFeedStatus.Partial => "部分分区运行中",
			GlassFeedStatus.Occluded => "全部遮挡",
			GlassFeedStatus.Checking => "核验遮挡中",
			GlassFeedStatus.Unavailable => "不可用",
			GlassFeedStatus.Stopped => "已停止",
			GlassFeedStatus.Paused => "已暂停",
			GlassFeedStatus.PreviewReady => "仅预览待命",
		};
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

	// 只发布允许使用的范围。拖动时渲染线程直接根据窗口位置调度，不等待定时器或跨线程重新选屏。
	public void Refresh() => Refresh(false);

	public void RequestPreview()
	{
		if (_renderer.Source == null && _renderer.Status != GlassFeedStatus.Unavailable)
		{
			Refresh(true);
		}
	}

	void Refresh(bool preview)
	{
		_delay.Stop();
		if (!_started || !_manager.Settings.GlassAutoCapture || _renderer.Pending)
		{
			return;
		}
		var current = _renderer.Sources;
		if ((!preview && current.Length == 0 && _renderer.VisibleAreas().Length == 0) || !CanConnect(preview || current.Length > 0))
		{
			return;
		}
		var displays = GlassLive.Choices().ToArray();
		if (current.Length == displays.Length && current.All(s => displays.Contains(s.ForLookup())))
		{
			return;
		}
		if (displays.Length == 0)
		{
			_renderer.Stop();
			return;
		}
		Connect(displays, true);
	}

	public void DisplaysChanged()
	{
		_renderer.EndConsent();
		if (!_started)
		{
			return;
		}
		var current = _renderer.Sources;
		if (current.Length > 0)
		{
			var choices = GlassLive.Choices();
			var valid = current.Where(s => choices.Contains(s.ForLookup())).ToArray();
			if (valid.Length != current.Length)
			{
				_renderer.SelectDisplays(valid, allowPreview: _manager.Settings.UsesPreviewCapture());
				_manager.Preview.SyncCapture();
				_manager.SettingsAppearance.SyncCapture();
			}
		}
		Schedule();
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
		_manager.Preview.StopCapture();
		_manager.SettingsAppearance.StopCapture();
		if (enabled)
		{
			Refresh();
		}
	}

	public bool SelectManual(GlassSource[] sources)
	{
		if (!Valid(sources))
		{
			return false;
		}
		// 手动范围只用于本次运行。某台显示器失效时不替换为另一台。
		SetAutomatic(false);
		Connect(sources, false);
		return true;
	}

	bool Valid(GlassSource[] sources)
	{
		if (sources.Length == 0 || !CanConnect(true) || sources.DistinctBy(s => s.Handle).Count() != sources.Length)
		{
			return false;
		}
		var displays = GlassLive.Choices();
		return sources.All(s => s.Monitor && displays.Contains(s.ForLookup()));
	}

	async void Connect(GlassSource[] sources, bool automatic)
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
		if (automatic != _manager.Settings.GlassAutoCapture || !Valid(sources))
		{
			_renderer.EndConsent(version);
			return;
		}
		_renderer.SelectDisplays(sources.Select(s => s with { Borderless = borderless }).ToArray(), version,
				allowPreview: _manager.Settings.UsesPreviewCapture());
	}
}
