using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	static async Task VisualTest(string report)
	{
		File.WriteAllText(Local("guide.md"), "# Coastal journal\n\n## Sunrise\n> 06:00\n" + string.Concat(Enumerable.Repeat("Morning walk\n\n", 20))
				+ "## Noon\n\n- [x] Checked\n\n| X | Y |\n| --- | --- |\n| A | B |\n\n~~~js\nlet n = 2;\n~~~\n" + string.Concat(Enumerable.Repeat("Sunset\n\n", 30)));
		File.WriteAllText(Local("tail.md"), "Welcome\n====\n" + string.Concat(Enumerable.Repeat("Hello\n\n", 25)) + "End\n---\nEnd content\n");
		File.WriteAllText(Local("readings.csv"), "Place,Value,Note\nBay,26,\"wind, low\"\nPier,18,\"two\nlines\"\n");
		var owner = new Window { ShowInTaskbar = false, Width = 540, Height = 320 };
		owner.Show();
		var settings = new AppSettings
		{
			PreviewTool = PreviewProvider.BuiltIn, DefaultColor = "#1A3548", DefaultBackground = BackgroundEffect.Acrylic,
			DefaultOpacity = 0.55, DefaultBorder = true, StaffInTitleBar = true, CornerRadius = 14,
		};
		var controller = new PreviewController();
		FilePreviewWindow window = null!;
		T Get<T>(string name) => (T)window.FindName(name);
		void Click(string name) => Get<Button>(name).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		async Task Until(Func<bool> ready, string tag)
		{
			var watch = Stopwatch.StartNew();
			while (!ready() && watch.ElapsedMilliseconds < 6000)
			{
				await Task.Delay(35);
			}
			if (!ready())
			{
				File.AppendAllText(report, $"{tag} {Get<TextBlock>("Message").Text} {Get<TextBlock>("Status").Text}\n");
			}
			Check(ready(), tag);
			await Task.Delay(80);
		}

		async Task Open(string path)
		{
			controller.Close();
			owner.Activate();
			var item = FenceItem.Create(new FileInfo(path));
			var source = PreviewSource.Create(owner, [item], [item], item, _ => true, _ => { });
			Check(controller.Start(settings, source), "format preview");
			window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
			await Until(() => window.IsLoaded && Get<Button>("Launch").IsEnabled, "loaded");
		}

		void Snapshot(string name)
		{
			window.UpdateLayout();
			var bitmap = new RenderTargetBitmap((int)window.ActualWidth, (int)window.ActualHeight, 96, 96, PixelFormats.Pbgra32);
			bitmap.Render(window);
			var encoder = new PngBitmapEncoder();
			encoder.Frames.Add(BitmapFrame.Create(bitmap));
			using var file = File.Create(Local(name + ".png"));
			encoder.Save(file);
		}

		async Task Thumbnails(int count)
		{
			var list = Get<ListBox>("Sections");
			await Until(() => list.Items.Count == count && Enumerable.Range(0, count).All(i =>
					list.ItemContainerGenerator.ContainerFromIndex(i) is ListBoxItem box && ItemOps.FindDescendant<Image>(box)?.Source != null), "thumbnail pixels");
		}

		await Open(Local("guide.md"));
		var sections = Get<ListBox>("Sections");
		Check(sections.Items.Count == 3 && sections.IsVisible, "Markdown outline");
		Click("ToggleSide");
		Check(!sections.IsVisible, "hide contents");
		Click("ToggleSide");
		Check(sections.IsVisible, "show contents");
		sections.SelectedIndex = 2;
		await Until(() => Get<ScrollViewer>("Reader").VerticalOffset > 200, "heading jump");
		Snapshot("outline");
		Click("SourceMode");
		Check(Get<TextBlock>("Body").Text.StartsWith("# Coastal journal") && !sections.IsVisible, "Markdown source");
		Click("Formatted");
		Check(sections.IsVisible && Get<StackPanel>("Article").IsVisible, "Markdown reading");
		await Open(Local("tail.md"));
		sections = Get<ListBox>("Sections");
		Check(sections.Items.Count == 2, "setext headings");
		sections.SelectedIndex = 1;
		await Until(() => Get<ScrollViewer>("Reader").VerticalOffset > 200, "jump to end");
		Check(sections.SelectedIndex == 1, "keep last heading selected");
#if PARTITA_LIQUID_GLASS
		settings.DefaultEffect = BackgroundEffect.LiquidGlass;
		settings.GlassMaterial = settings.GlassMaterial with { Radius = 4, Tint = 45, LightHue = 80 };
		controller.RefreshAppearance();
		Check(Get<Border>("Frame").CornerRadius.TopLeft == 4, "glass material radius");
		Snapshot("glass");
		settings.DefaultEffect = BackgroundEffect.Acrylic;
#endif
		settings.DefaultOpacity = 0.82;
		settings.DefaultColor = "#E4F0ED";
		settings.DefaultBorder = false;
		settings.CornerRadius = 0;
		settings.DesktopFontSize = 16;
		controller.RefreshAppearance();
		Check(Get<Border>("Frame").CornerRadius.TopLeft == 0 && Get<TextBlock>("Body").FontSize >= 18, "appearance");
		Check(SystemParameters.HighContrast || window.Resources["Ink"] is SolidColorBrush ink && ink.Color.R < 100, "dark text");
		const string py = "# comment\ndef add(value):\n    return value + 42\n";
		File.WriteAllText(Local("colors.py"), py);
		await Open(Local("colors.py"));
		var body = Get<TextBlock>("Body");
		var code = string.Concat(body.Inlines.OfType<System.Windows.Documents.Run>().Select(run => run.Text));
		Check(code.ReplaceLineEndings("\n") == py && body.Inlines.Count > 4, "highlight and preserve code");
		await Open(Local("readings.csv"));
		Check(Get<DataGrid>("Table") is { Items.Count: 3, Columns.Count: 3 } csv && ((string[])csv.Items[1])[2] == "wind, low", "quoted CSV");
		Click("SourceMode");
		Check(Get<TextBlock>("Body").Text.Contains("wind, low"), "CSV source");
		await Open(Local("two.pdf"));
		await Thumbnails(2);
		Get<ListBox>("Sections").SelectedIndex = 1;
		await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 2"), "PDF thumbnail navigation");
		settings.DesktopFontSize = 12;
		settings.CornerRadius = 12;
		await Open(Local("deck.pptx"));
		await Thumbnails(2);
		Get<ListBox>("Sections").SelectedIndex = 1;
		await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 2"), "slide navigation");
		await Open(Local("doc.docx"));
		Check(Get<ListBox>("Sections").Items.Count == 1 && Get<StackPanel>("Article").Children.OfType<Image>().Any(), "Word inline image");
		await Open(Local("sheet.xlsx"));
		Check(Get<DataGrid>("Table").Columns.Count == 3 && Get<ListBox>("Sections").Items.Count == 1, "spreadsheet");
		await Open(Local("names.zip"));
		Check(Get<ListBox>("Entries").Items.Count == 2, "archive table");
		Click("SortSize");
		var entries = Get<ListBox>("Entries");
		string? largest = entries.Items[0].ToString();
		Click("SortSize");
		Check(entries.Items[1].ToString() == largest, "archive size sorting");
		if (Environment.GetEnvironmentVariable("PARTITA_PREVIEW_SAMPLES") is string samples)
		{
			foreach (string extension in new[] { "md", "pptx", "pdf", "xlsx", "docx", "csv", "py", "jpg", "zip", "ods", "odp", "odt" })
			{
				var directory = extension is "ods" or "odp" or "odt" ? Directory.EnumerateDirectories(samples, "B*").Single() : samples;
				string sample = Directory.EnumerateFiles(directory, "*." + extension).Single();
				bool dark = extension is "pptx" or "jpg" or "py" or "zip";
				settings.DefaultColor = dark ? "#1C394C" : "#E5F0ED";
				settings.DefaultOpacity = dark ? 0.5 : 0.85;
				settings.DefaultBorder = dark;
				settings.DefaultBackground = dark ? BackgroundEffect.Acrylic : BackgroundEffect.Blur;
				await Open(sample);
				var nav = Get<ListBox>("Sections");
				if (extension is "pdf" or "pptx" or "odp")
				{
					await Thumbnails(3);
					nav.SelectedIndex = 1;
					await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 3"), extension);
				}
				if (extension is "xlsx" or "ods")
				{
					Check(nav.Items.Count == 2, "sheet list");
					nav.SelectedIndex = 1;
					await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 2"), "sheet switch");
					nav.SelectedIndex = 0;
					await Until(() => Get<TextBlock>("PageLabel").Text.Contains("1 / 2"), "sheet reset");
				}
				if (extension is "docx" or "odt")
				{
					Check(nav.Items.Count >= 2 && Get<StackPanel>("Article").Children.OfType<Image>().Any(), "document headings and pictures");
				}
				Snapshot("sample-" + extension);
				if (extension == "pptx")
				{
					window.Width = 405;
					window.Height = 460;
					await Task.Delay(200);
					Snapshot("narrow");
				}
			}
		}
		controller.Close();
		owner.Close();
	}
}
