using System.Diagnostics;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	[DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);

	[DllImport("user32.dll", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32.dll")]
	static extern bool CloseDesktop(IntPtr desktop);

	[DllImport("user32.dll", SetLastError = true)]
	static extern bool SetKeyboardState(byte[] state);

	// 隔离桌面新线程可能继承启动时的修饰键状态。只清空当前测试线程的键盘状态表，不向系统发送按键。
	static void PreparePlainKey()
	{
		if (Keyboard.Modifiers != ModifierKeys.None && !SetKeyboardState(new byte[256]))
		{
			throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
		}
	}

	static string _root = "";
	static int _count;

	// 测试入口由单独的构建目标指定，永远不走格律应用初始化或桌面接管。
	[STAThread]
	static int Main(string[] args)
	{
		if (args.FirstOrDefault() == PreviewWorker.Argument)
		{
			PreviewWorker.Run(args);
			return 0;
		}
		if (args is not [var folder, var language] || !Directory.Exists(folder))
		{
			return 2;
		}
		_root = Path.Combine(folder, Guid.NewGuid().ToString("N"));
		Directory.CreateDirectory(_root);
		AppPaths.UseDataDir(_root);
		Log.Init(_root);
		string report = Path.Combine(folder, "test-" + language + ".log");
		File.WriteAllText(report, "");
		int result = 1;
		var desktop = CreateDesktop($"Preview-{Guid.NewGuid():N}", IntPtr.Zero, IntPtr.Zero, 0, 0x01ff, IntPtr.Zero);
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == IntPtr.Zero || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
				Run(report, code => result = code);
			}
			catch (Exception ex)
			{
				File.AppendAllText(report, ex.ToString());
			}
		});
		thread.SetApartmentState(ApartmentState.STA);
		thread.Start();
		thread.Join();
		CloseDesktop(desktop);
		return result;
	}

	static void Run(string report, Action<int> finish)
	{
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		app.Startup += async (_, _) =>
		{
			try
			{
				Settings();
				SizingChecks();
				PulseInstallTest(report);
				File.AppendAllText(report, "settings OK\n");
				await Files(report);
				await WindowTest(report);
				await PreviewDeviceChecks(report);
				await GlassStackTest(report);
				await FlightLayerTest(report);
				await FenceTest(report);
				await VisualTest(report);
				await ScrollFolderTest(report);
				if (Environment.GetEnvironmentVariable("PARTITA_PREVIEW_BENCH") == "1" && L.Current == UiLanguage.Chinese)
				{
					await Measure(report);
				}
				File.AppendAllText(report, $"PASS {_count}\n");
				finish(0);
			}
			catch (Exception ex)
			{
				File.AppendAllText(report, ex.ToString());
			}
			finally
			{
				app.Shutdown();
			}
		};
		app.Run();
	}

	static void Check(bool ok, string name)
	{
		if (!ok)
		{
			throw new InvalidDataException(name);
		}
		_count++;
	}

	static string Local(string file) => Path.Combine(_root, file);

	static void PulseInstallTest(string report)
	{
		// 仅操作隔离验证目录。真实 Pulse 配置不作为测试输入或输出。
		if (!PulseExtension.Available)
		{
			Check(Environment.GetEnvironmentVariable("BundlePulsePreview") != "true", "requested embedded Pulse extension");
			return;
		}
		string root = Local("extensions");
		Check(PulseExtension.InspectStore(root) == PulseExtensionState.Installable && !Directory.Exists(root), "read-only missing store");
		PulseExtension.Export(Local(PulseExtension.FileName));
		using var zip = ZipFile.OpenRead(Local(PulseExtension.FileName));
		Check(zip.Entries.Count == 3 && zip.GetEntry("Partita.PulsePreview.dll") != null, "embedded extension export");
		PulseExtension.InstallFresh(root);
		Check(PulseExtension.InspectStore(root) == PulseExtensionState.Enabled, "install and enable bundled extension");
		string registry = Path.Combine(root, "registry.json");
		string initial = File.ReadAllText(registry);
		bool blocked = false;
		try
		{
			PulseExtension.InstallFresh(root);
		}
		catch (InvalidOperationException)
		{
			blocked = true;
		}
		Check(blocked && File.ReadAllText(registry) == initial, "never overwrite a registered extension");

		string policy = Local("signed-only");
		Directory.CreateDirectory(policy);
		File.WriteAllText(Path.Combine(policy, "signature-policy.json"), "{}");
		Check(PulseExtension.InspectStore(policy) == PulseExtensionState.Manual, "respect signature policy");
		string busy = Local("busy");
		Directory.CreateDirectory(busy);
		using (var gate = File.Open(Path.Combine(busy, ".registry.lock"), FileMode.CreateNew, FileAccess.ReadWrite, FileShare.ReadWrite))
		{
			gate.Lock(0, 1);
			blocked = false;
			try
			{
				PulseExtension.InstallFresh(busy);
			}
			catch (IOException)
			{
				blocked = true;
			}
			Check(blocked && !File.Exists(Path.Combine(busy, "registry.json")), "honor Pulse store lock");
		}
		string other = Local("another-store");
		Directory.CreateDirectory(other);
		string path = Path.Combine(other, "registry.json");
		string existing = "{\"id\":\"other.tool\",\"name\":\"Other\",\"enabled\":false,\"activeRevision\":\"" + new string('a', 64) + "\"}";
		File.WriteAllText(path, "{\"formatVersion\":1,\"packages\":[" + existing + "]}");
		PulseExtension.InstallFresh(other);
		using var json = JsonDocument.Parse(File.ReadAllBytes(path));
		var packages = json.RootElement.GetProperty("packages");
		Check(packages.GetArrayLength() == 2 && packages[0].GetRawText() == existing, "preserve other extensions");
		File.WriteAllText(path, File.ReadAllText(path).Replace("\"enabled\":true", "\"enabled\":false"));
		Check(PulseExtension.InspectStore(other) == PulseExtensionState.Disabled, "distinguish disabled extension");
		File.WriteAllText(path, File.ReadAllText(path).Replace(packages[1].GetProperty("activeRevision").GetString()!, new string('b', 64)));
		Check(PulseExtension.InspectStore(other) == PulseExtensionState.Manual, "do not replace another revision");
		File.AppendAllText(report, $"Pulse bundled install OK {root}\n");
	}

	static void Settings()
	{
		string config = Local("sample.json");
		var options = new (string, PreviewProvider)[]
		{
			("6", PreviewProvider.Pulse), ("\"Pulse\"", PreviewProvider.Pulse), ("\"pulse\"", PreviewProvider.Pulse),
			("\"Auto\"", PreviewProvider.BuiltIn), ("7", PreviewProvider.BuiltIn),
			("0", PreviewProvider.None), ("1", PreviewProvider.BuiltIn), ("2", PreviewProvider.QuickLook), ("3", PreviewProvider.PowerToysPeek),
			("4", PreviewProvider.Seer), ("5", PreviewProvider.Custom), ("99", PreviewProvider.None), ("\"Later\"", PreviewProvider.None),
			("\"None\",\"UseBuiltInPreview\":true", PreviewProvider.BuiltIn), ("\"None\",\"UsePulsePreview\":true", PreviewProvider.Pulse),
		};
		foreach (var (value, expected) in options)
		{
			File.WriteAllText(config, "{\"Fences\":[{\"Title\":\"Pulse\"}],\"CustomPreviewArgs\":\"{path}\",\"PreviewTool\":" + value + "}");
			var settings = SettingsStore.ReadFrom(config);
			Check(settings.PreviewTool == expected && settings.Fences.Single().Title == "Pulse", value);
			SettingsStore.SaveTo(settings, config);
			Check(SettingsStore.ReadFrom(config).PreviewTool == expected, "roundtrip " + value);
			using var doc = JsonDocument.Parse(File.ReadAllText(config));
			// 不认识的值原样写回去，留给认识它的版本
			string stored = value is "99" or "\"Later\"" ? value : $"\"{(expected is PreviewProvider.BuiltIn or PreviewProvider.Pulse ? PreviewProvider.None : expected)}\"";
			Check(doc.RootElement.GetProperty("PreviewTool").GetRawText() == stored, "compat");
		}
		Check(FilePreview.BuildCustomArgs("--test \"{path}\"", @"C:\a b\文件.txt") == "--test \"C:\\a b\\文件.txt\"", "custom quote");
		Check(FilePreview.BuildCustomArgs("--test", @"C:\目录\") == "--test \"C:\\目录\\\\\"", "custom trailing slash");
		Check(!WallpaperBlur.CanSelect(BackgroundEffect.Blur, true) && WallpaperBlur.CanSelect(BackgroundEffect.Blur, false), "live wallpaper disables blur");
		var disabledBlur = L.BackgroundEffectName(BackgroundEffect.Blur, true);
		Check(disabledBlur.StartsWith(BackgroundEffect.Blur.DisplayName(), StringComparison.Ordinal)
				&& (L.Current == UiLanguage.Chinese ? disabledBlur.Contains('（') && disabledBlur.EndsWith('）') : disabledBlur.Contains('(') && disabledBlur.EndsWith(')')),
				"disabled blur shows the reason in parentheses");
		Check(Enum.GetValues<BackgroundEffect>().All(effect => L.BackgroundEffectName(effect, false) == effect.DisplayName()
				&& (effect == BackgroundEffect.Blur || L.BackgroundEffectName(effect, true) == effect.DisplayName())), "restore normal effect labels");
		Check(WallpaperBlur.CanSelect(BackgroundEffect.LiquidGlass, true) && WallpaperBlur.CanSelect(BackgroundEffect.Acrylic, true), "live wallpaper retains effects");
		Check(new AppSettings().PreviewTool == PreviewProvider.BuiltIn, "built-in default");
		var plain = new AppSettings { PreviewFollowsAppearance = false };
		SettingsStore.SaveTo(plain, config);
		Check(!SettingsStore.ReadFrom(config).PreviewFollowsAppearance, "appearance preference");
		Check(SettingsStore.ReadFrom(config).PreviewEffect(null) == null && !plain.UsesPreviewCapture(), "old independent setting stays opaque");
		var zone = new FenceSettings { Effect = BackgroundEffect.Translucent };
		var choices = new ComboBox();
		SettingsWindow.LoadPreviewBackgrounds(choices, null);
		Check(choices.Items.Count == 5 && choices.SelectedIndex == 0 && choices.SelectedItem is ComboBoxItem { Tag: null } first
				&& Equals(first.Content, L.PreviewDefault), "independent appearance default");
		foreach (var chosen in Enum.GetValues<BackgroundEffect>())
		{
			SettingsWindow.LoadPreviewBackgrounds(choices, chosen);
			Check(choices.SelectedItem is ComboBoxItem entry && Equals(entry.Tag, chosen) && Equals(entry.Content, chosen.DisplayName()), "appearance dropdown");
			plain.PreviewBackground = chosen;
			SettingsStore.SaveTo(plain, config);
			var saved = SettingsStore.ReadFrom(config);
			Check(saved.PreviewEffect(zone) == chosen, "independent background round trip " + chosen);
			Check(saved.UsesPreviewCapture() == (chosen is BackgroundEffect.Blur or BackgroundEffect.LiquidGlass), "appearance source visibility");
			saved.PreviewFollowsAppearance = true;
			Check(saved.PreviewEffect(zone) == zone.Effect && saved.PreviewBackground == chosen, "independent selection preserved");
		}
		plain.PreviewBackground = (BackgroundEffect)999;
		Check(plain.PreviewEffect(null) == null, "unknown background falls back to default");
		SettingsWindow.LoadPreviewBackgrounds(choices, BackgroundEffect.Blur);
		SettingsWindow.UpdateBlurChoice(choices, true, true);
		Check(choices.SelectedItem is ComboBoxItem { IsEnabled: false } disabled && Equals(disabled.Content, disabledBlur), "preview blur reason");
		SettingsWindow.UpdateBlurChoice(choices, true, false);
		Check(choices.SelectedItem is ComboBoxItem { IsEnabled: true } restored && Equals(restored.Content, BackgroundEffect.Blur.DisplayName()), "preview blur restored");
		FilePreview.ConfigureHook(PreviewProvider.BuiltIn);
		Check(FilePreview.CanPreviewFromHook(), "first key");
		FilePreview.ConfigureHook(PreviewProvider.None);
		Check(!FilePreview.CanPreviewFromHook(), "disabled");
	}

	static void Archive(string file, params (string Name, string Text)[] parts)
	{
		using var archive = ZipFile.Open(Local(file), ZipArchiveMode.Create);
		foreach (var part in parts)
		{
			using var writer = new StreamWriter(archive.CreateEntry(part.Name).Open());
			writer.Write(part.Text);
		}
	}

	static void Pdf()
	{
		using var file = File.Create(Local("two.pdf"));
		void Add(string s) => file.Write(Encoding.ASCII.GetBytes(s + "\n"));
		Add("%PDF-1.4");
		List<long> offsets = [];
		void Obj(string content)
		{
			offsets.Add(file.Position);
			Add($"{offsets.Count} 0 obj\n{content}\nendobj");
		}
		Obj("<< /Type /Catalog /Pages 2 0 R >>");
		Obj("<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>");
		Obj("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 300] /Resources << >> >>");
		Obj("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 240] /Resources << >> >>");
		var position = file.Position;
		Add("xref\n0 5\n0000000000 65535 f ");
		foreach (long offset in offsets)
		{
			Add($"{offset:D10} 00000 n ");
		}
		Add($"trailer\n<< /Root 1 0 R /Size 5 >>\nstartxref\n{position}\n%%EOF");
	}

	static async Task Measure(string report)
	{
		File.WriteAllText(Local("sample.log"), new string('x', 1024 * 1024));
		using (var file = File.Create(Local("large.jpg")))
		{
			var jpeg = new JpegBitmapEncoder();
			var image = BitmapSource.Create(4000, 3000, 96, 96, PixelFormats.Bgr24, null, new byte[36000000], 12000);
			jpeg.Frames.Add(BitmapFrame.Create(image));
			jpeg.Save(file);
		}
		foreach (var name in new[] { "sample.log", "large.jpg" })
		{
			foreach (bool cold in new[] { true, false })
			{
				var durations = new List<long>();
				using var shared = new PreviewWorkerClient();
				for (int i = cold ? 1 : 0; i <= 30; i++)
				{
					using var instance = cold ? new PreviewWorkerClient() : null;
					var worker = instance ?? shared;
					var watch = Stopwatch.StartNew();
					var result = await worker.ReadAsync(new(i + 1, Local(name), false, 1600), CancellationToken.None);
					long elapsed = watch.ElapsedMilliseconds;
					Check(name == "large.jpg" ? result is { Width: 1600, Height: 1200, Kind: PreviewKind.Image } : result.Status == PreviewStatus.Partial, name);
					if (i > 0)
					{
						durations.Add(elapsed);
					}
				}
				durations.Sort();
				File.AppendAllText(report, $"{name} cold={cold} count={durations.Count} p50={durations[14]}ms p95={durations[28]}ms max={durations[29]}ms\n");
			}
		}
	}

	static void ImageFiles()
	{
		foreach (var ext in new[] { "png", "gif", "jpg", "bmp", "tif" })
		{
			BitmapEncoder encoder = ext switch
			{
				"png" => new PngBitmapEncoder(), "gif" => new GifBitmapEncoder(), "jpg" => new JpegBitmapEncoder(),
				"tif" => new TiffBitmapEncoder(), _ => new BmpBitmapEncoder(),
			};
			var bitmap = BitmapSource.Create(240, 160, 96, 96, PixelFormats.Bgr24, null, new byte[240 * 160 * 3], 240 * 3);
			encoder.Frames.Add(BitmapFrame.Create(bitmap));
			using var file = File.Create(Local("photo." + ext));
			encoder.Save(file);
		}
		var iconEncoder = new PngBitmapEncoder();
		var tile = BitmapSource.Create(32, 32, 96, 96, PixelFormats.Bgra32, null, new byte[32 * 32 * 4], 32 * 4);
		iconEncoder.Frames.Add(BitmapFrame.Create(tile));
		using var stream = new MemoryStream();
		iconEncoder.Save(stream);
		var png = stream.ToArray();
		using var icon = new BinaryWriter(File.Create(Local("photo.ico")));
		icon.Write(new byte[] { 0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0 });
		icon.Write(png.Length);
		icon.Write(22);
		icon.Write(png);
	}

	static void MoreArchives()
	{
		// 自制的 RAR 4 存储样本，仅含内容为 ABC 的 sample.txt。
		File.WriteAllBytes(Local("names.rar"), Convert.FromHexString(
				"526172211a0700cf907300000d0000000000000027a47400802a00030000000300000002480383a3"
				+ "0080215914300a002000000073616d706c652e747874414243c43d7b00400700"));
		using (var file = File.Create(Local("test.tar")))
		using (var tar = new System.Formats.Tar.TarWriter(file))
		{
			tar.WriteEntry(Local("empty.txt"), "inside.txt");
		}
		using var process = Process.Start(new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "tar.exe"), "--format=7zip -cf names.7z empty.txt")
		{
			UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = _root,
		});
		Check(process != null && process.WaitForExit(5000) && process.ExitCode == 0, "7zip fixture");
	}

	static async Task MediaSamples()
	{
		// 仅创建合成的无声样本，不访问用户的媒体库和音量设置。
		using (var wav = new BinaryWriter(File.Create(Local("silent.wav"))))
		{
			wav.Write("RIFF"u8);
			wav.Write(16036);
			wav.Write("WAVEfmt "u8);
			wav.Write(16);
			wav.Write((short)1);
			wav.Write((short)1);
			wav.Write(8000);
			wav.Write(16000);
			wav.Write((short)2);
			wav.Write((short)16);
			wav.Write("data"u8);
			wav.Write(16000);
			wav.Write(new byte[16000]);
		}
		var folder = await Windows.Storage.StorageFolder.GetFolderFromPathAsync(_root);
		var output = await folder.CreateFileAsync("clip.mp4");
		var composition = new Windows.Media.Editing.MediaComposition();
		composition.Clips.Add(Windows.Media.Editing.MediaClip.CreateFromColor(Windows.UI.Color.FromArgb(255, 62, 112, 216), TimeSpan.FromSeconds(1)));
		var profile = Windows.Media.MediaProperties.MediaEncodingProfile.CreateMp4(Windows.Media.MediaProperties.VideoEncodingQuality.Wvga);
		var failure = await composition.RenderToFileAsync(output, Windows.Media.Editing.MediaTrimmingPreference.Fast, profile);
		Check(failure == Windows.Media.Transcoding.TranscodeFailureReason.None, failure.ToString());
	}

	static async Task Files(string report)
	{
		File.WriteAllText(Local("中文 and English.txt"), "格律 🚀\nabc");
		File.WriteAllText(Local("u16.txt"), "中文", Encoding.Unicode);
		File.WriteAllText(Local("gb.txt"), "中文", CodePagesEncodingProvider.Instance.GetEncoding(936)!);
		File.WriteAllText(Local("large.log"), new string('a', 90000));
		File.WriteAllText(Local("empty.txt"), "");
		File.WriteAllText(Local("bad.png"), "invalid picture");
		File.WriteAllBytes(Local("binary.dat"), [0, 0, 1, 2]);
		Directory.CreateDirectory(Local("empty"));
		Directory.CreateDirectory(Local("many"));
		for (int i = 0; i < 205; i++)
		{
			File.WriteAllText(Local($"many/{i}"), "");
		}
		ImageFiles();
		MoreArchives();
		Pdf();
		PdfParserChecks();
		await MediaSamples();
		Archive("tree.zip", ("中文/子目录/a.txt", "test"), ("中文/", ""), ("中文/子目录/b.txt", "more text"), ("照片\\img.jpg", "photo"), ("z.txt", "end"));
		Archive("names.zip", ("中文/abc.txt", "test"), ("../outside.txt", "must stay in zip"));
		Archive("doc.docx", ("word/document.xml", "<doc><p><pStyle val='Heading1'/><t>格律正文</t></p><p><blip embed='fig'/></p></doc>"),
				("word/_rels/document.xml.rels", "<links><Relationship Id='fig' Target='media/figure.png'/></links>"));
		using (var doc = ZipFile.Open(Local("doc.docx"), ZipArchiveMode.Update))
		{
			doc.CreateEntryFromFile(Local("photo.png"), "word/media/figure.png");
		}
		Archive("bad.docx", ("word/document.xml", "<!DOCTYPE doc [<!ENTITY x 'no'>]><doc><p><t>&x;</t></p></doc>"));
		Archive("sheet.xlsx", ("xl/sharedStrings.xml", "<sst><si><t>总计</t></si></sst>"),
				("xl/workbook.xml", "<book xmlns:r='urn:r'><sheet name='Test' r:id='s'/></book>"),
				("xl/_rels/workbook.xml.rels", "<links><Relationship Id='s' Target='worksheets/sheet1.xml'/></links>"),
				("xl/worksheets/sheet1.xml", "<doc><row><c r='A1' t='s'><v>0</v></c><c r='C1'><v>42</v></c></row></doc>"));
		Archive("deck.pptx", ("ppt/presentation.xml", "<doc xmlns:r='urn:r'><sldId r:id='s2'/><sldId r:id='s1'/></doc>"),
				("ppt/_rels/presentation.xml.rels", "<rels><Relationship Id='s1' Target='slides/slide1.xml'/><Relationship Id='s2' Target='slides/slide2.xml'/></rels>"),
				("ppt/slides/slide1.xml", "<slide><p><t>second</t></p></slide>"),
				("ppt/slides/_rels/slide2.xml.rels", "<links><Relationship Id='fig' Target='../media/figure.png'/></links>"),
				("ppt/slides/slide2.xml", """
						<slide><cSld><bg><solidFill><srgbClr val="224466"/></solidFill></bg><spTree>
							<sp><p><t>first</t></p></sp>
							<pic><blipFill><blip embed="fig"/></blipFill>
								<spPr><xfrm><off x="6096000" y="1714500"/><ext cx="4572000" cy="3429000"/></xfrm></spPr>
							</pic>
						</spTree></cSld></slide>
						"""));
		using (var deck = ZipFile.Open(Local("deck.pptx"), ZipArchiveMode.Update))
		{
			deck.CreateEntryFromFile(Local("photo.png"), "ppt/media/figure.png");
		}
		using var worker = new PreviewWorkerClient();
		int id = 0;
		async Task<PreviewResult> Read(string name, int page = 0)
		{
			var timer = Stopwatch.StartNew();
			var response = await worker.ReadAsync(new(++id, Local(name), false, 128, page), CancellationToken.None);
			File.AppendAllText(report, $"{name} {response.Kind} {response.Status} {timer.ElapsedMilliseconds}ms\n");
			return response;
		}
		Check((await Read("中文 and English.txt")).Text?.Contains("🚀") == true, "Unicode");
		Check((await Read("u16.txt")).Text?.Contains("中文") == true, "UTF16");
		Check((await Read("gb.txt")).Text?.Contains("中文") == true, "GB");
		Check((await Read("large.log")).Status == PreviewStatus.Partial, "cap");
		Check((await Read("empty.txt")).Status == PreviewStatus.Complete, "empty");
		Check((await Read("binary.dat")).Kind == PreviewKind.Information, "binary");
		Check((await Read("empty")).Entries?.Length == 0, "empty directory");
		Check((await Read("many")).Entries?.Length == 200, "partial directory");
		Check((await Read("bad.png")).Status == PreviewStatus.Invalid, "corrupt image");
		foreach (var ext in new[] { "png", "gif", "jpg", "bmp", "tif" })
		{
			var photo = await Read("photo." + ext);
			Check(photo.Width == 128 && photo.Pixels?.Length == photo.Width * photo.Height * 4, ext);
		}
		var largePage = await worker.ReadAsync(new(++id, Local("two.pdf"), false, 2048), CancellationToken.None);
		Check(largePage.Kind == PreviewKind.Pdf && Math.Max(largePage.Width, largePage.Height) <= 2048, "PDF DPI");
		File.AppendAllText(report, $"large pdf {largePage.Status} {largePage.Width} x {largePage.Height} {largePage.Pixels?.Length}\n");
		Check((await Read("silent.wav")).Kind == PreviewKind.Audio, "WAV");
		Check((await Read("clip.mp4")).Kind == PreviewKind.Video, "MP4");
		var one = await Read("two.pdf");
		var two = await Read("two.pdf", 1);
		Check(one.Pages == 2 && one.Height > one.Width && two.Width > two.Height, "pdf");
		// 连续阅读的排版信息只在请求时附带，按分段列出每页尺寸，横竖页各自保留。
		Check(one.PageSizes == null, "PDF sizes only on request");
		var layout = await worker.ReadAsync(new(++id, Local("two.pdf"), false, 600, 1, Layout: true), CancellationToken.None);
		Check(layout.PageSizes is [var w0, var h0, var w1, var h1] && h0 > w0 && w1 > h1 && layout.Width > layout.Height, "PDF layout sizes");
		PagedPdf("long.pdf", 1200);
		var watch = Stopwatch.StartNew();
		var head = await worker.ReadAsync(new(++id, Local("long.pdf"), false, 600, 0, Layout: true), CancellationToken.None);
		long headTime = watch.ElapsedMilliseconds;
		var tail = await worker.ReadAsync(new(++id, Local("long.pdf"), false, 600, 1100, Layout: true), CancellationToken.None);
		File.AppendAllText(report, $"long pdf layout {headTime} ms, tail {watch.ElapsedMilliseconds - headTime} ms\n");
		Check(head.Pages == 1200 && head.PageSizes?.Length == 2000 && tail.PageSizes?.Length == 400, "long PDF layout segments");
		await PdfWorkerChecks(worker, () => ++id);
		Check((await Read("names.zip")).Entries?.Length == 2 && !File.Exists(Local("outside.txt")), "archive");
		var article = await Read("doc.docx");
		Check(article.Text?.Contains("## 格律正文") == true && article.Illustrations is [{ Line: 1 }] && article.Pixels != null, "docx image and heading");
		Check((await Read("bad.docx")).Kind == PreviewKind.Information, "DTD");
		Check((await Read("sheet.xlsx")).Text?.Contains("总计\t\t42") == true, "xlsx");
		var slides = await Read("deck.pptx");
		var slide2 = await Read("deck.pptx", 1);
		Check(slides is { Pages: 2, Pixels.Length: > 0 } && slides.Text!.Contains("first") && slide2.Text!.Contains("second"), "slides");
		int center = (slides.Width * (slides.Height / 2) + slides.Width * 3 / 4) * 4;
		Check(slides.Status == PreviewStatus.Complete && slides.Pixels is [0x66, 0x44, 0x22, 0xFF, ..] && slides.Pixels[center] == 0, "slide background and picture");
		Check(slide2.Status == PreviewStatus.Partial, "slide without shape data");
		Check((await worker.ReadAsync(new(++id, @"\\invalid\skip\never.txt", false, 128), CancellationToken.None)).Status == PreviewStatus.NotLocal, "UNC");
		Check((await Read("names.rar")).Entries?.First().Name == "sample.txt", "rar");
		Check((await Read("photo.ico")).Kind == PreviewKind.Image, "ico");
		Check((await Read("test.tar")).Entries?.First().Name == "inside.txt", "tar");
		Check((await Read("names.7z")).Entries?.First().Name == "empty.txt", "7z");
		var nested = Directory.CreateDirectory(Local("资料 🌊")).FullName;
		foreach (var ext in new[] { "7z", "rar" })
		{
			var expected = ext == "7z" ? "empty.txt" : "sample.txt";
			string longName = new string('a', 270 - nested.Length - ext.Length - 2) + "." + ext;
			foreach (var copy in new[] { Local("海浪🌊." + ext), Path.Combine(nested, "归档." + ext), Path.Combine(nested, longName) })
			{
				File.Copy(Local("names." + ext), copy);
				var contents = await Read(Path.GetRelativePath(_root, copy));
				Check(contents.Status == PreviewStatus.Complete && contents.Entries is [var first] && first.Name == expected, "unicode archive " + copy);
				using var probe = File.Open(copy, FileMode.Open, FileAccess.ReadWrite, FileShare.None);
			}
		}
		string[] members = ["ascii.txt", "海岸.txt", "dir/one.txt", "dir/", "dir/two.txt", "海岸 🌊.txt", "after.txt"];
		void Tar(string name, IEnumerable<string> paths, System.Formats.Tar.TarEntryFormat format)
		{
			using var file = File.Create(Local(name));
			using var tar = new System.Formats.Tar.TarWriter(file, format, leaveOpen: false);
			foreach (string path in paths)
			{
				if (path.EndsWith('/'))
				{
					tar.WriteEntry(new System.Formats.Tar.PaxTarEntry(System.Formats.Tar.TarEntryType.Directory, path));
				}
				else
				{
					tar.WriteEntry(Local("中文 and English.txt"), path);
				}
			}
		}
		Tar("mixed.tar", members, System.Formats.Tar.TarEntryFormat.Pax);
		Tar("emoji.tar", ["海岸 🌊.txt"], System.Formats.Tar.TarEntryFormat.Ustar);
		Tar("long.tar", [new string('A', 150) + "🌊.txt"], System.Formats.Tar.TarEntryFormat.Gnu);
		Tar("many.tar", Enumerable.Range(0, 205).Select(i => $"item-{i}.txt"), System.Formats.Tar.TarEntryFormat.Ustar);
		using (var file = File.Create(Local("mixed.tgz")))
		using (var zipped = new GZipStream(file, CompressionLevel.Fastest))
		using (var input = File.OpenRead(Local("mixed.tar")))
		{
			input.CopyTo(zipped);
		}
		foreach (string name in new[] { "mixed.tar", "mixed.tgz" })
		{
			var mixed = await Read(name);
			Check(mixed.Status == PreviewStatus.Complete && mixed.Entries is { Length: 7 } rows && rows[3].Folder
					&& rows.Select(row => row.Name).SequenceEqual(members), "Unicode TAR full listing " + name);
			using var probe = File.Open(Local(name), FileMode.Open, FileAccess.ReadWrite, FileShare.None);
		}
		Check((await Read("emoji.tar")).Entries is [{ Name: "海岸 🌊.txt" }], "Unicode-only TAR");
		Check((await Read("long.tar")).Entries is [var longEntry] && longEntry.Name == new string('A', 150) + "🌊.txt", "GNU long path");
		Check((await Read("many.tar")) is { Status: PreviewStatus.Partial, Entries.Length: 200 }, "TAR entry budget");
		File.WriteAllText(Local("broken.tar"), "not an archive");
		Check((await Read("broken.tar")).Status == PreviewStatus.Invalid, "broken TAR");
		File.WriteAllText(Local("broken.7z"), "not an archive");
		Check((await Read("broken.7z")).Status == PreviewStatus.Invalid, "no usable member in a damaged archive");
		File.Move(Local("photo.jpg"), Local("renamed.jpg"));
		Check((await Read("renamed.jpg")).Kind == PreviewKind.Image, "file released");
		// 只终止本次测试创建的专用解析进程，验证下一请求能重新握手。
		var field = typeof(PreviewWorkerClient).GetField("_process", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic);
		if (field?.GetValue(worker) is Process child && child.Id != Environment.ProcessId && child.MainModule?.FileName == Environment.ProcessPath)
		{
			child.Kill();
			Check(child.WaitForExit(2000), "worker exit");
			Check((await Read("renamed.jpg")).Kind == PreviewKind.Image, "restart after exit");
		}
		else
		{
			throw new InvalidDataException("worker not found");
		}
		using var canceled = new CancellationTokenSource();
		canceled.Cancel();
		try
		{
			await worker.ReadAsync(new(++id, Local("two.pdf"), false, 128), canceled.Token);
			throw new InvalidOperationException();
		}
		catch (OperationCanceledException)
		{
			Check((await Read("empty.txt")).Kind == PreviewKind.Text, "recover");
		}
	}

	static async Task FenceTest(string report)
	{
		// 只实例化分区窗口，直接填充内存选区，不启动管理器或监视真实桌面。
		var resources = new ResourceDictionary { Source = new Uri("pack://application:,,,/MyDesktop;component/Themes/FenceStyles.xaml") };
		Application.Current.Resources.MergedDictionaries.Add(resources);
		await SelectionLightTest(report);
		await StackForegroundTest(report);
		await GlassStudioChecks(report);
		var settings = new AppSettings { PreviewTool = PreviewProvider.BuiltIn, GlassAutoCapture = false };
#if PARTITA_CLICK_RAISE
		settings.RaiseFenceOnClick = true;
#endif
		var manager = new FenceManager(settings);
		settings.DefaultColor = "#16212B";
		var model = new FenceSettings
		{
			Title = "Zone", IsPortal = true, FolderPath = _root, Color = "#F0FAFE", Opacity = 0.92, Border = true, Background = BackgroundEffect.Translucent,
		};
		var fence = new FenceWindow(manager, model) { Width = 600, Height = 320 };
		fence.Show();
		fence.Activate();
		var list = (ListBox)fence.FindName("ItemsList");
		var test = FenceItem.Create(new FileInfo(Local("中文 and English.txt")));
		var next = FenceItem.Create(new FileInfo(Local("photo.png")));
		var items = (IList<FenceItem>)fence.Items;
		items.Add(test);
		items.Add(next);
		list.SelectedItem = test;
		await Task.Delay(80);
#if PARTITA_CLICK_RAISE
		manager.RaiseOnClick(fence);
#else
		DesktopHost.RaiseExpanded(fence.Handle, fence.BackdropHandle);
#endif
		PreparePlainKey();
		var key = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(fence), Environment.TickCount, Key.Space)
		{
			RoutedEvent = Keyboard.PreviewKeyDownEvent,
		};
		fence.RaiseEvent(key);
		Check(key.Handled && manager.Preview.IsFrom(fence), "zone key");
		var preview = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
		var watch = Stopwatch.StartNew();
		var body = (RichTextBox)preview.FindName("Body");
		while (TextOf(body).Length == 0 && watch.ElapsedMilliseconds < 3000)
		{
			await Task.Delay(30);
		}
		File.AppendAllText(report, $"zone {watch.ElapsedMilliseconds}ms {TextOf(body).Length}\n");
		Check(TextOf(body).Contains("格律") && list.SelectedItem == test, "zone content");
		Check(preview.Backdrop == null && preview.Underlay == null, "zone overrides global material");
		Check(SystemParameters.HighContrast || preview.Resources["Ink"] is SolidColorBrush ink && ink.Color.R < 90, "use zone appearance");
		await CheckPreviewOrder(manager, fence, preview, report);
		model.PasswordLocked = true;
		await Task.Delay(350);
		Check(!preview.IsVisible && !manager.ToggleFilePreview(fence), "locked zone");
		Check(DesktopHost.PreviewFloor == 0, "closed preview releases the stacking constraint");
		fence.CloseForReal();
	}

	static async Task WindowTest(string report)
	{
		var owner = new Window { ShowInTaskbar = false, Width = 400, Height = 300 };
		owner.Show();
		var text = FenceItem.Create(new FileInfo(Local("中文 and English.txt")));
		var image = FenceItem.Create(new FileInfo(Local("photo.png")));
		var pdf = FenceItem.Create(new FileInfo(Local("two.pdf")));
		var source = PreviewSource.Create(owner, [text, image, pdf], [text], text, _ => true, _ => { });
		var selected = PreviewSource.Create(owner, [text, image, pdf], [image, text], image, _ => true, _ => { });
		Check(selected is { Index: 1, Items.Length: 2 }, "selection");
		var controller = new PreviewController();
		var settings = new AppSettings { PreviewTool = PreviewProvider.BuiltIn };
		Check(controller.Start(settings, source), "start");
		await Task.Delay(80);
		var window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
		T Find<T>(string name) => (T)window.FindName(name);
		async Task WaitFor(Func<bool> condition, string tag)
		{
			var watch = Stopwatch.StartNew();
			while (!condition() && watch.ElapsedMilliseconds < 5500)
			{
				await Task.Delay(40);
			}
			File.AppendAllText(report, $"{tag} {watch.ElapsedMilliseconds}ms {Find<TextBlock>("FileTitle").Text} {Find<TextBlock>("PageLabel").Text} "
					+ $"{Find<TextBlock>("Message").Text} {Find<TextBlock>("Status").Text}\n");
			if (window.IsVisible)
			{
				await Task.Delay(150);
				window.UpdateLayout();
				var bitmap = new RenderTargetBitmap((int)window.ActualWidth, (int)window.ActualHeight, 96, 96, PixelFormats.Pbgra32);
				bitmap.Render(window);
				var encoder = new PngBitmapEncoder();
				encoder.Frames.Add(BitmapFrame.Create(bitmap));
				using var output = File.Create(Local(tag + ".png"));
				encoder.Save(output);
			}
		}
		void KeyDown(Key key)
		{
			PreparePlainKey();
			var args = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(window), Environment.TickCount, key)
			{
				RoutedEvent = Keyboard.PreviewKeyDownEvent,
			};
			window.RaiseEvent(args);
			Check(args.Handled, $"key={key} active={window.IsActive} modified={Keyboard.Modifiers != ModifierKeys.None}");
		}
		await WaitFor(() => TextOf(Find<RichTextBox>("Body")).Length > 0, "text");
		File.AppendAllText(report, $"active={window.IsActive} body={TextOf(Find<RichTextBox>("Body")).Length}\n");
		Check(TextOf(Find<RichTextBox>("Body")).Contains("格律"), "display");
		var textRect = WindowRect(window);
		KeyDown(Key.Right);
		await WaitFor(() => Find<Image>("Picture").Source != null, "picture");
		Check(Find<Image>("Picture").Source != null, "next");
		var imageRect = WindowRect(window);
		var picture = Find<Image>("Picture");
		double dpi = VisualTreeHelper.GetDpi(window).DpiScaleX;
		File.AppendAllText(report, $"image size={imageRect.Width}x{imageRect.Height} dpi={dpi} pixels={picture.ActualWidth * dpi}x{picture.ActualHeight * dpi}\n");
		Check(Math.Abs(picture.ActualWidth * dpi - 240) < 1.1 && Math.Abs(picture.ActualHeight * dpi - 160) < 1.1, "native image size");
		Check(imageRect.Height < textRect.Height && Find<TextBlock>("Scale").Text.Contains("100"), "compact window and original scale");
		Find<Button>("ZoomIn").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Check(WindowRect(window).Equals(imageRect), "zoom keeps the frame");
		KeyDown(Key.Right);
		await WaitFor(() => Find<TextBlock>("PageLabel").Text.Length > 0, "pdf");
		Check(Find<TextBlock>("PageLabel").Text.Contains("1 / 2"), "first PDF page");
		var pdfRect = WindowRect(window);
		File.AppendAllText(report, $"PDF size={pdfRect.Width}x{pdfRect.Height} text size={textRect.Width}x{textRect.Height}\n");
		Check(pdfRect.Height > imageRect.Height && pdfRect.Width > imageRect.Width, "PDF gets more reading space");
		KeyDown(Key.PageDown);
		await WaitFor(() => Find<TextBlock>("PageLabel").Text.Contains("2 / 2"), "page2");
		Check(Find<TextBlock>("PageLabel").Text.Contains("2 / 2"), "second PDF page");
		Check(WindowRect(window).Equals(pdfRect), "mixed PDF page orientations do not resize the window");
		var sections = Find<ListBox>("Sections");
		Check(sections.Items.Count == 2 && sections.SelectedIndex == 1, "PDF navigation");
		ClickRow(sections, 0);
		await WaitFor(() => Find<TextBlock>("PageLabel").Text.Contains("1 / 2"), "pdf-back");
		Check(Find<TextBlock>("PageLabel").Text.Contains("1 / 2") && Find<Canvas>("Sheets").Children.Count == 2, "PDF thumbnail");
		Find<Button>("ToggleSide").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Check(!sections.IsVisible, "hide sidebar");
		Find<Button>("ToggleSide").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Check(sections.IsVisible, "show sidebar");
		for (int i = 0; i < 50; i++)
		{
			KeyDown(Key.Left);
			KeyDown(Key.Right);
		}
		KeyDown(Key.Left);
		KeyDown(Key.Left);
		await WaitFor(() => TextOf(Find<RichTextBox>("Body")).Length > 0, "final");
		Check(TextOf(Find<RichTextBox>("Body")).Contains("格律") && Find<Image>("Picture").Source == null, "latest wins");
		Check(WindowRect(window).Width == textRect.Width && WindowRect(window).Height == textRect.Height, "latest item restores reading size");
		ManualSize(window);
		var manual = WindowRect(window);
		Check(manual.Width < textRect.Width, "manual resize");
		KeyDown(Key.Right);
		await WaitFor(() => Find<Image>("Picture").Source != null, "manual-image");
		Check(WindowRect(window).Equals(manual) && Find<Image>("Picture").Source != null, "navigation keeps manual bounds");
		KeyDown(Key.Escape);
		Check(!window.IsVisible && !controller.IsFrom(owner), "escape");
		Check(controller.Start(settings, source), "reopen");
		await Task.Delay(100);
		window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
		Check(WindowRect(window).Width == textRect.Width && WindowRect(window).Height == textRect.Height, "automatic sizing on reopen");
		KeyDown(Key.Space);
		await Task.Delay(300);
		Check(!window.IsVisible && TextOf(Find<RichTextBox>("Body")) == "", "space");
		foreach (var name in new[] { "silent.wav", "clip.mp4" })
		{
			var file = FenceItem.Create(new FileInfo(Local(name)));
			var mediaSource = PreviewSource.Create(owner, [file], [file], file, _ => true, _ => { });
			Check(controller.Start(settings, mediaSource), "media start");
			await Task.Delay(100);
			window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
			await WaitFor(() => Find<Button>("Play").IsEnabled && Find<Button>("Play").IsVisible, name);
			Check(Find<Button>("Play").IsEnabled && Find<Button>("Play").IsVisible, "media loaded " + name);
			var media = Find<Grid>("PlayerHost").Children.OfType<MediaElement>().Single();
			Find<Slider>("Volume").Value = 24;
			Check(Math.Abs(media.Volume - 0.24) < 0.01, "volume " + name);
			Find<Button>("Mute").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			Check(media.Volume == 0, "mute " + name);
			Find<Button>("Mute").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			Check(Math.Abs(media.Volume - 0.24) < 0.01, "unmute " + name);
			Find<Button>("Play").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			await Task.Delay(500);
			File.AppendAllText(report, $"playback {name} {Find<Slider>("Seek").Value}\n");
			Check(Find<Slider>("Seek").Value > 0, "playing " + name);
			KeyDown(Key.Space);
			Check(Find<Grid>("PlayerHost").Children.Count == 0, "player released");
		}
		var gated = PreviewSource.Create(owner, [text], [text], text, _ => PreviewSource.Allowed(PrivacyArea.DesktopIcons), _ => { });
		Check(controller.Start(settings, gated), "privacy");
		var old = Privacy.Current;
		Privacy.Update(old with { DesktopIcons = new(true, true, false) });
		Check(!controller.IsFrom(owner) && !controller.Start(settings, gated), "privacy close and block");
		Privacy.Update(old);
		Check(controller.Start(settings, source), "hide");
		owner.Hide();
		Check(!controller.IsFrom(owner), "owner hidden");
		owner.Close();
	}
}
