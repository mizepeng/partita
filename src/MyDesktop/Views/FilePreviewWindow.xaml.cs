using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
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
	Point? _drag;
	MediaElement? _media;
	bool _playing;
	bool _updatingTime;

	public event Action<int>? Navigate;
	public event Action? OpenCurrent;
	public event Action<bool>? Dismiss;

	public FilePreviewWindow(bool showHidden)
	{
		_showHidden = showHidden;
		InitializeComponent();
		ApplyTheme();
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
		CanvasArea.PreviewMouseLeftButtonDown += StartPan;
		CanvasArea.PreviewMouseLeftButtonUp += (_, _) => EndPan();
		CanvasArea.LostMouseCapture += (_, _) => _drag = null;
		CanvasArea.MouseMove += Pan;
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
			KeyTip.Visibility = ActualWidth > 640 ? Visibility.Visible : Visibility.Collapsed;
			UpdateScale();
		};
		ContentArea.SizeChanged += (_, _) => UpdateScale();
		DpiChanged += (_, _) =>
		{
			if (Picture.Source != null)
			{
				LoadCurrent();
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
				Dismiss?.Invoke(false);
			}
		});
	}

	void ApplyTheme()
	{
		if (SystemParameters.HighContrast)
		{
			Resources["Surface"] = Resources["Stage"] = SystemColors.WindowBrush;
			Resources["Ink"] = Resources["Quiet"] = Resources["Accent"] = Resources["Stroke"] = SystemColors.WindowTextBrush;
			Resources["Hover"] = SystemColors.ControlBrush;
		}
		else if (SystemTheme.IsDark())
		{
			Resources["Surface"] = new SolidColorBrush(Color.FromRgb(37, 41, 54));
			Resources["Stage"] = new SolidColorBrush(Color.FromRgb(25, 28, 38));
			Resources["Ink"] = Brushes.WhiteSmoke;
			Resources["Quiet"] = new SolidColorBrush(Color.FromRgb(184, 190, 209));
			Resources["Stroke"] = new SolidColorBrush(Color.FromRgb(54, 60, 75));
			Resources["Hover"] = new SolidColorBrush(Color.FromRgb(53, 61, 79));
			Resources["Accent"] = new SolidColorBrush(Color.FromRgb(140, 206, 249));
		}
	}

	public void ShowAt(IntPtr source)
	{
		var rect = GetWindowRect(source);
		var (work, scale) = GetMonitorWorkArea(MonitorFromRect(ref rect, MONITOR_DEFAULTTONEAREST));
		var handle = new WindowInteropHelper(this).EnsureHandle();
		int width = (int)Math.Min(820 * scale, work.Width * 0.9);
		int height = (int)Math.Min(560 * scale, work.Height * 0.9);
		SetWindowPos(handle, IntPtr.Zero, work.Left + (work.Width - width) / 2, work.Top + (work.Height - height) / 2,
				width, height, SWP_NOACTIVATE | SWP_NOZORDER);
		// 跨屏时 WPF 首次收到 DPI 改变会自行缩放窗口，第二次修正物理边界。
		SetWindowPos(handle, IntPtr.Zero, work.Left + (work.Width - width) / 2, work.Top + (work.Height - height) / 2,
				width, height, SWP_NOACTIVATE | SWP_NOZORDER);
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
		if (_modified != _item.Modified || _size != _item.Size)
		{
			_modified = _item.Modified;
			_size = _item.Size;
			_page = _pages = 0;
			LoadCurrent();
		}
		if (_media is { NaturalDuration.HasTimeSpan: true } media)
		{
			_updatingTime = true;
			Seek.Maximum = media.NaturalDuration.TimeSpan.TotalSeconds;
			if (!Seek.IsMouseCaptureWithin)
			{
				Seek.Value = media.Position.TotalSeconds;
			}
			Time.Text = $"{media.Position:hh\\:mm\\:ss} / {media.NaturalDuration.TimeSpan:hh\\:mm\\:ss}";
			_updatingTime = false;
		}
	}

	static string Join(params string?[] parts) => string.Join("    ·    ", parts.Where(s => !string.IsNullOrWhiteSpace(s)));

	void LoadCurrent()
	{
		if (_item == null || _closed)
		{
			return;
		}
		_request?.Cancel();
		_request?.Dispose();
		_request = new CancellationTokenSource();
		ClearContent();
		Status.Text = Join(_item.SizeText, _item.ModifiedText);
		Launch.IsEnabled = false;
		double scale = VisualTreeHelper.GetDpi(this).DpiScaleX;
		int edge = Math.Clamp((int)(Math.Max(ActualWidth, ActualHeight) * scale * 1.5), 800, PreviewProtocol.MaxEdge);
		var request = new PreviewRequest(++_generation, _item.FullPath, _showHidden, edge, _page);
		_ = ReadAsync(request, _request.Token);
	}

	async Task ReadAsync(PreviewRequest request, CancellationToken token)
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
			ShowResult(_item, result, image);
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
	}

	void ShowResult(FenceItem item, PreviewResult result, BitmapSource? image)
	{
		string note = L.FilePreviewMessage(result.Status);
		switch (result.Kind)
		{
			case PreviewKind.Pdf:
			case PreviewKind.Image:
				Picture.Source = image;
				CanvasArea.Visibility = Tools.Visibility = Zoom.Visibility = Visibility.Visible;
				if (result.Kind == PreviewKind.Pdf)
				{
					_pages = result.Pages;
					Pages.Visibility = Visibility.Visible;
					PageLabel.Text = L.FilePreviewPage(_page + 1, _pages);
					BackPage.IsEnabled = _page > 0;
					ForwardPage.IsEnabled = _page + 1 < _pages;
					Status.Text = Join("PDF", item.SizeText);
				}
				else
				{
					Status.Text = Join($"{result.SourceWidth} × {result.SourceHeight}", item.SizeText,
							result.Status == PreviewStatus.Partial ? L.FilePreviewFrame : null,
							result.SourceWidth > result.Width || result.SourceHeight > result.Height ? L.FilePreviewReduced : null);
				}
				FitImage();
				break;
			case PreviewKind.Archive:
			case PreviewKind.Folder:
				var rows = result.Entries ?? [];
				Status.Text = Join(L.FilePreviewCount(rows.Length), note);
				string Describe(PreviewEntry e) => e.Folder ? L.FilePreviewFolder : e.Size is long size ? FenceItem.FormatSize(size) : "";
				ShowText(string.Join(Environment.NewLine, rows.Select(e => $"{Describe(e),14}    {e.Name}")));
				break;
			case PreviewKind.Document:
			case PreviewKind.Spreadsheet:
			case PreviewKind.Slides:
			case PreviewKind.Text:
				var label = result.Kind == PreviewKind.Document ? L.FilePreviewDocument : result.Kind == PreviewKind.Spreadsheet
						? L.FilePreviewCells : result.Kind == PreviewKind.Slides ? L.FilePreviewSlides : result.Encoding;
				Status.Text = Join(label, item.SizeText, note);
				ShowText(result.Text);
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

	void ShowText(string? text)
	{
		if (string.IsNullOrWhiteSpace(text))
		{
			ShowNotice(L.FilePreviewEmpty);
			return;
		}
		Body.Text = text;
		Reader.Visibility = Visibility.Visible;
		Reader.ScrollToHome();
	}

	void ShowNotice(string message, string details = "", string mark = "\uE8A5")
	{
		Mark.Text = mark;
		Message.Text = message;
		Details.Text = details;
		Notice.Visibility = Visibility.Visible;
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
			LoadedBehavior = MediaState.Manual, UnloadedBehavior = MediaState.Close, ScrubbingEnabled = true, Stretch = Stretch.Uniform,
		};
		_media = media;
		media.MediaFailed += (_, _) =>
		{
			if (_media == media)
			{
				StopMedia();
				ShowNotice(L.FilePreviewNoMedia);
			}
		};
		media.MediaEnded += (_, _) =>
		{
			if (_media == media)
			{
				SetPlaying(false);
				media.Position = TimeSpan.Zero;
			}
		};
		media.MediaOpened += (_, _) =>
		{
			if (_media == media)
			{
				Play.IsEnabled = true;
				Seek.IsEnabled = media.NaturalDuration.HasTimeSpan;
				if (audio || !media.HasVideo)
				{
					ShowNotice(item.DisplayName, item.SizeText, "\uE8D6");
				}
			}
		};
		PlayerHost.Children.Add(media);
		Play.IsEnabled = Seek.IsEnabled = false;
		Play.Content = Play.ToolTip = L.FilePreviewPlay;
		Playback.Visibility = Tools.Visibility = Visibility.Visible;
		media.Source = new Uri(item.FullPath, UriKind.Absolute);
		media.Pause();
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
		Play.Content = Play.ToolTip = value ? L.FilePreviewPause : L.FilePreviewPlay;
	}

	void StopMedia()
	{
		if (_media is { } media)
		{
			_media = null;
			_playing = false;
			media.Close();
			PlayerHost.Children.Clear();
			Playback.Visibility = Tools.Visibility = Visibility.Collapsed;
			Seek.Value = 0;
			Time.Text = "";
		}
	}

	void ClearContent()
	{
		StopMedia();
		EndPan();
		Tools.Visibility = Zoom.Visibility = Pages.Visibility = CanvasArea.Visibility = Reader.Visibility = Notice.Visibility = Visibility.Collapsed;
		Picture.Source = null;
		Body.Text = Mark.Text = Details.Text = Message.Text = PageLabel.Text = "";
	}

	void TurnPage(int step)
	{
		if (_page + step >= 0 && _page + step < _pages)
		{
			_page += step;
			LoadCurrent();
		}
	}

	void UpdateScale()
	{
		if (Picture.Source is not BitmapSource image || ContentArea.ActualWidth < 1)
		{
			return;
		}
		double limit = 1 / VisualTreeHelper.GetDpi(this).DpiScaleX;
		double fit = Math.Min((ContentArea.ActualWidth - 16) / image.PixelWidth, (ContentArea.ActualHeight - 16) / image.PixelHeight);
		double factor = Math.Max(0.001, Math.Min(limit, fit)) * _zoom;
		Picture.Width = Math.Max(1, image.PixelWidth * factor);
		Picture.Height = Math.Max(1, image.PixelHeight * factor);
		Scale.Text = $"{_zoom:P0}";
	}

	void FitImage()
	{
		_zoom = 1;
		UpdateScale();
		CanvasArea.ScrollToHome();
	}

	void ChangeZoom(double factor, Point? anchor = null)
	{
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

	void Wheel(object sender, MouseWheelEventArgs e)
	{
		ChangeZoom(e.Delta > 0 ? 1.15 : 1 / 1.15, e.GetPosition(CanvasArea));
		e.Handled = true;
	}

	void StartPan(object sender, MouseButtonEventArgs e)
	{
		if (e.OriginalSource != Picture)
		{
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
		if (_drag is not Point origin)
		{
			return;
		}
		var current = e.GetPosition(CanvasArea);
		CanvasArea.ScrollToHorizontalOffset(CanvasArea.HorizontalOffset + origin.X - current.X);
		CanvasArea.ScrollToVerticalOffset(CanvasArea.VerticalOffset + origin.Y - current.Y);
		_drag = current;
	}

	void EndPan()
	{
		_drag = null;
		CanvasArea.ReleaseMouseCapture();
		CanvasArea.Cursor = null;
	}

	protected override void OnPreviewKeyDown(KeyEventArgs e)
	{
		base.OnPreviewKeyDown(e);
		if (Keyboard.Modifiers != ModifierKeys.None)
		{
			return;
		}
		e.Handled = true;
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
		_timer.Stop();
		_request?.Cancel();
		_request?.Dispose();
		_worker.Dispose();
		ClearContent();
		FileTitle.Text = Counter.Text = Status.Text = "";
		_item = null;
		_valid = null;
		base.OnClosed(e);
	}
}
