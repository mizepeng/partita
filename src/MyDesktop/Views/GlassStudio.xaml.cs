using System.Diagnostics;
using System.Numerics;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Microsoft.Win32;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;

namespace MyDesktop.Views;

/// <summary>
/// 编辑时只修改本窗口的副本。可选的分区预览走临时覆盖，避免其他操作触发的配置保存提前写入草稿。
/// </summary>
internal partial class GlassStudio : Window
{
	readonly FenceManager _manager;
	readonly FenceWindow? _zone;
	readonly GlassStyle _original;
	readonly GlassQuality _originalQuality;
	readonly Dictionary<string, GlassStyle> _library;
	readonly List<(GlassParameter Parameter, Slider Slider)> _controls = [];
	readonly List<ComboBox> _qualityControls = [];
	readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromMilliseconds(33) };
	GlassStyle _style;
	GlassStyle _restore;
	GlassQuality _quality;
	GlassDevice? _gpu;
	readonly GlassImage?[] _scenes = new GlassImage?[4];
	bool _madeThumbnails;
	readonly List<(int Index, Border Outline, Border Tick)> _markers = [];
	List<GlassSource> _sources = [];
	readonly List<(GlassSource Screen, CheckBox Include, CheckBox Hdr)> _choices = [];
	bool _loading = true;
	bool _busy, _previewing, _applied, _legacy;
	volatile bool _closed;
	GlassRipples _clicks;
	long _flightAt;
	GlassHover _hover;
	Vector2 _point;
	string? _selected;

	// 材质库、画质和分区预览由所有入口共用，每个管理器只保留一个编辑器。
	// 只在新建时返回窗口，便于设置页在关闭后同步快捷项。
	public static GlassStudio? Open(FenceManager manager, FenceWindow? zone, Window? owner, bool sourcePage = false)
	{
		if (manager.ShuttingDown || zone != null && !manager.Windows.Contains(zone))
		{
			return null;
		}
		if (manager.GlassEditor is { } current)
		{
			if (current._zone == zone || current.HasDraft)
			{
				current.Scope.Text = current.ScopeLabel;
				if (current._zone != zone)
				{
					current.Scope.Text += "  " + L.GlassDraftPending;
				}
				if (sourcePage)
				{
					current.SourcePage.IsSelected = true;
				}
				if (current.Owner is { WindowState: WindowState.Minimized } parent)
				{
					parent.WindowState = WindowState.Normal;
				}
				if (current.WindowState == WindowState.Minimized)
				{
					current.WindowState = WindowState.Normal;
				}
				current.Activate();
				return null;
			}
			current.Close();
		}
		var studio = new GlassStudio(manager, zone) { ShowInTaskbar = owner == null };
		if (sourcePage)
		{
			studio.SourcePage.IsSelected = true;
		}
		if (owner != null)
		{
			studio.Owner = owner;
			studio.WindowStartupLocation = WindowStartupLocation.CenterOwner;
		}
		if (zone != null)
		{
			zone.Closed += studio.ZoneClosed;
		}
		manager.GlassEditor = studio;
		studio.Show();
		return studio;
	}

	public FenceWindow? EditingZone => _zone;
	string ScopeLabel => _zone == null ? L.GlassGlobal : L.GlassLocal;
	GlassStyle PreviewMaterial => Compare.IsChecked == true ? _original : _style;
	GlassQuality PreviewQuality => Compare.IsChecked == true ? _originalQuality : _quality;
	bool HasDraft => _style != _original || _quality != _originalQuality
			|| !_library.SequenceEqual(_manager.Settings.GlassLibrary) || ProfileName.Text != (_selected ?? string.Empty);

	void ZoneClosed(object? sender, EventArgs e) => Close();

	// 使用右键菜单改换材质来源时，旧预览与旧草稿不能再覆盖新选择。
	public void CancelFor(FenceWindow zone)
	{
		if (_zone == zone)
		{
			Close();
		}
	}

	internal GlassStudio(FenceManager manager, FenceWindow? zone)
	{
		_manager = manager;
		_zone = zone;
		_style = _original = _restore = zone?.Model.GlassMaterial ?? manager.Settings.GlassMaterial;
		_quality = _originalQuality = manager.Settings.GlassQuality;
		_library = new(manager.Settings.GlassLibrary, StringComparer.OrdinalIgnoreCase);
		if (GlassStyle.Match(_style) == 8 || GlassStyle.IsLegacy(_style))
		{
			_selected = _library.FirstOrDefault(p => p.Value == _style).Key;
		}
		InitializeComponent();
		manager.SettingsAppearance.Attach(this);
		Scope.Text = ScopeLabel;
		UpdateProtection();
		Scenes.ItemsSource = L.GlassScenes;
		Scenes.SelectedIndex = 0;
		foreach (var p in GlassStyle.Parameters)
		{
			var group = p.Name switch
			{
				"Softness" => Surface,
				"Shine" => Light,
				"Speed" => Motion,
				_ => _controls.Count == 0 ? Lens : (StackPanel)((Grid)_controls[^1].Slider.Parent).Parent,
			};
			var row = new Grid { Margin = new Thickness(0, 9, 0, 9) };
			row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0.42, GridUnitType.Star) });
			row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0.58, GridUnitType.Star) });
			row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(46) });
			string label = L.GlassParameterName(p.Name);
			var caption = new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center, TextWrapping = TextWrapping.Wrap };
			var slider = new Slider { Minimum = p.Range.Min, Maximum = p.Range.Max, TickFrequency = p.Range.Step, IsSnapToTickEnabled = true };
			System.Windows.Automation.AutomationProperties.SetName(slider, label);
			var number = new TextBlock { HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
			number.SetBinding(TextBlock.TextProperty, new System.Windows.Data.Binding("Value") { Source = slider, StringFormat = "0" });
			Grid.SetColumn(slider, 1);
			Grid.SetColumn(number, 2);
			row.Children.Add(caption);
			row.Children.Add(slider);
			row.Children.Add(number);
			group.Children.Add(row);
			slider.ValueChanged += (_, _) =>
			{
				if (!_loading)
				{
					_style = p.Change(_style, (int)slider.Value);
					if (p.Name is nameof(GlassStyle.FlightLight) or nameof(GlassStyle.Landing) or nameof(GlassStyle.ImpactShape) or nameof(GlassStyle.VelocityResponse))
					{
						_flightAt = Stopwatch.GetTimestamp();
					}
					SetCustom();
					QueuePreview();
				}
			};
			_controls.Add((p, slider));
		}
		AddChoice(L.GlassQualityMode, L.GlassQualityOptions);
		AddChoice(L.GlassRenderScale, GlassQuality.Sizes.Select(n => n + "%").ToArray());
		AddChoice(L.GlassRate, GlassQuality.Rates.Select(n => n == 0 ? L.GlassRefresh : n.ToString()).ToArray());
		AddChoice(L.GlassAA, L.GlassAAOptions);
		AddChoice(L.GlassSamples, L.GlassSamplesOptions);
		AddChoice(L.GlassLighting, L.GlassDetailOptions);
		AddChoice(L.GlassMotion, L.GlassDetailOptions);
		AddChoice(L.GlassFullscreen, L.GlassFullscreenOptions);
		AddChoice(L.GlassSaver, L.GlassFullscreenOptions);
		AddChoice(L.GlassTransparency, L.GlassToggle);
		ShowQuality();
		FillProfiles();
		LoadStyle();
		Scan(this, new RoutedEventArgs());
		StatusChanged();
		manager.Glass.TrackSettings(this);
		manager.Glass.StatusChanged += StatusChanged;
		_timer.Tick += DrawPreview;
		Loaded += (_, _) => QueuePreview();
		Activated += (_, _) => QueuePreview(false);
		_loading = false;
	}

	void AddChoice(string label, string[] items)
	{
		Device.Children.Add(new TextBlock { Text = label, Margin = new Thickness(0, 8, 0, 4) });
		var box = new ComboBox { ItemsSource = items, HorizontalAlignment = HorizontalAlignment.Stretch };
		System.Windows.Automation.AutomationProperties.SetName(box, label);
		_qualityControls.Add(box);
		box.SelectionChanged += QualityChanged;
		Device.Children.Add(box);
	}

	void ShowQuality()
	{
		_loading = true;
		int index = Array.IndexOf(GlassQuality.Levels, _quality);
		int[] values = [index < 0 ? 4 : index, Array.IndexOf(GlassQuality.Sizes, _quality.Percent), Array.IndexOf(GlassQuality.Rates, _quality.Fps),
				_quality.Antialias, _quality.Samples, _quality.Lighting, _quality.Motion, _quality.Fullscreen, _quality.Saver, _quality.FollowTransparency ? 1 : 0];
		for (int i = 0; i < values.Length; i++)
		{
			_qualityControls[i].SelectedIndex = values[i];
		}
		_loading = false;
	}

	void QualityChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading)
		{
			return;
		}
		int Choice(int i) => _qualityControls[i].SelectedIndex;
		if (sender == _qualityControls[0] && Choice(0) is >= 0 and < 4)
		{
			_quality = GlassQuality.Levels[Choice(0)] with { Unknown = _quality.Unknown };
		}
		else
		{
			_quality = new GlassQuality
			{
				Percent = GlassQuality.Sizes[Choice(1)], Fps = GlassQuality.Rates[Choice(2)], Antialias = Choice(3),
				Samples = Choice(4), Lighting = Choice(5), Motion = Choice(6), Fullscreen = Choice(7), Saver = Choice(8), FollowTransparency = Choice(9) == 1,
				Unknown = _quality.Unknown,
			};
		}
		ShowQuality();
		QueuePreview();
	}

	// 内置材质改名或切换语言后，已有的用户预设可能重名。只在列表里区分，保留原始名称和配方。
	List<string> ProfileNames(int? legacy = null)
	{
		var names = L.GlassPresets.ToList();
		if (legacy is int index)
		{
			names[8] = L.GlassLegacyPreset(names[index]);
		}
		foreach (string name in _library.Keys)
		{
			string label = name;
			while (names.Contains(label, StringComparer.OrdinalIgnoreCase))
			{
				label = L.GlassCustomPreset(label);
			}
			names.Add(label);
		}
		return names;
	}

	void FillProfiles()
	{
		_loading = true;
		int index = _selected == null ? GlassStyle.Match(_style) : L.GlassPresets.Length + _library.Keys.ToList().IndexOf(_selected);
		// 旧版占用自定义槽位，选择同名的新预设也会触发一次明确切换。
		_legacy = _selected == null && GlassStyle.IsLegacy(_style);
		Profiles.ItemsSource = ProfileNames(_legacy ? index : null);
		ProfileName.Text = _selected ?? string.Empty;
		Profiles.SelectedIndex = _legacy ? 8 : index;
		RenameButton.IsEnabled = DeleteButton.IsEnabled = _selected != null;
		UpdateMarkers();
		_loading = false;
	}

	void ClearLegacyLabel()
	{
		if (_legacy)
		{
			_legacy = false;
			_loading = true;
			int index = Profiles.SelectedIndex;
			Profiles.ItemsSource = ProfileNames();
			Profiles.SelectedIndex = index;
			_loading = false;
		}
	}

	void SetCustom()
	{
		ClearLegacyLabel();
		_loading = true;
		Profiles.SelectedIndex = 8;
		UpdateMarkers();
		_selected = null;
		RenameButton.IsEnabled = DeleteButton.IsEnabled = false;
		_loading = false;
	}

	void LoadStyle()
	{
		_loading = true;
		foreach (var (parameter, control) in _controls)
		{
			control.Value = parameter.Read(_style);
		}
		_loading = false;
	}

	void ChooseProfile(object sender, SelectionChangedEventArgs e)
	{
		int i = Profiles.SelectedIndex;
		if (_loading || i < 0)
		{
			return;
		}
		SelectProfile(i);
	}

	void SelectProfile(int i)
	{
		ClearLegacyLabel();
		_selected = i < GlassStyle.Presets.Length ? null : _library.Keys.ElementAt(i - GlassStyle.Presets.Length);
		ProfileName.Text = _selected ?? string.Empty;
		RenameButton.IsEnabled = DeleteButton.IsEnabled = _selected != null;
		UpdateMarkers();
		if (i == 8)
		{
			return;
		}
		_restore = _style = _selected != null ? _library[_selected] : GlassStyle.Presets[i];
		LoadStyle();
		QueuePreview();
	}

	void Restore(object sender, RoutedEventArgs e)
	{
		_style = _restore;
		FillProfiles();
		LoadStyle();
		QueuePreview();
	}

	void Note(string message) => MessageDialog.Show(_manager, L.GlassEditor, message, L.GlassClose);

	void Store(bool rename)
	{
		string name = ProfileName.Text.Trim();
		if (name.Length is 0 or > 48 || name.Any(char.IsControl) || L.GlassPresets.Contains(name, StringComparer.OrdinalIgnoreCase)
				|| _library.ContainsKey(name) && !(rename && string.Equals(name, _selected, StringComparison.OrdinalIgnoreCase))
				|| _library.Count >= 100 && !rename)
		{
			Note(L.GlassBadName);
			return;
		}
		if (rename && _selected != null)
		{
			_library.Remove(_selected);
		}
		_library.Add(name, _style);
		_restore = _style;
		_selected = name;
		FillProfiles();
	}

	void Duplicate(object sender, RoutedEventArgs e) => Store(false);
	void Rename(object sender, RoutedEventArgs e) => Store(true);

	void Delete(object sender, RoutedEventArgs e)
	{
		if (_selected != null)
		{
			_library.Remove(_selected);
			_selected = null;
			ProfileName.Clear();
			FillProfiles();
		}
	}

	void Import(object sender, RoutedEventArgs e)
	{
		var dialog = new OpenFileDialog { Filter = L.GlassFilter };
		if (dialog.ShowDialog(this) != true)
		{
			return;
		}
		try
		{
			using var input = File.OpenRead(dialog.FileName);
			if (input.Length > 65536)
			{
				throw new InvalidDataException();
			}
			using var doc = JsonDocument.Parse(input, new JsonDocumentOptions { MaxDepth = 4 });
			_restore = _style = GlassStyleConverter.Parse(doc.RootElement, true);
			ProfileName.Text = Path.GetFileNameWithoutExtension(dialog.FileName);
			SetCustom();
			LoadStyle();
			QueuePreview();
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or InvalidDataException or JsonException)
		{
			Note(L.GlassBadFile);
		}
	}

	void Export(object sender, RoutedEventArgs e)
	{
		var dialog = new SaveFileDialog { Filter = L.GlassFilter, DefaultExt = ".json", FileName = "Partita-glass.json" };
		if (dialog.ShowDialog(this) != true)
		{
			return;
		}
		try
		{
			// 另一版独有的参数不导出，导入时只认已知的参数
			File.WriteAllText(dialog.FileName, JsonSerializer.Serialize(_style with { Unknown = null }, new JsonSerializerOptions { WriteIndented = true }));
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Note(L.GlassBadFile);
		}
	}

	static string SourceName(GlassSource source, int index) =>
			L.GlassSourceName(index, $"{source.Width} × {source.Height}  ({source.Left}, {source.Top})");

	void Scan(object sender, RoutedEventArgs e)
	{
		_sources = GlassLive.Choices();
		_choices.Clear();
		Sources.Children.Clear();
		var selected = _manager.Glass.Sources;
		for (int i = 0; i < _sources.Count; i++)
		{
			var screen = _sources[i];
			var current = selected.FirstOrDefault(s => s.ForLookup() == screen);
			var include = new CheckBox
			{
				Content = SourceName(screen, i + 1), IsChecked = current != null || _sources.Count == 1,
				Margin = new Thickness(0, 6, 0, 2),
			};
			var hdr = new CheckBox
			{
				Content = L.GlassHdr, IsChecked = current?.Hdr == true, IsEnabled = include.IsChecked == true,
				Margin = new Thickness(22, 2, 0, 6),
			};
			include.Click += (_, _) => hdr.IsEnabled = include.IsChecked == true;
			_choices.Add((screen, include, hdr));
			Sources.Children.Add(include);
			Sources.Children.Add(hdr);
		}
		StatusChanged();
	}

	void StatusChanged()
	{
		var source = _manager.Glass.Source;
		bool pending = _manager.Glass.Pending;
		AutoCapture.IsChecked = _manager.Settings.GlassAutoCapture;
		LiveStatus.Text = _manager.GlassSuppressed ? L.GlassSystemOff
				: pending ? L.GlassConsentPending
				: _manager.Glass.CaptureFailure is { } failure ? L.GlassProblem(failure)
				: _manager.Settings.UsesPreviewCapture() && source == null && _manager.Glass.Status == GlassFeedStatus.Unavailable ? L.GlassPreviewUnavailable
				: _manager.Settings.GlassAutoCapture && _manager.Settings.UsesPreviewCapture() && source == null && _manager.Glass.VisibleAreas().Length == 0 ? L.GlassPreviewSource
				: L.GlassCaptureStatus(_manager.Glass, _manager.Settings.GlassAutoCapture);
		if (source != null)
		{
			foreach (var display in _manager.Glass.Displays)
			{
				int index = _sources.IndexOf(display.Source.ForLookup());
				if (index >= 0)
				{
					LiveStatus.Text += Environment.NewLine + L.GlassSourceName(index + 1, L.GlassDisplayStatus(display));
				}
			}
			if (!source.Borderless && _manager.Settings.UsesPreviewCapture())
			{
				LiveStatus.Text += Environment.NewLine + L.GlassPreviewUnavailable;
			}
		}
		StopButton.IsEnabled = pending || source != null || _manager.Settings.GlassAutoCapture;
		StopTop.Visibility = StopButton.IsEnabled ? Visibility.Visible : Visibility.Collapsed;
	}

	void StartCapture(object sender, RoutedEventArgs e)
	{
		var selected = _choices.Where(c => c.Include.IsChecked == true)
				.Select(c => c.Screen with { Hdr = c.Hdr.IsChecked == true }).ToArray();
		if (selected.Length == 0)
		{
			Note(L.GlassPick);
			return;
		}
		if (!_manager.GlassCapture.SelectManual(selected))
		{
			Note(L.GlassUnavailable);
		}
		StatusChanged();
	}

	void ChangeAutoCapture(object sender, RoutedEventArgs e)
	{
		_manager.GlassCapture.SetAutomatic(AutoCapture.IsChecked == true);
		StatusChanged();
	}

	void StopCapture(object sender, RoutedEventArgs e)
	{
		_manager.GlassCapture.SetAutomatic(false);
		StatusChanged();
	}

	void PointPreview(object sender, MouseEventArgs e)
	{
		var p = e.GetPosition(Preview);
		_point = new((float)(640 * p.X / Math.Max(1, Preview.ActualWidth)), (float)(480 * p.Y / Math.Max(1, Preview.ActualHeight)));
		QueuePreview(false);
	}

	void LeavePreview(object sender, MouseEventArgs e)
	{
		_point = default;
		QueuePreview(false);
	}

	void ClickPreview(object sender, MouseButtonEventArgs e)
	{
		PointPreview(sender, e);
		_clicks = _clicks.Press(_point, Stopwatch.GetTimestamp(), PreviewMaterial, PreviewQuality.Motion, 2);
		_timer.Interval = TimeSpan.FromMilliseconds(16);
	}

	void ChangeScene(object sender, SelectionChangedEventArgs e)
	{
		if (!_loading)
		{
			QueuePreview(false);
		}
	}

	void RefreshPreview(object sender, RoutedEventArgs e) => QueuePreview();

	static GlassFrame SampleFrame(GlassStyle m, GlassQuality q, GlassImage image, int left, float radius, Vector2 pointer, float hover, GlassMotionFrame motion)
	{
		return new GlassFrame(left, 0, 640, 480, radius * 2, 2, m.Refraction * 0.01f, m.Softness, m.Dispersion * 0.01f,
				m.Shine * 0.01f, pointer.X, pointer.Y, hover, [image])
		{
			Quality = q, Style = m, Margin = 74, Motion = motion,
		};
	}

	void UpdateMarkers()
	{
		foreach (var (index, outline, tick) in _markers)
		{
			bool selected = index == Profiles.SelectedIndex;
			outline.BorderBrush = selected ? SystemColors.HighlightBrush : Brushes.Transparent;
			tick.Visibility = selected ? Visibility.Visible : Visibility.Collapsed;
		}
	}

	async Task MakeThumbnails()
	{
		float defaultRadius = (float)_manager.Settings.CornerRadius;
		var thumbs = await Task.Run(() =>
		{
			var image = _scenes[0] ??= GlassDevice.SampleImage();
			var result = new List<(int Index, System.Windows.Media.Imaging.BitmapSource Bitmap)>();
			for (int i = 0; i < GlassStyle.Presets.Length; i++)
			{
				if (_closed)
				{
					break;
				}
				if (i == 8)
				{
					continue;
				}
				var m = GlassStyle.Presets[i];
				var sample = SampleFrame(m, GlassQuality.Standard, image, 0, m.Radius < 0 ? defaultRadius : m.Radius, default, 0, default);
				var bitmap = _gpu!.Preview(sample);
				var small = new System.Windows.Media.Imaging.TransformedBitmap(bitmap, new System.Windows.Media.ScaleTransform(0.2, 0.2));
				small.Freeze();
				result.Add((i, small));
			}
			return result;
		});
		if (_closed)
		{
			return;
		}
		foreach (var (index, bitmap) in thumbs)
		{
			var name = L.GlassPresets[index];
			var button = new Button
			{
				Content = new Image { Source = bitmap }, Padding = new Thickness(1), ToolTip = name,
				HorizontalContentAlignment = HorizontalAlignment.Stretch, Margin = new Thickness(2), MinHeight = 0, MinWidth = 0,
			};
			System.Windows.Automation.AutomationProperties.SetName(button, name);
			button.Click += (_, _) =>
			{
				if (Profiles.SelectedIndex == index)
				{
					SelectProfile(index);
				}
				else
				{
					Profiles.SelectedIndex = index;
				}
			};
			// 选中框与对勾覆盖在缩略图上方，悬停、键盘焦点和按钮主题均不会抹掉标记。
			var tile = new Grid();
			var outline = new Border { BorderThickness = new Thickness(2), CornerRadius = new CornerRadius(5), IsHitTestVisible = false };
			var tick = new Border
			{
				Width = 16, Height = 16, CornerRadius = new CornerRadius(8), Margin = new Thickness(3),
				VerticalAlignment = VerticalAlignment.Top, HorizontalAlignment = HorizontalAlignment.Right,
				IsHitTestVisible = false, Background = SystemColors.HighlightBrush,
				Child = new System.Windows.Shapes.Path
				{
					Data = Geometry.Parse("M 3,8 L 7,12 L 13,4"), Stroke = SystemColors.HighlightTextBrush, StrokeThickness = 2,
				},
			};
			tile.Children.Add(button);
			tile.Children.Add(outline);
			tile.Children.Add(tick);
			_markers.Add((index, outline, tick));
			Thumbnails.Children.Add(tile);
		}
		_madeThumbnails = true;
		UpdateMarkers();
	}

	public void UpdateProtection()
	{
		LivePreview.IsEnabled = !_manager.Settings.PrivacyMode && _zone?.IsLockedAway != true;
		if (!LivePreview.IsEnabled)
		{
			SuspendPreview();
		}
	}

	public void SuspendPreview()
	{
		if (_previewing)
		{
			LivePreview.IsChecked = false;
			QueuePreview();
		}
		_timer.Stop();
	}

	void QueuePreview(bool zones = true)
	{
		if (_closed)
		{
			return;
		}
		if (zones && (LivePreview.IsChecked == true || _previewing))
		{
			_previewing = LivePreview.IsChecked == true;
			_manager.PreviewZone = _previewing ? _zone?.Model : null;
			_manager.PreviewStyle = _previewing ? PreviewMaterial : null;
			_manager.PreviewQuality = _previewing ? PreviewQuality : null;
			_manager.RefreshAllAppearance();
		}
		_timer.Start();
	}

	// 在样图内短暂演示两个交错落点，不创建飞行窗口，也不使用真实图标和取景画面。
	bool PreviewFlights(long now, int left, GlassStyle style, ref GlassMotionFrame effects)
	{
		if (_flightAt == 0)
		{
			return false;
		}
		var flights = new GlassFlights();
		var landings = new GlassRipples();
		long duration = (long)(FlightPath.Duration.TotalSeconds * Stopwatch.Frequency);
		void Trace(RECT start, RECT target, Vector3 color, long at)
		{
			if (now < at)
			{
				return;
			}
			var path = new FlightPath(start.Offset(left, 0), target.Offset(left, 0), at);
			if (now < at + duration)
			{
				flights = flights.Add(path, color);
				return;
			}
			float power = path.Energy(1, 2, style.VelocityResponse);
			landings = landings.Press(FlightPath.Center(target), at + duration, style, PreviewQuality.Motion, 2, power);
			flights = flights.Add(new FlightPath(target, target, at + duration), color, power);
		}
		Trace(new(-360, 232, -272, 320), new(214, 214, 302, 302), new(1, 0.45f, 0.12f), _flightAt);
		Trace(new(484, 140, 572, 228), new(336, 214, 424, 302), new(0.2f, 0.74f, 1), _flightAt + Stopwatch.Frequency / 10);
		if (!flights.Active(now) && !landings.Active(now, style))
		{
			_flightAt = 0;
			return false;
		}
		effects = effects with { Flights = flights, Landings = landings, ClickTime = now };
		return true;
	}

	async void DrawPreview(object? sender, EventArgs e)
	{
		if (_busy || _closed)
		{
			return;
		}
		var style = PreviewMaterial;
		var q = PreviewQuality;
		bool motion = SystemParameters.ClientAreaAnimation && q.Motion != 0;
		var effects = new GlassMotionFrame();
		long now = Stopwatch.GetTimestamp();
		bool wave = motion && _clicks.Apply(now, style, q.Motion, ref effects);
		_hover = motion ? _hover.Move(_point != default, now, style) : default;
		bool lifting = _hover.Apply(now, style, q.Motion, ref effects, out float hover);
		int scene = Math.Max(0, Scenes.SelectedIndex);
		bool moving = motion && scene == 3 && IsVisible && WindowState != WindowState.Minimized && IsActive;
		int left = moving ? (int)(160 + 159 * Math.Sin(Environment.TickCount64 * 0.00085)) : 0;
		bool flying = motion && PreviewFlights(now, left, style, ref effects);
		_timer.Interval = TimeSpan.FromMilliseconds(wave || lifting || flying ? 16 : 33);
		if (!wave && !moving && !lifting && !flying)
		{
			_timer.Stop();
		}
		if (!wave)
		{
			_clicks = default;
		}
		var pointer = _point;
		float radius = (float)(style.Radius < 0 ? _manager.Settings.CornerRadius : style.Radius);
		_busy = true;
		try
		{
			if (!_manager.Settings.HardwareAcceleration)
			{
				_timer.Stop();
				PreviewFailure.Visibility = Visibility.Visible;
				return;
			}
			var bitmap = await Task.Run(() =>
			{
				_gpu ??= new GlassDevice();
				var image = _scenes[scene] ??= GlassDevice.SampleImage(scene);
				var frame = SampleFrame(style, q, image, left, radius, pointer, hover, effects);
				return _gpu.Preview(frame);
			});
			if (_closed)
			{
				return;
			}
			Preview.Source = bitmap;
			PreviewFailure.Visibility = Visibility.Collapsed;
			if (!_madeThumbnails)
			{
				await MakeThumbnails();
			}
		}
		catch (Exception ex)
		{
			Log.Warn("玻璃预览绘制失败", ex);
			PreviewFailure.Visibility = Visibility.Visible;
			_timer.Stop();
		}
		finally
		{
			_busy = false;
			if (_closed)
			{
				_gpu?.Dispose();
			}
		}
	}

	void Cancel(object sender, RoutedEventArgs e) => Close();

	void Apply(object sender, RoutedEventArgs e)
	{
		if (_closed || _manager.ShuttingDown || _zone != null && !_manager.Windows.Contains(_zone))
		{
			return;
		}
		if (_zone == null)
		{
			_manager.Settings.GlassMaterial = _style;
		}
		else
		{
			_zone.Model.Effect = BackgroundEffect.LiquidGlass;
			_zone.Model.GlassMaterial = _style;
		}
		if (_quality != _originalQuality)
		{
			_manager.Settings.GlassQuality = _quality;
		}
		_manager.Settings.GlassLibrary = _library;
		_manager.SaveSoon();
		_applied = true;
		Close();
	}

	protected override void OnClosed(EventArgs e)
	{
		_closed = true;
		_timer.Stop();
		if (_zone != null)
		{
			_zone.Closed -= ZoneClosed;
		}
		_manager.GlassEditor = null;
		_manager.Glass.StatusChanged -= StatusChanged;
		if (!_busy)
		{
			_gpu?.Dispose();
		}
		_manager.PreviewQuality = null;
		_manager.PreviewStyle = null;
		_manager.PreviewZone = null;
		if ((_previewing || _applied) && !_manager.ShuttingDown)
		{
			_manager.RefreshAllAppearance();
		}
		base.OnClosed(e);
	}
}
