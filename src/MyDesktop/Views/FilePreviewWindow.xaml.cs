using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow : Window
{
	readonly PreviewWorkerClient _worker = new();
	readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromMilliseconds(200) };
	readonly bool _showHidden;
	CancellationTokenSource? _request;
	long _generation;
	bool _closed;
	FenceItem? _item;
	Func<FenceItem, bool>? _valid;
	DateTime _modified;
	long _size;
	int _page;
	int _pages;
	double _zoom = 1;
	// 一串滚轮消息里最后一次的时间、是否刚翻过页或滚到页边及其时间，以及在页边累计的滚动量。
	int _wheelTime;
	bool _wheelLocked;
	int _wheelLockTime;
	int _wheelPush;
	Point? _drag;
	MediaElement? _media;
	bool _playing;
	bool _updatingTime;
	double _lastVolume = 50;

	public event Action<int>? Navigate;
	public event Action? OpenCurrent;

	/// <summary>
	/// 文件夹视图里双击或按 Enter 打开的文件，参数是完整路径。
	/// </summary>
	public event Action<string>? OpenEntry;
	public event Action<bool>? Dismiss;

	public FilePreviewWindow(AppSettings settings, Window owner, FenceManager? manager)
	{
		_settings = settings;
		_zone = (owner as FenceWindow)?.Model;
		_manager = manager;
		_previewGlass = new GlassRenderer { PreviewDevices = manager?.Preview.Devices };
		_showHidden = settings.ShowHiddenFiles;
		InitializeComponent();
		SetUpTextMenu();
		SetUpSheetMenu();
		ApplyAppearance();
		LocationChanged += (_, _) => PositionBackdrop();
		IsVisibleChanged += (_, _) => PositionBackdrop();
		StateChanged += (_, _) => PositionBackdrop();
		Activated += (_, _) => PositionBackdrop();
		PreviewMouseLeftButtonDown += (_, e) => GlassClick(e.GetPosition(this));
		MouseMove += (_, e) => UpdateGlassPointer(e.GetPosition(this));
		MouseLeave += (_, _) => UpdateGlassPointer(null);
		ToggleSide.Click += (_, _) =>
		{
			_sideWanted = !_sideWanted;
			UpdateSidebar();
		};
		Entries.AddHandler(Mouse.MouseUpEvent, new MouseButtonEventHandler(EntryClick), true);
		Entries.MouseDoubleClick += EntryDoubleClick;
		FolderBack.Click += (_, _) => LeaveFolder();
		SortName.Click += (_, _) => SortEntries(false);
		SortSize.Click += (_, _) => SortEntries(true);
		Formatted.Click += (_, _) => SwitchRaw(false);
		SourceMode.Click += (_, _) => SwitchRaw(true);
		Previous.Click += (_, _) => Navigate?.Invoke(-1);
		Next.Click += (_, _) => Navigate?.Invoke(1);
		Launch.Click += (_, _) => OpenCurrent?.Invoke();
		ClosePreview.Click += (_, _) => Dismiss?.Invoke(true);
		BackPage.Click += (_, _) => TurnPage(-1);
		ForwardPage.Click += (_, _) => TurnPage(1);
		ZoomIn.Click += (_, _) => ChangeZoom(1.25);
		ZoomOut.Click += (_, _) => ChangeZoom(0.8);
		Fit.Click += (_, _) => FitImage();
		CanvasArea.PreviewMouseWheel += Wheel;
		CanvasArea.ScrollChanged += SheetsScrolled;
		CanvasArea.PreviewMouseLeftButtonDown += StartPan;
		CanvasArea.PreviewMouseLeftButtonUp += (_, _) => EndPan();
		CanvasArea.LostMouseCapture += (_, _) =>
		{
			_drag = null;
			StopSelecting();
		};
		CanvasArea.MouseMove += Pan;
		Mute.Click += (_, _) => Volume.Value = Volume.Value > 0 ? 0 : _lastVolume;
		Volume.ValueChanged += (_, _) => UpdateVolume();
		Play.Click += (_, _) => SetPlaying(!_playing);
		Seek.ValueChanged += (_, _) =>
		{
			if (!_updatingTime && _media != null)
			{
				_media.Position = TimeSpan.FromSeconds(Seek.Value);
			}
		};
		_timer.Tick += Tick;
		SizeChanged += (_, _) =>
		{
			UpdateLayoutMode();
			PositionBackdrop();
			UpdateScale();
		};
		ContentArea.SizeChanged += (_, _) => UpdateClip();
		Viewport.SizeChanged += (_, _) =>
		{
			UpdateScale();
			UpdateNoticeLayout();
		};
		DpiChanged += (_, e) =>
		{
			// Image 换图也会冒泡 DPI 事件，只有实际窗口跨屏时才重新请求像素。
			if (ReferenceEquals(e.OriginalSource, this) && !e.OldDpi.Equals(e.NewDpi) && (Picture.Source != null || _continuous) && !_closed)
			{
				Dispatcher.BeginInvoke(() =>
				{
					// 连续阅读的各页按新 DPI 需要的尺寸补渲染，不重新排版。
					if (!_closed && _continuous)
					{
						RequestSheets();
					}
					else if (!_closed && Picture.Source != null)
					{
						LoadCurrent(paging: true);
					}
				});
			}
		};
		Loaded += (_, _) =>
		{
			if (_closed)
			{
				return;
			}
			ContentArea.Focus();
			LoadCurrent();
			_timer.Start();
		};
		Deactivated += (_, _) => Dispatcher.BeginInvoke(() =>
		{
			if (!_closed && !IsActive)
			{
				StopCapture();
				Dismiss?.Invoke(false);
			}
		});
	}

	protected override void OnSourceInitialized(EventArgs e)
	{
		base.OnSourceInitialized(e);
		HwndSource.FromHwnd(new WindowInteropHelper(this).Handle)?.AddHook(SizingHook);
		ApplyAppearance();
	}

	public void ShowAt(IntPtr source)
	{
		var rect = GetWindowRect(source);
		var (work, scale) = GetMonitorWorkArea(MonitorFromRect(ref rect, MONITOR_DEFAULTTONEAREST));
		var handle = new WindowInteropHelper(this).EnsureHandle();
		var layout = _item == null ? new PreviewSizing(PreviewKind.Information) : PreviewSizing.For(_item);
		var bounds = layout.Bounds(work, scale, FontSize, work);
		PlacePreview(handle, bounds);
		// 跨屏时 WPF 首次收到 DPI 改变会自行缩放窗口，第二次修正物理边界。
		PlacePreview(handle, bounds);
		Show();
		if (!IsActive && !Activate())
		{
			Dispatcher.BeginInvoke(() =>
			{
				if (!IsActive && !_closed)
				{
					Dismiss?.Invoke(false);
				}
			});
		}
	}

	public void Display(FenceItem item, int index, int total, Func<FenceItem, bool> valid)
	{
		_item = item;
		_valid = valid;
		_modified = item.Modified;
		_size = item.Size;
		_page = _pages = 0;
		FileTitle.Text = item.FileName;
		KindGlyph.Text = Glyph(item.IsFolder ? PreviewKind.Folder : PreviewKind.Information);
		Counter.Text = $"{index + 1}  /  {total}";
		Previous.IsEnabled = index > 0;
		Next.IsEnabled = index + 1 < total;
		if (IsLoaded)
		{
			LoadCurrent();
		}
	}

	void Tick(object? sender, EventArgs args)
	{
		if (_item == null || _valid?.Invoke(_item) != true)
		{
			Dismiss?.Invoke(false);
			return;
		}
		RetryGlassIfReady();
		if (_appliedSources != null)
		{
			SyncCapture();
		}
		// 进入子文件夹期间不因最初那个文件夹变化而跳回顶层。退回顶层后再比对，内容变了就重新读取。
		if ((_modified != _item.Modified || _size != _item.Size) && _trail.Count == 0)
		{
			_modified = _item.Modified;
			_size = _item.Size;
			_page = _pages = 0;
			LoadCurrent();
		}
		if (_media is { NaturalDuration.HasTimeSpan: true } media)
		{
			// 部分 MP3 在暂停加载时已经有音轨和时长，但没有及时触发 MediaOpened。
			if (!Play.IsEnabled && (media.HasAudio || media.HasVideo))
			{
				MediaReady(media);
			}
			Seek.IsEnabled = Play.IsEnabled && media.NaturalDuration.TimeSpan > TimeSpan.Zero;
			_updatingTime = true;
			Seek.Maximum = media.NaturalDuration.TimeSpan.TotalSeconds;
			if (!Seek.IsMouseCaptureWithin)
			{
				Seek.Value = media.Position.TotalSeconds;
			}
			Time.Text = media.NaturalDuration.TimeSpan.TotalHours >= 1
					? $"{media.Position:hh\\:mm\\:ss} / {media.NaturalDuration.TimeSpan:hh\\:mm\\:ss}"
					: $"{media.Position:mm\\:ss} / {media.NaturalDuration.TimeSpan:mm\\:ss}";
			_updatingTime = false;
		}
	}

	static string Join(params string?[] parts) => string.Join("    ·    ", parts.Where(s => !string.IsNullOrWhiteSpace(s)));

	void LoadCurrent(bool paging = false)
	{
		if (_item == null || _closed)
		{
			return;
		}
		_request?.Cancel();
		_request?.Dispose();
		_request = new CancellationTokenSource();
		_deferredSize = null;
		if (!paging)
		{
			ResetNavigation();
			ResetFolders();
			_rawMode = false;
			ClearContent();
		}
		_renderingPage = true;
		Status.Text = Join(_item.SizeText, _item.ModifiedText);
		Launch.IsEnabled = false;
		var request = new PreviewRequest(++_generation, _item.FullPath, _showHidden, DecodeEdge(_item), _page, Layout: true);
		_ = ReadAsync(request, _request.Token, paging);
	}

	async Task ReadAsync(PreviewRequest request, CancellationToken token, bool paging)
	{
		try
		{
			// 连续方向键只提交最后停留的一项。
			if (request.Id > 1)
			{
				await Task.Delay(55, token);
			}
			var task = _worker.ReadAsync(request, token);
			if (await Task.WhenAny(task, Task.Delay(150, token)) != task && !token.IsCancellationRequested)
			{
				ShowNotice(L.FilePreviewLoading);
			}
			var result = await task;
			token.ThrowIfCancellationRequested();
			BitmapSource? image = null;
			if (result.Pixels is { } pixels)
			{
				image = await Task.Run(() =>
				{
					var bitmap = BitmapSource.Create(result.Width, result.Height, 96, 96, PixelFormats.Pbgra32, null, pixels, result.Width * 4);
					bitmap.Freeze();
					return bitmap;
				}, token);
				result.Pixels = null;
			}
			if (token.IsCancellationRequested || _closed || request.Id != _generation || _item == null || _valid?.Invoke(_item) != true)
			{
				return;
			}
			Notice.Visibility = Visibility.Collapsed;
			Message.Text = "";
			Launch.IsEnabled = true;
			if (result.Kind == PreviewKind.Information)
			{
				ResetNavigation();
				ClearContent();
			}
			_kind = result.Kind;
			if (!paging || result.Kind == PreviewKind.Image)
			{
				ResizeForContent(PreviewSizing.For(_item, result));
			}
			ShowResult(_item, result, image, paging);
			UpdateLayoutMode();
		}
		catch (OperationCanceledException) when (token.IsCancellationRequested)
		{
		}
		catch (Exception ex)
		{
			if (!token.IsCancellationRequested && !_closed)
			{
				Log.Warn($"文件预览显示失败：{ex.GetType().Name}");
				ShowNotice(L.FilePreviewMessage(PreviewStatus.Invalid));
			}
		}
		finally
		{
			if (!token.IsCancellationRequested && request.Id == _generation)
			{
				_renderingPage = false;
				RequestTiles();
			}
		}
	}

	void ShowResult(FenceItem item, PreviewResult result, BitmapSource? image, bool paging)
	{
		string note = L.FilePreviewMessage(result.Status);
		KindGlyph.Text = Glyph(result.Kind);
		Viewport.SetResourceReference(BackgroundProperty, result.Kind == PreviewKind.Pdf ? "PageDesk" : "Stage");
		Status.Text = Join(item.IsFolder ? L.FilePreviewFolder : Path.GetExtension(item.FileName).TrimStart('.').ToUpperInvariant(), item.SizeText, note);
		switch (result.Kind)
		{
			case PreviewKind.Pdf:
			case PreviewKind.Slides:
			case PreviewKind.Image:
				_sourceEdge = result.Kind == PreviewKind.Image ? Math.Max(result.SourceWidth, result.SourceHeight) : 0;
				// 先撤掉旧段的连续排版。重建目录时列表会同步排版并触发尺寸变化，不能让旧段的跳转目标套到新段上。
				ClearSheets();
				Picture.Source = image;
				CanvasArea.Visibility = Tools.Visibility = Zoom.Visibility = Visibility.Visible;
				if (result.Kind is PreviewKind.Pdf or PreviewKind.Slides)
				{
					ShowPages(item, result);
				}
				else
				{
					Status.Text = Join($"{result.SourceWidth} × {result.SourceHeight}", item.SizeText,
							result.Status == PreviewStatus.Partial ? L.FilePreviewFrame : null,
							result.SourceWidth > result.Width || result.SourceHeight > result.Height ? L.FilePreviewReduced : null);
				}
				// PDF 各页连成一列连续滚动。拿不到页面尺寸时退回逐页显示。
				if (result.Kind == PreviewKind.Pdf && ShowSheets(result, image, paging))
				{
					break;
				}
				// 幻灯片和逐页显示的 PDF 每翻一页都回到「适应」。
				FitImage();
				break;
			case PreviewKind.Archive:
			case PreviewKind.Folder:
				ShowEntries(result.Entries ?? [], note);
				break;
			case PreviewKind.Document:
			case PreviewKind.Spreadsheet:
			case PreviewKind.Text:
				_pictures = image;
				ShowReading(item, result);
				break;
			case PreviewKind.Audio:
			case PreviewKind.Video:
				ShowMedia(item, result.Kind == PreviewKind.Audio);
				break;
			case PreviewKind.Information:
				ShowNotice(note, Join(item.TypeName, item.SizeText, item.ModifiedText));
				break;
		}
	}

	void ShowNotice(string message, string details = "", string mark = "\uE8A5")
	{
		Mark.Text = mark;
		Message.Text = message;
		Details.Text = details;
		Details.Visibility = details.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
		Notice.Visibility = Visibility.Visible;
		UpdateNoticeLayout();
	}

	// 播放控件换行、字体或 DPI 变化都会改变剩余空间。按当前宽度量出完整提示与详情，再分配装饰图标的高度。
	void UpdateNoticeLayout()
	{
		if (Notice.Visibility != Visibility.Visible || Viewport.ActualHeight <= 0 || Viewport.ActualWidth <= 0)
		{
			return;
		}
		var size = new Size(Math.Max(1, Viewport.ActualWidth - Notice.Margin.Left - Notice.Margin.Right), double.PositiveInfinity);
		Details.Measure(size);
		Message.Measure(size);
		double available = Viewport.ActualHeight - Notice.Margin.Top - Notice.Margin.Bottom;
		double free = available - Details.DesiredSize.Height - (Message.DesiredSize.Height - Message.Margin.Top);
		// 预留两个布局单位吸收分数缩放下的取整误差。空间过小时省掉图标，不压缩文字。
		double icon = free >= 92 ? 74 : free >= 44 ? Math.Min(56, Math.Floor(free - 10)) : 0;
		NoticeIcon.Visibility = icon > 0 ? Visibility.Visible : Visibility.Collapsed;
		NoticeIcon.Height = icon;
		Message.Margin = new Thickness(0, icon == 74 ? 16 : icon > 0 ? 8 : 0, 0, 0);
	}

	// 音频和视频共用当前预览窗口的音量，绝不改系统音量。
	void UpdateVolume()
	{
		double value = Volume.Value;
		if (value > 0)
		{
			_lastVolume = value;
		}
		Mute.Content = value switch { 0 => "\uE74F", < 34 => "\uE993", < 67 => "\uE994", _ => "\uE995" };
		Mute.ToolTip = value == 0 ? L.FilePreviewUnmute : L.FilePreviewMute;
		Volume.ToolTip = $"{L.FilePreviewVolume} {value:0}%";
		if (_media != null)
		{
			_media.Volume = value / 100;
		}
	}

	void ShowMedia(FenceItem item, bool audio)
	{
		if (Environment.IsPrivilegedProcess)
		{
			ShowNotice(L.FilePreviewElevated);
			return;
		}
		// 仅在工作进程验证本地媒体文件头后创建播放器，不加载播放列表或链接。
		var media = new MediaElement
		{
			LoadedBehavior = MediaState.Manual, UnloadedBehavior = MediaState.Manual, ScrubbingEnabled = !audio, Stretch = Stretch.Uniform,
		};
		_media = media;
		UpdateVolume();
		media.MediaFailed += MediaFailed;
		media.MediaEnded += MediaEnded;
		media.MediaOpened += MediaOpened;
		Play.IsEnabled = Seek.IsEnabled = false;
		PlayerHost.Children.Add(media);
		Play.ToolTip = L.FilePreviewPlay;
		Play.Content = "\uE768";
		Playback.Visibility = Tools.Visibility = Visibility.Visible;
		if (audio)
		{
			ShowNotice(item.DisplayName, item.SizeText, "\uE8D6");
		}
		media.Source = new Uri(item.FullPath, UriKind.Absolute);
		media.Pause();
	}

	void MediaFailed(object? sender, ExceptionRoutedEventArgs e)
	{
		if (sender is MediaElement && _media == sender)
		{
			StopMedia(failed: true);
			ShowNotice(L.FilePreviewNoMedia);
		}
	}

	void MediaEnded(object sender, RoutedEventArgs e)
	{
		if (_media is { } media && media == sender)
		{
			SetPlaying(false);
			media.Position = TimeSpan.Zero;
		}
	}

	void MediaOpened(object sender, RoutedEventArgs e) => MediaReady((MediaElement)sender);

	void MediaReady(MediaElement media)
	{
		if (_media != media || _item == null)
		{
			return;
		}
		Play.IsEnabled = true;
		Seek.IsEnabled = media.NaturalDuration.HasTimeSpan && media.NaturalDuration.TimeSpan > TimeSpan.Zero;
		if (_kind == PreviewKind.Video && !media.HasVideo)
		{
			ShowNotice(_item.DisplayName, _item.SizeText, "\uE8D6");
		}
	}

	void SetPlaying(bool value)
	{
		if (_media == null)
		{
			return;
		}
		if (value)
		{
			_media.Play();
		}
		else
		{
			_media.Pause();
		}
		_playing = value;
		Play.ToolTip = value ? L.FilePreviewPause : L.FilePreviewPlay;
		Play.Content = value ? "\uE769" : "\uE768";
	}

	// WPF 刚收到打开请求时立刻 Close，异步的媒体后端可能在关闭之后才打开文件。
	// 控件从窗口移除后只等待自己的就绪或失败通知，绝不回写已切换的选区，也不持有原窗口。
	internal static async Task CloseOpeningMediaAsync(MediaElement media)
	{
		using var closing = media.Source is { IsFile: true } path ? new PreviewMediaClose(path.LocalPath) : null;
		var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
		void Finish(object? sender, RoutedEventArgs e) => ready.TrySetResult();
		media.MediaOpened += Finish;
		media.MediaFailed += Finish;
		bool completed;
		try
		{
			completed = await Task.WhenAny(ready.Task, Task.Delay(2000)) == ready.Task;
		}
		finally
		{
			media.MediaOpened -= Finish;
			media.MediaFailed -= Finish;
			media.Close();
			media.Source = null;
		}
		if (completed)
		{
			closing?.Complete();
		}
	}

	void StopMedia(bool failed = false)
	{
		if (_media is { } media)
		{
			bool closeNow = failed || _playing || Play.IsEnabled || media.Source == null;
			_media = null;
			_playing = false;
			media.MediaFailed -= MediaFailed;
			media.MediaEnded -= MediaEnded;
			media.MediaOpened -= MediaOpened;
			// 即使窗口正在关闭或父控件已经禁用，也不能把正在播放的声音留给异步清理。
			media.IsMuted = true;
			PlayerHost.Children.Clear();
			if (closeNow)
			{
				media.Close();
				media.Source = null;
			}
			else
			{
				_ = CloseOpeningMediaAsync(media);
			}
			Playback.Visibility = Tools.Visibility = Visibility.Collapsed;
			Seek.Value = 0;
			Time.Text = "";
		}
	}

	void ClearContent()
	{
		StopMedia();
		EndPan();
		ClearSheets();
		Tools.Visibility = Zoom.Visibility = Pages.Visibility = TextModes.Visibility = CanvasArea.Visibility = Reader.Visibility = Notice.Visibility = Visibility.Collapsed;
		_entries = [];
		Sorting.Visibility = Visibility.Collapsed;
		Entries.ItemsSource = null;
		Entries.Visibility = Visibility.Collapsed;
		Table.ItemsSource = null;
		Table.Columns.Clear();
		Table.Visibility = Visibility.Collapsed;
		ClearBody();
		LineNumbers.Text = "";
		_reading = null;
		_pictures = null;
		Picture.Source = null;
		Mark.Text = Details.Text = Message.Text = PageLabel.Text = "";
	}

	void TurnPage(int step)
	{
		int target = _page + step;
		if (_continuous && step != 0 && target >= _sideStart && target < _sideStart + _sheetSizes.Length)
		{
			ScrollToSheet(target - _sideStart);
			return;
		}
		if (step != 0 && target >= 0 && target < _pages)
		{
			_page = target;
			SelectSection(_page - _sideStart);
			LoadCurrent(paging: true);
		}
	}

	// 页面还没到顶或底时返回 false。整页都在视口里时两端都算到了。
	bool AtPageEdge(bool down) => down
			? CanvasArea.VerticalOffset >= CanvasArea.ScrollableHeight - 1
			: CanvasArea.VerticalOffset <= 1;

	void UpdateScale()
	{
		if (_continuous)
		{
			RelayoutSheets(_zoom, new Point());
			return;
		}
		if (Picture.Source is not BitmapSource image || Viewport.ActualWidth < 1)
		{
			return;
		}
		double limit = 1 / VisualTreeHelper.GetDpi(this).DpiScaleX;
		double fit = Math.Min((Viewport.ActualWidth - 16) / image.PixelWidth, (Viewport.ActualHeight - 16) / image.PixelHeight);
		double factor = Math.Max(0.001, Math.Min(limit, fit)) * _zoom;
		Picture.Width = Math.Max(1, image.PixelWidth * factor);
		Picture.Height = Math.Max(1, image.PixelHeight * factor);
		double percent = _sourceEdge > 0 ? Math.Max(image.PixelWidth, image.PixelHeight) * factor / (limit * _sourceEdge) : _zoom;
		Scale.Text = $"{percent:P0}";
		UpdateZoomButtons();
	}

	void UpdateZoomButtons()
	{
		ZoomIn.IsEnabled = _zoom < 8;
		ZoomOut.IsEnabled = _zoom > 0.25;
		Fit.SetResourceReference(BackgroundProperty, Math.Abs(_zoom - 1) < 0.001 ? "Selection" : "Group");
	}

	void FitImage()
	{
		if (_continuous)
		{
			int index = _page - _sideStart;
			_zoom = 1;
			LayoutSheets();
			CanvasArea.ScrollToLeftEnd();
			ScrollToSheet(index);
			return;
		}
		_zoom = 1;
		UpdateScale();
		CanvasArea.ScrollToHome();
	}

	void ChangeZoom(double factor, Point? anchor = null)
	{
		if (_continuous)
		{
			ReleaseSheetTarget();
			RelayoutSheets(Math.Clamp(_zoom * factor, 0.25, 8), anchor ?? new Point(CanvasArea.ViewportWidth / 2, CanvasArea.ViewportHeight / 2));
			return;
		}
		if (Picture.Source == null)
		{
			return;
		}
		var point = anchor ?? new Point(CanvasArea.ActualWidth / 2, CanvasArea.ActualHeight / 2);
		var local = CanvasArea.TranslatePoint(point, Picture);
		double before = _zoom;
		_zoom = Math.Clamp(_zoom * factor, 0.25, 8);
		UpdateScale();
		CanvasArea.ScrollToHorizontalOffset(Math.Max(0, local.X * _zoom / before - point.X));
		CanvasArea.ScrollToVerticalOffset(Math.Max(0, local.Y * _zoom / before - point.Y));
	}

	// 两串滚轮消息之间至少停顿这么久才算新的一次滚动。触摸板惯性的消息间隔远小于它。
	const int WheelPause = 200;

	// 连续滚动时翻页的最短间隔：一直滚就按这个节奏一页页翻下去，触摸板惯性最多多翻一两页。
	const int WheelRepeat = 300;

	// 单张图片沿用滚轮缩放。PDF 和幻灯片滚轮上下滚动、Shift 加滚轮左右滚动、Ctrl 加滚轮按光标缩放。
	// PDF 各页连成一列，直接滚动。幻灯片逐张显示，放得下或已滚到顶、底时继续滚就翻页。
	// 翻页或滚到页边后暂停翻页，滚轮停顿后立即恢复，一直连续滚动时等满 WheelRepeat 再翻下一页。
	void Wheel(object sender, MouseWheelEventArgs e)
	{
		e.Handled = true;
		var modifiers = Keyboard.Modifiers;
		if (_continuous && (modifiers & ModifierKeys.Control) == 0)
		{
			ReleaseSheetTarget();
			if ((modifiers & ModifierKeys.Shift) != 0)
			{
				CanvasArea.ScrollToHorizontalOffset(CanvasArea.HorizontalOffset - Math.Sign(e.Delta) * WheelStep(e.Delta, CanvasArea.ViewportWidth));
			}
			else
			{
				CanvasArea.ScrollToVerticalOffset(CanvasArea.VerticalOffset - Math.Sign(e.Delta) * WheelStep(e.Delta, CanvasArea.ViewportHeight));
			}
			return;
		}
		if (_pages == 0 || _kind is not (PreviewKind.Pdf or PreviewKind.Slides) || (modifiers & ModifierKeys.Control) != 0)
		{
			ChangeZoom(e.Delta > 0 ? 1.15 : 1 / 1.15, e.GetPosition(CanvasArea));
			return;
		}
		if (unchecked(e.Timestamp - _wheelTime) >= WheelPause)
		{
			_wheelLocked = false;
			_wheelPush = 0;
		}
		_wheelTime = e.Timestamp;
		if ((modifiers & ModifierKeys.Shift) != 0)
		{
			CanvasArea.ScrollToHorizontalOffset(CanvasArea.HorizontalOffset - Math.Sign(e.Delta) * WheelStep(e.Delta, CanvasArea.ViewportWidth));
			return;
		}
		if (_renderingPage || Picture.Source == null)
		{
			return;
		}
		bool down = e.Delta < 0;
		if (!AtPageEdge(down))
		{
			double room = down ? CanvasArea.ScrollableHeight - CanvasArea.VerticalOffset : CanvasArea.VerticalOffset;
			double step = WheelStep(e.Delta, CanvasArea.ViewportHeight);
			CanvasArea.ScrollToVerticalOffset(CanvasArea.VerticalOffset + (down ? 1 : -1) * Math.Min(room, step));
			_wheelPush = 0;
			if (room - step < 1)
			{
				HoldWheel(e.Timestamp);
			}
			return;
		}
		if (_wheelLocked && unchecked(e.Timestamp - _wheelLockTime) < WheelRepeat)
		{
			return;
		}
		_wheelLocked = false;
		// 触摸板每条消息的滚动量很小，在页边累计满一格才翻页，避免轻碰就翻走。
		if (Math.Sign(_wheelPush) != Math.Sign(e.Delta))
		{
			_wheelPush = 0;
		}
		_wheelPush += e.Delta;
		if (Math.Abs(_wheelPush) < Mouse.MouseWheelDeltaForOneLine)
		{
			return;
		}
		_wheelPush = 0;
		int target = _page + (down ? 1 : -1);
		if (target >= 0 && target < _pages)
		{
			HoldWheel(e.Timestamp);
			TurnPage(down ? 1 : -1);
		}
	}

	void HoldWheel(int timestamp)
	{
		_wheelLocked = true;
		_wheelLockTime = timestamp;
	}

	// 与系统设定的滚动行数一致：每 120 单位滚动设定的行数，每行 16 DIP。设为一次滚一屏时按视口长度。
	static double WheelStep(int delta, double viewport)
	{
		int lines = SystemParameters.WheelScrollLines;
		double notch = lines < 0 ? viewport : lines * 16.0;
		return Math.Abs(delta) * notch / Mouse.MouseWheelDeltaForOneLine;
	}

	void StartPan(object sender, MouseButtonEventArgs e)
	{
		if (e.OriginalSource != Picture && e.OriginalSource is not FrameworkElement { Tag: Sheet })
		{
			return;
		}
		ReleaseSheetTarget();
		// 连续阅读的 PDF 从文字上按下是选择文字，双击选词、三击选行。
		if (_continuous && StartSelecting(e))
		{
			e.Handled = true;
			return;
		}
		if (e.ClickCount == 2)
		{
			FitImage();
			return;
		}
		_drag = e.GetPosition(CanvasArea);
		CanvasArea.CaptureMouse();
		CanvasArea.Cursor = Cursors.Hand;
	}

	void Pan(object sender, MouseEventArgs e)
	{
		if (ExtendSelection(e))
		{
			return;
		}
		if (_drag is not Point origin)
		{
			UpdateTextPointer(e);
			return;
		}
		var current = e.GetPosition(CanvasArea);
		CanvasArea.ScrollToHorizontalOffset(CanvasArea.HorizontalOffset + origin.X - current.X);
		CanvasArea.ScrollToVerticalOffset(CanvasArea.VerticalOffset + origin.Y - current.Y);
		_drag = current;
	}

	void EndPan()
	{
		StopSelecting();
		_drag = null;
		CanvasArea.ReleaseMouseCapture();
		CanvasArea.Cursor = null;
	}

	protected override void OnPreviewMouseUp(MouseButtonEventArgs e)
	{
		base.OnPreviewMouseUp(e);
		// 鼠标侧键「后退」和分区一样退回上一层文件夹。
		if (e.ChangedButton == MouseButton.XButton1 && LeaveFolder())
		{
			e.Handled = true;
		}
	}

	protected override void OnPreviewKeyDown(KeyEventArgs e)
	{
		base.OnPreviewKeyDown(e);
		if ((e.Key == Key.System ? e.SystemKey : e.Key) == Key.Left && Keyboard.Modifiers == ModifierKeys.Alt)
		{
			e.Handled = LeaveFolder();
			return;
		}
		// 连续阅读的 PDF：Ctrl+A 选中全部页的文字，Ctrl+C 复制选区。
		if (Keyboard.Modifiers == ModifierKeys.Control && e.Key is Key.A or Key.C && _continuous && Sheets.IsVisible && !_textOff)
		{
			if (e.Key == Key.A)
			{
				SelectAllSheets();
			}
			else if (!e.IsRepeat)
			{
				_ = CopySheetSelectionAsync();
			}
			e.Handled = true;
			return;
		}
		// 正文没有焦点时，Ctrl+A、Ctrl+C 也作用于正文。
		if (Keyboard.Modifiers == ModifierKeys.Control && e.Key is Key.A or Key.C && Body.IsVisible && !Body.IsKeyboardFocusWithin)
		{
			if (e.Key == Key.A)
			{
				Body.Focus();
				Body.SelectAll();
			}
			else
			{
				Body.Copy();
			}
			e.Handled = true;
			return;
		}
		if (Keyboard.Modifiers != ModifierKeys.None)
		{
			return;
		}
		if (Table.IsVisible && Table.IsKeyboardFocusWithin && e.Key is not (Key.Escape or Key.Space))
		{
			return;
		}
		e.Handled = true;
		if (Entries.IsVisible && e.Key == Key.Enter && Entries.SelectedItem is Listing entry)
		{
			if (!e.IsRepeat)
			{
				ActivateEntry(entry);
			}
			return;
		}
		if (Entries.IsVisible && e.Key is Key.Up or Key.Down or Key.PageUp or Key.PageDown or Key.Home or Key.End)
		{
			var index = Entries.SelectedIndex;
			int destination = e.Key switch
			{
				Key.Up => index - 1, Key.Down => index + 1, Key.PageUp => index - 8, Key.PageDown => index + 8,
				Key.Home => 0, _ => Entries.Items.Count - 1,
			};
			Entries.SelectedIndex = Math.Clamp(destination, 0, Entries.Items.Count - 1);
			Entries.ScrollIntoView(Entries.SelectedItem);
			return;
		}
		switch (e.Key)
		{
			case Key.Escape:
			case Key.Space:
				if (!e.IsRepeat)
				{
					Dismiss?.Invoke(true);
				}
				break;
			case Key.Left:
			case Key.Right:
				Navigate?.Invoke(e.Key == Key.Left ? -1 : 1);
				break;
			case Key.PageDown when _pages > 0:
			case Key.PageUp when _pages > 0:
				TurnPage(e.Key == Key.PageUp ? -1 : 1);
				break;
			case Key.Back:
				e.Handled = LeaveFolder();
				break;
			// 与滚轮一致：幻灯片放得下或已到顶、底时上下键翻页。PDF 连续滚动，不在这里翻页。
			case Key.Up or Key.Down when _pages > 0 && !_continuous && AtPageEdge(e.Key == Key.Down):
				TurnPage(e.Key == Key.Up ? -1 : 1);
				break;
			case Key.Home or Key.End when _pages > 0:
				GoToPage(e.Key == Key.Home ? 0 : _pages - 1);
				break;
			case Key.Up when CanvasArea.IsVisible:
				ReleaseSheetTarget();
				CanvasArea.LineUp();
				break;
			case Key.Down when CanvasArea.IsVisible:
				ReleaseSheetTarget();
				CanvasArea.LineDown();
				break;
			case Key.Up: Reader.LineUp(); break;
			case Key.Down: Reader.LineDown(); break;
			case Key.PageUp: Reader.PageUp(); break;
			case Key.PageDown: Reader.PageDown(); break;
			case Key.Home: Reader.ScrollToHome(); break;
			case Key.End: Reader.ScrollToEnd(); break;
			case Key.Add or Key.OemPlus: ChangeZoom(1.25); break;
			case Key.Subtract or Key.OemMinus: ChangeZoom(0.8); break;
			default: e.Handled = false; break;
		}
	}

	protected override void OnClosed(EventArgs e)
	{
		_closed = true;
		ReleaseBackdrop();
		_timer.Stop();
		_request?.Cancel();
		_request?.Dispose();
		ResetNavigation();
		_trail.Clear();
		_worker.Dispose();
		ClearContent();
		FileTitle.Text = Counter.Text = Status.Text = KindGlyph.Text = "";
		_item = null;
		_valid = null;
		base.OnClosed(e);
	}
}
