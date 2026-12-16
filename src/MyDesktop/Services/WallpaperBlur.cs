using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Microsoft.Win32;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 分区的毛玻璃背景。系统的模糊对分区这类不激活的窗口不起作用（见 AGENTS.md），改为自己画：
/// 按各显示器的壁纸和契合度把壁纸画成缩小的图并模糊，拼成覆盖整个虚拟屏幕的一张图，分区按自己在屏幕上的位置截取对应的一块铺在背景颜色下面。
/// 分区下面只有壁纸（散放图标会避开分区），看上去就和毛玻璃一样。壁纸设置由资源管理器提供（跨进程 COM），在后台线程读取，资源管理器无响应时不会拖住界面。
/// 屏幕上的壁纸是动态的（Wallpaper Engine 等动态壁纸、视频壁纸）或读不出图片时没有图，分区显示为半透明，动画直接透出来。
/// </summary>
internal sealed class WallpaperBlur
{
	/// <summary>
	/// 动态壁纸时的签名，与任何静态壁纸的签名都不同。
	/// </summary>
	const string LiveSignature = "live";

	/// <summary>
	/// 缩小后绘制再模糊，缩小后的模糊半径保持 6 像素：模糊后的图放大显示依然平滑，绘制和内存开销都很小。
	/// 模糊得轻时缩得少（最多画成一半大小），模糊程度默认（6）时是 1/8；缩小后的半径太小时放大显示看得出一格一格的（实测半径 1 时）。
	/// </summary>
	const double ScaledRadius = 6;

	// 分区壁纸和预览实时画面共用同一档位换算。低分辨率纹理上的高斯半径固定为六个像素。
	internal static double ScaleFor(double radius) => Math.Min(0.5, ScaledRadius / (radius * 8));

	/// <summary>
	/// 解码壁纸文件时的最大宽度，模糊后看不出细节，没必要按原尺寸解码。
	/// </summary>
	const int MaxDecodeWidth = 1024;

	/// <summary>
	/// 系统缓存的当前壁纸，换壁纸（包括幻灯片放映换图）时会更新。
	/// </summary>
	static readonly string TranscodedWallpaper = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"Microsoft\Windows\Themes\TranscodedWallpaper");

	readonly DispatcherTimer _checkTimer;
	RECT _bounds;
	string? _signature;
	string? _quickSignature;
	bool _refreshing;
	bool _pending;

	public WallpaperBlur()
	{
		// 幻灯片放映换图、动态壁纸开关都不一定有通知，每秒比对一次（只读注册表、文件时间和窗口，开销很小）
		_checkTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
		_checkTimer.Tick += (_, _) => CheckForChanges();
	}

	/// <summary>
	/// 模糊壁纸换了。
	/// </summary>
	public event Action? Changed;

	/// <summary>
	/// 模糊程度：屏幕上的模糊半径约为它的 8 倍（物理像素），默认 6 约 50 像素；改了以后调 Refresh 重画。
	/// </summary>
	public double BlurRadius { get; set; } = 6;

	// 现在这张模糊壁纸相对屏幕像素的缩小比例
	double _scale = 1 / 8.0;

	/// <summary>
	/// 这次换图是不是换了壁纸（而不只是改了模糊程度）：换壁纸时分区的毛玻璃淡入，只改模糊程度时直接换，拖动拉条时不会一闪一闪。
	/// </summary>
	public bool WallpaperChanged { get; private set; }

	/// <summary>
	/// 覆盖整个虚拟屏幕的模糊壁纸；还没读到或读取失败时为 null。
	/// </summary>
	public BitmapSource? Image { get; private set; }

	/// <summary>
	/// 屏幕上的范围（物理像素）在模糊壁纸里对应的区域，用作分区背景画刷的 Viewbox。
	/// </summary>
	public Rect ViewboxFor(RECT rect)
	{
		return new Rect((rect.Left - _bounds.Left) * _scale, (rect.Top - _bounds.Top) * _scale, rect.Width * _scale, rect.Height * _scale);
	}

	bool _blur;
	bool _glass;
	string? _glassSignature;
	public GlassImage[] GlassImages { get; private set; } = [];

	/// <summary>
	/// 分别管理清晰壁纸与低分辨率毛玻璃的使用者。只修改毛玻璃半径时不重建显存里的清晰图。
	/// </summary>
	public void SetUsage(bool blur, bool glass)
	{
		if (_blur == blur && _glass == glass)
		{
			return;
		}
		// 快速切换时可能回到相同的签名，但上次图像已经释放，仍需要重新读取。
		_signature = null;
		_blur = blur;
		_glass = glass;
		if (!glass)
		{
			GlassImages = [];
			_glassSignature = null;
		}
		if (!blur)
		{
			Image = null;
		}
		if (blur || glass)
		{
			_checkTimer.Start();
			Refresh();
			return;
		}
		_checkTimer.Stop();
		_quickSignature = null;
	}

	/// <summary>
	/// 比较注册表里的壁纸设置、系统缓存的当前壁纸和有没有动态壁纸，变了就重新读取。
	/// </summary>
	void CheckForChanges()
	{
		var quick = QuickSignature();
		if (quick != _quickSignature)
		{
			_quickSignature = quick;
			Refresh();
		}
	}

	/// <summary>
	/// 重新读取壁纸设置，壁纸、契合度或显示器有变化时重画；正在读取时再次调用会在读完后再读一遍。
	/// </summary>
	public async void Refresh()
	{
		if (!_checkTimer.IsEnabled)
		{
			return;
		}
		if (_refreshing)
		{
			_pending = true;
			return;
		}
		_refreshing = true;
		try
		{
			do
			{
				_pending = false;
				var live = LiveAreas();
				if (live.Length != 0 && !_glass)
				{
					SetImage(null, LiveSignature);
					continue;
				}
				var monitors = await Task.Run(ReadMonitors).WaitAsync(TimeSpan.FromSeconds(10));
				if (_pending || !_checkTimer.IsEnabled)
				{
					continue;
				}
				bool blur = _blur, glass = _glass;
				double radius = BlurRadius;
				var source = AreaKey(live) + "|" + string.Join("|", monitors.Select(m => m.Signature));
				var signature = $"{blur},{glass},{radius}#{source}";
				if (signature == _signature)
				{
					continue;
				}
				var sharp = GlassImages;
				if (glass && _glassSignature != source)
				{
					// 先撤掉过期取景，慢速文件解码期间不显示旧壁纸。
					if (sharp.Length != 0)
					{
						GlassImages = [];
						_glassSignature = null;
						Changed?.Invoke();
					}
					// 只过滤实际被播放器覆盖的显示器，另一块屏幕仍可折射自己的静态壁纸。
					var visible = monitors.Where(m => !live.Any(m.Rect.IntersectsWith)).ToList();
					sharp = await Task.Run(() => RenderGlass(visible));
				}
				var images = blur && live.Length == 0 && !_pending ? await Task.Run(() => LoadImages(monitors, MaxDecodeWidth)) : null;
				if (_pending || !_checkTimer.IsEnabled)
				{
					continue;
				}
				if (!live.AsSpan().SequenceEqual(LiveAreas()))
				{
					_pending = true;
					SetImage(null, LiveSignature);
					continue;
				}
				GlassImages = sharp;
				_glassSignature = glass ? source : null;
				BitmapSource? image = null;
				if (images != null && monitors.All(m => m.Path.Length == 0 || images.ContainsKey(m.Path)))
				{
					_scale = ScaleFor(radius);
					(image, _bounds) = Render(monitors, images, _scale);
				}
				SetImage(image, signature);
			}
			while (_pending && _checkTimer.IsEnabled);
		}
		catch (Exception ex)
		{
			Log.Warn("读取桌面壁纸失败，分区背景暂时显示为半透明", ex);
			SetImage(null, LiveSignature);
		}
		finally
		{
			_refreshing = false;
			if (_pending && _checkTimer.IsEnabled)
			{
				Refresh();
			}
		}
	}

	void SetImage(BitmapSource? image, string signature)
	{
		if (!_checkTimer.IsEnabled || signature == _signature)
		{
			return;
		}
		if (signature == LiveSignature)
		{
			GlassImages = [];
			_glassSignature = null;
		}
		Image = image;
		// 签名里 # 后面是壁纸本身，前面是模糊半径
		WallpaperChanged = _signature == null || _signature[(_signature.IndexOf('#') + 1)..] != signature[(signature.IndexOf('#') + 1)..];
		_signature = signature;
		Changed?.Invoke();
	}

	static RECT[] LiveAreas() => WallpaperWindows().Select(hwnd => GetWindowRect(hwnd))
			.Where(r => r.Width > 0 && r.Height > 0).OrderBy(r => r.Left).ThenBy(r => r.Top).ThenBy(r => r.Right).ThenBy(r => r.Bottom).ToArray();

	static string AreaKey(RECT[] areas) => string.Join("|", areas.Select(r => $"{r.Left},{r.Top},{r.Right},{r.Bottom}"));

	static string QuickSignature()
	{
		using var desktop = Registry.CurrentUser.OpenSubKey(@"Control Panel\Desktop");
		using var colors = Registry.CurrentUser.OpenSubKey(@"Control Panel\Colors");
		long written = File.Exists(TranscodedWallpaper) ? File.GetLastWriteTimeUtc(TranscodedWallpaper).Ticks : 0;
		string file = $"{desktop?.GetValue("WallPaper")}|{desktop?.GetValue("WallpaperStyle")}|{desktop?.GetValue("TileWallpaper")}";
		return $"{file}|{colors?.GetValue("Background")}|{written}|{AreaKey(LiveAreas())}";
	}

	/// <summary>
	/// Wallpaper Engine、Lively 等动态壁纸把自己的窗口挂在桌面最底层播放：挂在 Progman 或资源管理器的 WorkerW 下面
	/// （新版系统 WorkerW 本身也挂在 Progman 下面）。这些地方平时只有资源管理器自己的窗口，出现别的程序的可见窗口就是动态壁纸。
	/// </summary>
	internal static bool HasLiveWallpaper() => WallpaperWindows().Count != 0;

	// 动态壁纸没有可用于毛玻璃的静态底图。只限制新的选择，不改写用户已有设置。
	internal static bool CanSelect(Models.BackgroundEffect effect, bool live) => effect != Models.BackgroundEffect.Blur || !live;

	internal static List<nint> WallpaperWindows()
	{
		var found = new List<nint>();
		var progman = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Progman", null);
		if (progman == IntPtr.Zero || GetWindowThreadProcessId(progman, out uint explorer) == 0)
		{
			return found;
		}
		var hosts = new List<IntPtr> { progman };
		for (var child = FindWindowEx(progman, IntPtr.Zero, "WorkerW", null); child != IntPtr.Zero; child = FindWindowEx(progman, child, "WorkerW", null))
		{
			hosts.Add(child);
		}
		EnumWindows((hwnd, _) =>
		{
			if (IsWindowVisible(hwnd) && GetClassName(hwnd) == "WorkerW" && GetWindowThreadProcessId(hwnd, out uint owner) != 0 && owner == explorer)
			{
				hosts.Add(hwnd);
			}
			return true;
		}, IntPtr.Zero);
		foreach (var host in hosts)
		{
			for (var child = FindWindowEx(host, IntPtr.Zero, null, null); child != IntPtr.Zero; child = FindWindowEx(host, child, null, null))
			{
				if (IsWindowVisible(child) && GetWindowThreadProcessId(child, out uint owner) != 0 && owner != explorer)
				{
					found.Add(child);
				}
			}
		}
		return found;
	}

	/// <summary>
	/// 在后台线程读取各显示器的范围、壁纸文件、契合度和背景色。
	/// </summary>
	static List<MonitorWallpaper> ReadMonitors()
	{
		var wallpaper = (IDesktopWallpaper)new DesktopWallpaperClass();
		try
		{
			var position = wallpaper.GetPosition();
			uint color = wallpaper.GetBackgroundColor();
			var background = Color.FromRgb((byte)color, (byte)(color >> 8), (byte)(color >> 16));
			var found = new List<(RECT Rect, string Path)>();
			COMException? skipped = null;
			uint count = wallpaper.GetMonitorDevicePathCount();
			for (uint i = 0; i < count; i++)
			{
				var id = wallpaper.GetMonitorDevicePathAt(i);
				RECT rect;
				try
				{
					rect = wallpaper.GetMonitorRECT(id);
				}
				catch (COMException ex) when (DesktopHost.IsWindows10)
				{
					// Win10 上列表里没接上（或刚断开）的显示器 GetMonitorRECT 直接返回 E_FAIL，而不是空范围（用户日志 0x80004005），
					// 以前整次读取因此失败、毛玻璃退回半透明。只跳过这一个显示器，其余照常（读完后再核对显示器个数）
					Log.Info($"跳过读不出范围的显示器（0x{ex.HResult:X8}）：{id}");
					skipped = ex;
					continue;
				}
				// 列表里还有没接上的显示器，它们的范围是空的
				if (rect.Width <= 0 || rect.Height <= 0)
				{
					continue;
				}
				var path = wallpaper.GetWallpaper(id) ?? string.Empty;
				found.Add((rect, File.Exists(path) ? path : string.Empty));
			}
			// 跳过的若是接着的显示器（读到的比实际接着的少），拼出来的图缺一块，照以前整次失败、退回半透明
			if (skipped != null && found.Count < GetSystemMetrics(SM_CMONITORS))
			{
				throw new InvalidOperationException($"读到 {found.Count} 个显示器的范围，实际接着 {GetSystemMetrics(SM_CMONITORS)} 个", skipped);
			}
			var span = found.Count == 0 ? default : found.Select(m => m.Rect).Aggregate(Union);
			return found.Select(m => new MonitorWallpaper(m.Rect, span, m.Path, position, background)).ToList();
		}
		finally
		{
			Marshal.FinalReleaseComObject(wallpaper);
		}
	}

	static GlassImage[] RenderGlass(List<MonitorWallpaper> monitors)
	{
		if (monitors.Count == 0)
		{
			return [];
		}
		// 以实际显示面积限制分配，避免超大虚拟桌面或畸形显示器数据耗尽内存。
		if (monitors.Sum(m => (long)m.Rect.Width * m.Rect.Height) > 64L * 1024 * 1024)
		{
			Log.Warn("液态玻璃壁纸总面积过大，仅显示玻璃反光");
			return [];
		}
		var images = LoadImages(monitors, Math.Min(16384, monitors[0].Span.Width));
		var result = new List<GlassImage>();
		foreach (var m in monitors)
		{
			if (m.Path.Length == 0 || !images.TryGetValue(m.Path, out var image))
			{
				continue;
			}
			var bitmap = RenderMonitor(m, image, 1, true);
			int stride = checked(m.Rect.Width * 4);
			var pixels = new byte[checked(stride * m.Rect.Height)];
			bitmap.CopyPixels(pixels, stride, 0);
			result.Add(new GlassImage(m.Rect.Left, m.Rect.Top, m.Rect.Width, m.Rect.Height, pixels));
		}
		return result.ToArray();
	}

	static Dictionary<string, WallpaperImage> LoadImages(List<MonitorWallpaper> monitors, int maxWidth)
	{
		var images = new Dictionary<string, WallpaperImage>(StringComparer.OrdinalIgnoreCase);
		foreach (var path in monitors.Select(m => m.Path).Where(p => p.Length > 0).Distinct(StringComparer.OrdinalIgnoreCase))
		{
			try
			{
				images[path] = LoadImage(path, maxWidth);
			}
			catch (Exception ex)
			{
				Log.Warn($"读取壁纸文件失败：{path}", ex);
			}
		}
		return images;
	}

	static WallpaperImage LoadImage(string path, int maxWidth)
	{
		int width, height;
		using (var stream = File.OpenRead(path))
		{
			var frame = BitmapDecoder.Create(stream, BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreColorProfile, BitmapCacheOption.None).Frames[0];
			(width, height) = (frame.PixelWidth, frame.PixelHeight);
		}
		var bitmap = new BitmapImage();
		bitmap.BeginInit();
		bitmap.UriSource = new Uri(path);
		bitmap.CacheOption = BitmapCacheOption.OnLoad;
		// 幻灯片或其他应用可能在同一路径覆盖壁纸，按本次文件内容解码。
		bitmap.CreateOptions = BitmapCreateOptions.IgnoreColorProfile | BitmapCreateOptions.IgnoreImageCache;
		// 长图还要限制解码高度，防止窄而极高的图片占满内存。
		int limit = Math.Max(1, (int)Math.Min(maxWidth, Math.Min(16384.0 * width / height, Math.Sqrt(64.0 * 1024 * 1024 * width / height))));
		bitmap.DecodePixelWidth = Math.Min(width, limit);
		bitmap.EndInit();
		bitmap.Freeze();
		return new WallpaperImage(bitmap, width, height);
	}

	/// <summary>
	/// 各显示器分别画好、模糊，再按位置拼成覆盖整个虚拟屏幕的一张图。
	/// </summary>
	static (BitmapSource? Image, RECT Bounds) Render(List<MonitorWallpaper> monitors, Dictionary<string, WallpaperImage> images, double scale)
	{
		if (monitors.Count == 0)
		{
			return (null, default);
		}
		var bounds = monitors[0].Span;
		var canvas = new DrawingVisual();
		using (var dc = canvas.RenderOpen())
		{
			foreach (var monitor in monitors)
			{
				var blurred = RenderMonitor(monitor, images.GetValueOrDefault(monitor.Path), scale);
				dc.DrawImage(blurred, new Rect((monitor.Rect.Left - bounds.Left) * scale, (monitor.Rect.Top - bounds.Top) * scale, blurred.PixelWidth, blurred.PixelHeight));
			}
		}
		var result = new RenderTargetBitmap(Scaled(bounds.Width, scale), Scaled(bounds.Height, scale), 96, 96, PixelFormats.Pbgra32);
		result.Render(canvas);
		result.Freeze();
		return (result, bounds);
	}

	/// <summary>
	/// 一个显示器上的壁纸：先按契合度画出来，再模糊；四周按镜像外延一圈再模糊，免得靠近屏幕边缘的地方发暗。
	/// </summary>
	static BitmapSource RenderMonitor(MonitorWallpaper monitor, WallpaperImage? image, double scale, bool unblurred = false)
	{
		int width = Scaled(monitor.Rect.Width, scale);
		int height = Scaled(monitor.Rect.Height, scale);
		var area = new Rect(0, 0, width, height);
		var sharp = new DrawingVisual();
		using (var dc = sharp.RenderOpen())
		{
			dc.DrawRectangle(new SolidColorBrush(monitor.Background), null, area);
			if (image != null)
			{
				dc.PushClip(new RectangleGeometry(area));
				if (monitor.Position == WallpaperPosition.Tile)
				{
					var tiles = new ImageBrush(image.Bitmap)
					{
						TileMode = TileMode.Tile,
						ViewportUnits = BrushMappingMode.Absolute,
						Viewport = new Rect(0, 0, image.Width * scale, image.Height * scale),
					};
					dc.DrawRectangle(tiles, null, area);
				}
				else
				{
					// 跨屏时一张图铺满所有显示器合起来的范围，这里只画落在本显示器上的部分
					var frame = monitor.Position == WallpaperPosition.Span
							? new Rect((monitor.Span.Left - monitor.Rect.Left) * scale, (monitor.Span.Top - monitor.Rect.Top) * scale, Scaled(monitor.Span.Width, scale), Scaled(monitor.Span.Height, scale))
							: area;
					dc.DrawImage(image.Bitmap, Place(image, frame, monitor.Position, scale));
				}
				dc.Pop();
			}
		}
		var sharpBitmap = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
		sharpBitmap.Render(sharp);
		if (unblurred)
		{
			sharpBitmap.Freeze();
			return sharpBitmap;
		}
		var blurred = new DrawingVisual { Effect = new BlurEffect { Radius = ScaledRadius, KernelType = KernelType.Gaussian, RenderingBias = RenderingBias.Quality } };
		using (var dc = blurred.RenderOpen())
		{
			var mirror = new ImageBrush(sharpBitmap) { TileMode = TileMode.FlipXY, ViewportUnits = BrushMappingMode.Absolute, Viewport = area };
			double pad = ScaledRadius * 3;
			dc.DrawRectangle(mirror, null, new Rect(-pad, -pad, width + pad * 2, height + pad * 2));
		}
		var result = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
		result.Render(blurred);
		result.Freeze();
		return result;
	}

	/// <summary>
	/// 壁纸在画框中的位置和大小，与系统「选择契合度」一致；居中按原尺寸，其余按画框缩放。
	/// 填充、跨区时图片比画框高的，系统上面裁掉多出部分的三分之一、下面裁三分之二，不是上下居中；比画框宽的左右居中（实测，
	/// 用偏高、偏宽、需要放大的几种测试图设成壁纸后量屏幕上的位置）。按居中算的话，毛玻璃比后面的壁纸往上偏。
	/// </summary>
	static Rect Place(WallpaperImage image, Rect frame, WallpaperPosition position, double scale)
	{
		double fit = Math.Min(frame.Width / image.Width, frame.Height / image.Height);
		double fill = Math.Max(frame.Width / image.Width, frame.Height / image.Height);
		var (width, height) = position switch
		{
			WallpaperPosition.Center => (image.Width * scale, image.Height * scale),
			WallpaperPosition.Stretch or WallpaperPosition.Tile => (frame.Width, frame.Height),
			WallpaperPosition.Fit => (image.Width * fit, image.Height * fit),
			WallpaperPosition.Fill or WallpaperPosition.Span => (image.Width * fill, image.Height * fill),
		};
		bool topThird = position is WallpaperPosition.Fill or WallpaperPosition.Span && height > frame.Height;
		double top = frame.Y + (frame.Height - height) / (topThird ? 3 : 2);
		return new Rect(frame.X + (frame.Width - width) / 2, top, width, height);
	}

	static int Scaled(int pixels, double scale) => Math.Max(1, (int)Math.Round(pixels * scale));

	static RECT Union(RECT a, RECT b) => new(Math.Min(a.Left, b.Left), Math.Min(a.Top, b.Top), Math.Max(a.Right, b.Right), Math.Max(a.Bottom, b.Bottom));

	sealed record WallpaperImage(BitmapSource Bitmap, int Width, int Height);

	/// <summary>
	/// 一个显示器的壁纸设置；Span 是所有显示器合起来的范围（跨屏契合度用）。
	/// </summary>
	sealed record MonitorWallpaper(RECT Rect, RECT Span, string Path, WallpaperPosition Position, Color Background)
	{
		public string Signature { get; } = $"{Rect.Left},{Rect.Top},{Rect.Right},{Rect.Bottom}:{Position}:{Background}:{Path}:"
				+ (Path.Length > 0 ? File.GetLastWriteTimeUtc(Path).Ticks : 0);
	}

	/// <summary>
	/// 壁纸契合度，数值与 DESKTOP_WALLPAPER_POSITION 一致。
	/// </summary>
	enum WallpaperPosition
	{
		Center,
		Tile,
		Stretch,
		Fit,
		Fill,
		Span,
	}

	[ComImport]
	[Guid("B92B56A9-8B55-4E14-9A89-0199BBB6F93B")]
	[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
	interface IDesktopWallpaper
	{
		void SetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string? monitorId, [MarshalAs(UnmanagedType.LPWStr)] string wallpaper);

		[return: MarshalAs(UnmanagedType.LPWStr)]
		string? GetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string? monitorId);

		[return: MarshalAs(UnmanagedType.LPWStr)]
		string GetMonitorDevicePathAt(uint monitorIndex);

		uint GetMonitorDevicePathCount();

		RECT GetMonitorRECT([MarshalAs(UnmanagedType.LPWStr)] string monitorId);

		void SetBackgroundColor(uint color);

		uint GetBackgroundColor();

		void SetPosition(WallpaperPosition position);

		WallpaperPosition GetPosition();
	}

	[ComImport]
	[Guid("C2CF3110-460E-4FC1-B9D0-8A1C0C9CC4BD")]
	class DesktopWallpaperClass
	{
	}
}
