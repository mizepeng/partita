using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 只改测试线程自己的按键状态表，模拟按住修饰键，不向系统发送按键。
	static string TextOf(RichTextBox box) => new TextRange(box.Document.ContentStart, box.Document.ContentEnd).Text;

	static bool HasPicture(RichTextBox box) => box.Document.Blocks.OfType<BlockUIContainer>().Any(block => block.Child is Image);

	// 连续阅读的每页是 Border 里叠着页面图像和选区层。
	static Image PageImage(Border sheet) => ((Grid)sheet.Child).Children.OfType<Image>().Single();

	static void HoldModifiers(ModifierKeys keys)
	{
		var state = new byte[256];
		if ((keys & ModifierKeys.Control) != 0)
		{
			state[0x11] = state[0xA2] = 0x80;
		}
		if ((keys & ModifierKeys.Shift) != 0)
		{
			state[0x10] = state[0xA0] = 0x80;
		}
		if ((keys & ModifierKeys.Alt) != 0)
		{
			state[0x12] = state[0xA4] = 0x80;
		}
		if (!SetKeyboardState(state))
		{
			throw new Win32Exception(Marshal.GetLastWin32Error());
		}
	}

	// 页面都是竖版，放大后既能上下滚动，也能左右滚动。第 i 页中间填 (i % 7) / 7 的灰度，用来核对每个位置显示的是哪一页。
	static void PagedPdf(string name, int pages)
	{
		using var file = File.Create(Local(name));
		void Add(string s) => file.Write(Encoding.ASCII.GetBytes(s + "\n"));
		Add("%PDF-1.4");
		List<long> offsets = [];
		void Obj(string content)
		{
			offsets.Add(file.Position);
			Add($"{offsets.Count} 0 obj\n{content}\nendobj");
		}
		Obj("<< /Type /Catalog /Pages 2 0 R >>");
		Obj($"<< /Type /Pages /Count {pages} /Kids [{string.Join(' ', Enumerable.Range(3, pages).Select(i => $"{i} 0 R"))}] >>");
		for (int i = 0; i < pages; i++)
		{
			Obj($"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 340] /Contents {3 + pages + i} 0 R /Resources << >> >>");
		}
		for (int i = 0; i < pages; i++)
		{
			string paint = $"{i % 7 / 7.0:0.000} g 20 20 200 300 re f";
			Obj($"<< /Length {paint.Length} >>\nstream\n{paint}\nendstream");
		}
		var position = file.Position;
		Add($"xref\n0 {offsets.Count + 1}\n0000000000 65535 f ");
		foreach (long offset in offsets)
		{
			Add($"{offset:D10} 00000 n ");
		}
		Add($"trailer\n<< /Root 1 0 R /Size {offsets.Count + 1} >>\nstartxref\n{position}\n%%EOF");
	}

	static void PagedDeck(string name, params string[] colors)
	{
		string ids = string.Concat(colors.Select((_, i) => $"<sldId r:id='s{i + 1}'/>"));
		string links = string.Concat(colors.Select((_, i) => $"<Relationship Id='s{i + 1}' Target='slides/slide{i + 1}.xml'/>"));
		var parts = new List<(string, string)>
		{
			("ppt/presentation.xml", $"<doc xmlns:r='urn:r'>{ids}</doc>"),
			("ppt/_rels/presentation.xml.rels", $"<rels>{links}</rels>"),
		};
		for (int i = 0; i < colors.Length; i++)
		{
			parts.Add(($"ppt/slides/slide{i + 1}.xml", $"""
					<slide><cSld><bg><solidFill><srgbClr val="{colors[i]}"/></solidFill></bg><spTree><sp><p><t>slide {i + 1}</t></p></sp></spTree></cSld></slide>
					"""));
		}
		Archive(name, [.. parts]);
	}

	// 虚构的多层目录：子目录、空文件夹、超过 200 项的大目录、读取前被删除和拒绝列出的文件夹。
	static string FolderTree()
	{
		string root = Local("层级 · 测试");
		Directory.CreateDirectory(Path.Combine(root, "01 子目录", "深层"));
		File.WriteAllText(Path.Combine(root, "01 子目录", "深层", "底.txt"), "bottom");
		File.WriteAllText(Path.Combine(root, "01 子目录", "说明.txt"), "hello");
		File.WriteAllBytes(Path.Combine(root, "01 子目录", "大一些.bin"), new byte[4096]);
		Directory.CreateDirectory(Path.Combine(root, "02 空文件夹"));
		string big = Path.Combine(root, "03 大目录");
		for (int i = 0; i < 60; i++)
		{
			Directory.CreateDirectory(Path.Combine(big, $"子 {i:D3}"));
		}
		for (int i = 0; i < 150; i++)
		{
			File.WriteAllBytes(Path.Combine(big, $"文件 {i:D3}.txt"), new byte[i * 7 + 1]);
		}
		Directory.CreateDirectory(Path.Combine(root, "04 将删除"));
		Directory.CreateDirectory(Path.Combine(root, "05 受限"));
		File.WriteAllBytes(Path.Combine(root, "a.txt"), new byte[10]);
		File.WriteAllBytes(Path.Combine(root, "b.bin"), new byte[2000]);
		return root;
	}

	static async Task ScrollFolderTest(string report)
	{
		PagedPdf("four.pdf", 4);
		PagedDeck("five.pptx", "224466", "663322", "336644", "446622", "662244");
		string tree = FolderTree();
		File.WriteAllText(Local("next to tree.txt"), "neighbour");
		var owner = new Window { ShowInTaskbar = false, Width = 540, Height = 320 };
		owner.Show();
		var settings = new AppSettings { PreviewTool = PreviewProvider.BuiltIn };
		var controller = new PreviewController();
		FilePreviewWindow window = null!;
		// 文件夹视图里打开的文件只记下路径，不启动外部程序。
		string? opened = null;
		T Get<T>(string name) => (T)window.FindName(name);
		async Task Until(Func<bool> ready, string tag)
		{
			var watch = Stopwatch.StartNew();
			while (!ready() && watch.ElapsedMilliseconds < 6000)
			{
				await Task.Delay(30);
			}
			if (!ready())
			{
				File.AppendAllText(report, $"{tag} title={Get<TextBlock>("FileTitle").Text} page={Get<TextBlock>("PageLabel").Text} status={Get<TextBlock>("Status").Text}\n");
			}
			Check(ready(), tag);
			window.UpdateLayout();
		}
		async Task Open(FileSystemInfo[] items, int index = 0)
		{
			controller.Close();
			owner.Activate();
			var list = items.Select(FenceItem.Create).ToArray();
			var source = PreviewSource.Create(owner, list, [list[index]], list[index], _ => true, _ => { })! with { OpenFile = path => opened = path };
			Check(controller.Start(settings, source), "open " + items[index].Name);
			window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
			await Until(() => window.IsLoaded && Get<Button>("Launch").IsEnabled, "loaded " + items[index].Name);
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
		bool Press(Key key, ModifierKeys modifiers = ModifierKeys.None)
		{
			HoldModifiers(modifiers);
			var args = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(window), Environment.TickCount, key)
			{
				RoutedEvent = Keyboard.PreviewKeyDownEvent,
			};
			window.RaiseEvent(args);
			HoldModifiers(ModifierKeys.None);
			return args.Handled;
		}
		// 滚轮消息的时间戳由测试给出，可以确定地模拟连续滚动、触摸板惯性和停顿。
		int clock = Environment.TickCount;
		void Wheel(int delta, int gap, ModifierKeys modifiers = ModifierKeys.None)
		{
			HoldModifiers(modifiers);
			clock += gap;
			var args = new MouseWheelEventArgs(Mouse.PrimaryDevice, clock, delta) { RoutedEvent = Mouse.PreviewMouseWheelEvent };
			Get<Image>("Picture").RaiseEvent(args);
			HoldModifiers(ModifierKeys.None);
			Check(args.Handled, "wheel handled");
			window.UpdateLayout();
		}

		// PDF：各页连成一列，滚轮直接连续滚动，不按页节流。目录跟随当前页，点目录、翻页按钮和按键跳到那一页的顶端。
		await Open([new FileInfo(Local("four.pdf"))]);
		var canvas = Get<ScrollViewer>("CanvasArea");
		var sections = Get<ListBox>("Sections");
		var pageLabel = Get<TextBlock>("PageLabel");
		var scale = Get<TextBlock>("Scale");
		var sheets = Get<Canvas>("Sheets");
		async Task Page(int page, int total, string tag) =>
				await Until(() => pageLabel.Text.Contains($"{page} / {total}") && sections.SelectedIndex == (page - 1) % PreviewProtocol.LayoutSpan, tag);
		Border[] Shown()
		{
			window.UpdateLayout();
			return sheets.Children.OfType<Border>()
					.Where(b => b.TranslatePoint(new Point(), canvas).Y is var y && y < canvas.ViewportHeight && y + b.ActualHeight > 0).ToArray();
		}
		// 视口里的每一页都已经拿到像素。
		bool Painted() => Shown() is { Length: > 0 } shown && shown.All(b => PageImage(b).Source != null);
		// 按位置推算页码，取图中心像素核对灰度，确认每个位置显示的就是那一页。各页同样大小。
		bool RightPages(int start) => Shown().All(b =>
		{
			var image = (BitmapSource)PageImage(b).Source;
			int index = start + (int)Math.Round((Canvas.GetTop(b) - 8) / (b.ActualHeight + 12));
			var pixel = new byte[4];
			image.CopyPixels(new Int32Rect(image.PixelWidth / 2, image.PixelHeight / 2, 1, 1), pixel, 4, 0);
			return Math.Abs(pixel[0] - index % 7 / 7.0 * 255) <= 10;
		});
		// four.pdf 各页同样大小，相邻两页顶端相距一页高加页间距。
		double Stride() => sheets.Children.OfType<Border>().First().ActualHeight + 12;
		await Page(1, 4, "PDF first page");
		Check(sheets.IsVisible && !Get<Image>("Picture").IsVisible && sections.Items.Count == 4, "PDF pages form one column");
		Check(canvas.ScrollableHeight > canvas.ViewportHeight * 2 && canvas.ScrollableWidth < 1, "four pages scroll as one document");
		await Until(Painted, "PDF visible pages painted");
		Check(RightPages(0), "first pages show their own content");
		string fit = scale.Text;
		Wheel(-120, 1000);
		Check(canvas.VerticalOffset > 1 && sections.SelectedIndex == 0, "wheel scrolls within the first page");
		for (int i = 0; i < 400 && canvas.VerticalOffset < canvas.ScrollableHeight - 1; i++)
		{
			Wheel(-120, 16);
		}
		Check(canvas.VerticalOffset >= canvas.ScrollableHeight - 1 && scale.Text == fit, "fast continuous wheel runs through to the end");
		await Page(4, 4, "label and contents follow to the last page");
		await Until(Painted, "PDF last page painted");
		Check(RightPages(0), "last pages show their own content");
		Snapshot("pdf-continuous-end");
		for (int i = 0; i < 400 && !pageLabel.Text.Contains("3 / 4"); i++)
		{
			Wheel(120, 16);
		}
		await Page(3, 4, "scrolling up selects the page in view");
		sections.SelectedIndex = 1;
		await Page(2, 4, "contents jump to page 2");
		Check(Math.Abs(canvas.VerticalOffset - Stride()) < 1, "page 2 starts at the top");
		await Until(Painted, "PDF page 2 painted");
		Check(Press(Key.PageDown), "page down");
		await Page(3, 4, "page down goes to page 3");
		Check(Math.Abs(canvas.VerticalOffset - 2 * Stride()) < 1, "page 3 starts at the top");
		Check(Press(Key.PageUp), "page up");
		await Page(2, 4, "page up goes to page 2");
		Check(Press(Key.Down), "down key");
		window.UpdateLayout();
		Check(canvas.VerticalOffset > Stride() + 1 && sections.SelectedIndex == 1, "down key scrolls without turning");
		Check(Press(Key.End), "end key");
		await Page(4, 4, "end goes to the last page");
		Check(Press(Key.Home), "home key");
		await Page(1, 4, "home goes to the first page");
		Check(canvas.VerticalOffset < 1, "home scrolls to the top");
		Get<Button>("ForwardPage").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		await Page(2, 4, "next page button");
		Get<Button>("BackPage").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		await Page(1, 4, "previous page button");

		// Ctrl+滚轮按光标缩放整列，放大后按新尺寸重新渲染；滚轮上下滚动，Shift+滚轮左右滚动，适应回到原样。
		for (int i = 0; i < 6; i++)
		{
			Wheel(120, 400, ModifierKeys.Control);
		}
		Check(scale.Text != fit && canvas.ScrollableWidth > 10, "ctrl wheel zooms the whole column");
		double dpi = VisualTreeHelper.GetDpi(window).DpiScaleY;
		await Until(() => Painted() && Shown().All(b => ((BitmapSource)PageImage(b).Source).PixelHeight >= 0.8 * Math.Min(2048, b.ActualHeight * dpi)),
				"zoomed pages render sharper");
		string zoomed = scale.Text;
		canvas.ScrollToLeftEnd();
		window.UpdateLayout();
		double vertical = canvas.VerticalOffset;
		Wheel(-120, 400, ModifierKeys.Shift);
		Check(canvas.HorizontalOffset > 1 && Math.Abs(canvas.VerticalOffset - vertical) < 0.5 && scale.Text == zoomed, "shift wheel scrolls sideways");
		Wheel(-120, 400);
		Check(canvas.VerticalOffset > vertical + 1 && scale.Text == zoomed, "wheel scrolls the zoomed column");
		Snapshot("pdf-continuous-zoomed");
		int before = sections.SelectedIndex;
		Get<Button>("Fit").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		window.UpdateLayout();
		Check(scale.Text == fit && canvas.ScrollableWidth < 1 && sections.SelectedIndex == before, "fit keeps the current page");
		Check(Math.Abs(canvas.VerticalOffset - Math.Min(canvas.ScrollableHeight, before * Stride())) < 1, "fit puts the current page at the top");

		// 极长文档按分段连续排版，只给视口附近的页面保留控件；跨段时重新读取那一段。
		PagedPdf("long.pdf", 1200);
		await Open([new FileInfo(Local("long.pdf"))]);
		canvas = Get<ScrollViewer>("CanvasArea");
		sections = Get<ListBox>("Sections");
		pageLabel = Get<TextBlock>("PageLabel");
		sheets = Get<Canvas>("Sheets");
		await Page(1, 1200, "long PDF first page");
		Check(sections.Items.Count == PreviewProtocol.LayoutSpan && canvas.ScrollableHeight > 900 * canvas.ViewportHeight, "long PDF lays out one segment");
		canvas.ScrollToVerticalOffset(canvas.ScrollableHeight / 2);
		window.UpdateLayout();
		await Until(() => Painted() && sections.SelectedIndex > 400 && sections.SelectedIndex < 600, "middle of a long PDF");
		Check(sheets.Children.Count <= 5, "only pages near the viewport keep controls");
		Check(RightPages(0), "middle pages show their own content");
		Check(Press(Key.End), "long end");
		await Page(1200, 1200, "end crosses to the last segment");
		// 用最后一页实际的位置核对，按页高累乘会叠加分数缩放下的取整误差。
		double lastTop = sheets.Children.OfType<Border>().Max(Canvas.GetTop);
		File.AppendAllText(report, $"long end offset={canvas.VerticalOffset:0.##} scrollable={canvas.ScrollableHeight:0.##} last top={lastTop:0.##}\n");
		Check(sections.Items.Count == 200 && Math.Abs(canvas.VerticalOffset - Math.Min(canvas.ScrollableHeight, lastTop - 8)) < 1, "last segment shows the top of its last page");
		await Until(Painted, "last segment painted");
		Check(RightPages(PreviewProtocol.LayoutSpan), "last segment pages show their own content");
		Check(Press(Key.Home), "long home");
		await Page(1, 1200, "home returns to the first segment");
		Check(sections.Items.Count == PreviewProtocol.LayoutSpan && canvas.VerticalOffset < 1, "first segment at the top");

		// PDF 文字层：text.pdf 由文件读取测试生成，三页 Helvetica 文字。
		await Open([new FileInfo(Local("text.pdf"))]);
		await PdfSelectionChecks(window, Get<ScrollViewer>("CanvasArea"), Get<Canvas>("Sheets"), Until, Press);

		// 幻灯片逐张显示：放得下时一格翻一张，连续滚动（含触摸板惯性）每 0.3 秒最多翻一张，停顿后立即可翻。
		await Open([new FileInfo(Local("five.pptx"))]);
		canvas = Get<ScrollViewer>("CanvasArea");
		sections = Get<ListBox>("Sections");
		pageLabel = Get<TextBlock>("PageLabel");
		scale = Get<TextBlock>("Scale");
		await Page(1, 5, "slides first");
		Check(canvas.ScrollableHeight < 1 && sections.Items.Count == 5 && !Get<Canvas>("Sheets").IsVisible, "slide fits");
		fit = scale.Text;
		Wheel(-120, 1000);
		Check(sections.SelectedIndex == 1, "wheel down turns to the next slide");
		for (int i = 0; i < 40; i++)
		{
			Wheel(-120, 12);
		}
		Check(sections.SelectedIndex == 1, "wheel burst while loading turns only one slide");
		await Page(2, 5, "slide 2");
		Wheel(-120, 400);
		Check(sections.SelectedIndex == 2, "pause then wheel turns again");
		await Page(3, 5, "slide 3");
		for (int i = 0; i < 5; i++)
		{
			Wheel(-40, 50);
		}
		Check(sections.SelectedIndex == 2 && scale.Text == fit, "inertia within the repeat interval neither turns nor zooms");
		Wheel(-40, 50);
		Wheel(-40, 50);
		Check(sections.SelectedIndex == 2, "continuous small deltas accumulate after the interval");
		Wheel(-40, 50);
		Check(sections.SelectedIndex == 3, "continuous scrolling turns again after the interval");
		await Page(4, 5, "slide 4");
		for (int i = 0; i < 3; i++)
		{
			Wheel(30, i == 0 ? 400 : 10);
		}
		Check(sections.SelectedIndex == 3, "small touchpad deltas accumulate before turning");
		Wheel(30, 10);
		Check(sections.SelectedIndex == 2, "accumulated touchpad delta turns back once");
		await Page(3, 5, "back to slide 3");
		Wheel(120, 400);
		await Page(2, 5, "back to slide 2");
		Wheel(120, 400);
		await Page(1, 5, "back to slide 1");
		Wheel(120, 400);
		Check(sections.SelectedIndex == 0, "no turn before the first slide");
		Get<Button>("Fit").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));

		// 幻灯片 Ctrl+滚轮按光标缩放且不翻页，缩放后滚轮上下滚动，Shift+滚轮左右滚动，滚到边再翻页。
		for (int i = 0; i < 6; i++)
		{
			Wheel(120, 400, ModifierKeys.Control);
		}
		Check(sections.SelectedIndex == 0 && scale.Text != fit, "ctrl wheel zooms without turning");
		Check(canvas.ScrollableHeight > 50 && canvas.ScrollableWidth > 10, "zoomed slide can scroll both ways");
		zoomed = scale.Text;
		canvas.ScrollToTop();
		canvas.ScrollToLeftEnd();
		window.UpdateLayout();
		Wheel(-120, 400);
		Check(canvas.VerticalOffset > 1 && sections.SelectedIndex == 0, "wheel scrolls the zoomed slide");
		vertical = canvas.VerticalOffset;
		Wheel(-120, 400, ModifierKeys.Shift);
		Check(canvas.HorizontalOffset > 1 && Math.Abs(canvas.VerticalOffset - vertical) < 0.5 && scale.Text == zoomed, "slide shift wheel scrolls sideways");
		Wheel(120, 400, ModifierKeys.Shift);
		Check(canvas.HorizontalOffset < 1, "slide shift wheel scrolls back");
		for (int i = 0; i < 400 && canvas.VerticalOffset < canvas.ScrollableHeight - 1; i++)
		{
			Wheel(-120, 16);
		}
		Check(canvas.VerticalOffset >= canvas.ScrollableHeight - 1 && sections.SelectedIndex == 0, "reach the slide bottom without turning");
		for (int i = 0; i < 15; i++)
		{
			Wheel(-120, 16);
		}
		Check(sections.SelectedIndex == 0, "continuous scrolling rests at the bottom first");
		Snapshot("wheel-zoomed-bottom");
		for (int i = 0; i < 5; i++)
		{
			Wheel(-120, 16);
		}
		Check(sections.SelectedIndex == 1, "continuous scrolling turns after resting at the bottom");
		// 翻到的新幻灯片回到「适应」，不沿用上一张的缩放。
		await Page(2, 5, "zoomed slide 2");
		Check(scale.Text == fit && canvas.ScrollableHeight < 1, "next slide resets to fit");
		Wheel(120, 400);
		Check(sections.SelectedIndex == 0, "wheel up at the edge turns back");
		await Page(1, 5, "slide 1 again");
		Check(scale.Text == fit && canvas.ScrollableHeight < 1, "turning back also resets to fit");
		Check(Press(Key.Down) && sections.SelectedIndex == 1, "down key at the edge turns the slide");
		await Page(2, 5, "key slide 2");
		Check(scale.Text == fit, "key turn resets to fit");
		for (int i = 0; i < 6; i++)
		{
			Wheel(120, 400, ModifierKeys.Control);
		}
		canvas.ScrollToTop();
		window.UpdateLayout();
		Check(Press(Key.Down), "down key inside the zoomed slide");
		window.UpdateLayout();
		Check(sections.SelectedIndex == 1 && canvas.VerticalOffset > 1, "down key scrolls inside the zoomed slide");
		canvas.ScrollToTop();
		window.UpdateLayout();
		Check(Press(Key.Up) && sections.SelectedIndex == 0, "up key at the top turns back");
		await Page(1, 5, "key slide 1");
		Check(scale.Text == fit && canvas.ScrollableHeight < 1, "up key turn resets to fit");
		Check(Press(Key.PageDown) && sections.SelectedIndex == 1, "page down still turns");
		await Page(2, 5, "page down");
		Check(scale.Text == fit, "page down resets to fit");
		Check(Press(Key.End), "slides end");
		await Page(5, 5, "end goes to the last slide");
		Get<Button>("Fit").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Wheel(-120, 400);
		Check(sections.SelectedIndex == 4 && scale.Text == fit, "no turn after the last slide");
		Wheel(120, 400);
		await Page(4, 5, "wheel previous slide");
		Snapshot("wheel-slides");

		// 单张图片沿用滚轮缩放和拖动平移。
		await Open([new FileInfo(Local("image-800.png"))]);
		canvas = Get<ScrollViewer>("CanvasArea");
		scale = Get<TextBlock>("Scale");
		var picture = Get<Image>("Picture");
		fit = scale.Text;
		Wheel(120, 1000);
		Wheel(120, 16);
		Check(scale.Text != fit && !Get<Border>("Pages").IsVisible, "image wheel still zooms");
		string larger = scale.Text;
		Wheel(-120, 16);
		Check(scale.Text != larger, "image wheel zooms out");
		Wheel(120, 16, ModifierKeys.Shift);
		Check(scale.Text == larger, "image shift wheel still zooms");
		// 左键按下、松开是直接路由事件，由沿途每个元素从 PreviewMouseDown、PreviewMouseUp 转出来，所以派发后者。
		var press = new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = Mouse.PreviewMouseDownEvent };
		picture.RaiseEvent(press);
		Check(canvas.Cursor == Cursors.Hand, "image pan starts");
		var release = new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = Mouse.PreviewMouseUpEvent };
		picture.RaiseEvent(release);
		Check(canvas.Cursor == null, "image pan ends");

		// 文件夹：双击和 Enter 进入，后退按钮、Backspace、Alt+← 和侧键返回并恢复选中项和滚动位置。
		await Open([new DirectoryInfo(tree), new FileInfo(Local("next to tree.txt"))]);
		var entries = Get<ListBox>("Entries");
		var title = Get<TextBlock>("FileTitle");
		var status = Get<TextBlock>("Status");
		var back = Get<Button>("FolderBack");
		var notice = Get<Grid>("Notice");
		string rootTitle = title.Text;
		FilePreviewWindow.Listing Row(string name) => entries.Items.Cast<FilePreviewWindow.Listing>().Single(e => e.Name == name);
		string[] Names() => entries.Items.Cast<FilePreviewWindow.Listing>().Select(e => e.Name).ToArray();
		void DoubleClick(string name)
		{
			var entry = Row(name);
			entries.ScrollIntoView(entry);
			entries.UpdateLayout();
			var row = (ListBoxItem)entries.ItemContainerGenerator.ContainerFromItem(entry);
			var inner = ItemOps.FindDescendant<TextBlock>(row)!;
			entries.SelectedItem = entry;
			var args = new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left)
			{
				RoutedEvent = Control.MouseDoubleClickEvent, Source = inner,
			};
			entries.RaiseEvent(args);
		}
		Check(entries.Items.Count == 7 && Names()[0] == "01 子目录" && !back.IsVisible, "folder root listing");
		Check(status.Text.Contains(L.FilePreviewCount(7)), "folder root count");
		Check(!Press(Key.Back) && title.Text == rootTitle, "backspace at the first folder does nothing");
		DoubleClick("01 子目录");
		await Until(() => title.Text == "01 子目录", "enter first level");
		Check(back.IsVisible && Equals(back.ToolTip, L.FilePreviewBack(rootTitle)), "back button for first level");
		Check(entries.Items.Count == 3 && Names()[0] == "深层" && status.Text.Contains(L.FilePreviewCount(3)), "first level listing");
		Snapshot("folder-first-level");
		Get<Button>("SortSize").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Check(Names().SequenceEqual(["深层", "大一些.bin", "说明.txt"]), "sort by size in a subfolder");
		entries.SelectedItem = Row("深层");
		Check(Press(Key.Enter), "enter key on a folder");
		await Until(() => title.Text == "深层", "enter second level");
		Check(entries.Items.Count == 1 && ((string)Get<Button>("SortSize").Content).Contains('↓'), "sorting carries into the subfolder");
		var up = new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.XButton1) { RoutedEvent = Mouse.PreviewMouseUpEvent };
		window.RaiseEvent(up);
		Check(up.Handled && title.Text == "01 子目录" && entries.SelectedItem == Row("深层"), "mouse back button restores the selection");
		Check(Press(Key.Left, ModifierKeys.Alt) && title.Text == rootTitle && !back.IsVisible, "alt+left returns to the first folder");
		Check(entries.SelectedItem == Row("01 子目录") && Names()[^2..].SequenceEqual(["b.bin", "a.txt"]), "root keeps the newer sort and selection");
		Get<Button>("SortName").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Check(Names()[^2..].SequenceEqual(["a.txt", "b.bin"]), "sort by name again");

		// 空文件夹显示提示，返回后列表恢复。
		DoubleClick("02 空文件夹");
		await Until(() => title.Text == "02 空文件夹", "enter empty folder");
		Check(notice.IsVisible && Get<TextBlock>("Message").Text == L.FilePreviewEmpty && !entries.IsVisible && back.IsVisible, "empty folder notice");
		Snapshot("folder-empty");
		Get<Button>("FolderBack").RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		Check(title.Text == rootTitle && entries.IsVisible && !notice.IsVisible && entries.SelectedItem == Row("02 空文件夹"), "back button leaves the empty folder");

		// 超过 200 项的大目录，进入深处的子文件夹后返回，恢复原滚动位置。
		DoubleClick("03 大目录");
		await Until(() => title.Text == "03 大目录", "enter big folder");
		Check(entries.Items.Count == 200 && status.Text.Contains(L.FilePreviewMessage(PreviewStatus.Partial)), "big folder shows the first 200 items");
		var scroller = ItemOps.FindDescendant<ScrollViewer>(entries)!;
		entries.SelectedItem = Row("子 045");
		entries.ScrollIntoView(Row("子 045"));
		entries.UpdateLayout();
		double offset = scroller.VerticalOffset;
		Check(offset > 5, "big folder scrolled down");
		Check(Press(Key.Enter), "enter a deep subfolder");
		await Until(() => title.Text == "子 045", "deep subfolder");
		Check(scroller.VerticalOffset < 1 || notice.IsVisible, "subfolder starts at the top");
		Check(Press(Key.Back), "backspace leaves the deep subfolder");
		entries.UpdateLayout();
		File.AppendAllText(report, $"folder restore offset={offset:F1} now={scroller.VerticalOffset:F1}\n");
		Check(title.Text == "03 大目录" && entries.SelectedItem == Row("子 045") && Math.Abs(scroller.VerticalOffset - offset) < 0.5, "restore selection and scroll position");
		Snapshot("folder-big-restored");
		Check(Press(Key.Back) && title.Text == rootTitle && !back.IsVisible, "back to the first folder");

		// 读取前被删除、拒绝列出的文件夹只提示原因，停在当前列表。
		Directory.Delete(Path.Combine(tree, "04 将删除"));
		DoubleClick("04 将删除");
		await Until(() => status.Text.Contains(L.FilePreviewCantOpen("04 将删除")), "deleted folder notice");
		Check(title.Text == rootTitle && !back.IsVisible && entries.IsVisible, "deleted folder keeps the listing");
		var restricted = new DirectoryInfo(Path.Combine(tree, "05 受限"));
		var security = restricted.GetAccessControl();
		var rule = new FileSystemAccessRule(WindowsIdentity.GetCurrent().User!, FileSystemRights.ListDirectory, AccessControlType.Deny);
		security.AddAccessRule(rule);
		restricted.SetAccessControl(security);
		try
		{
			DoubleClick("05 受限");
			await Until(() => status.Text.Contains(L.FilePreviewCantOpen("05 受限")), "restricted folder notice");
			Check(title.Text == rootTitle && !back.IsVisible && entries.IsVisible, "restricted folder keeps the listing");
			Snapshot("folder-restricted");
		}
		finally
		{
			// 先撤销拒绝规则再删除，不留下无法清理的测试目录。
			security.RemoveAccessRule(rule);
			restricted.SetAccessControl(security);
			restricted.Delete();
		}

		// 左右切换桌面条目时清空进入记录，切回来从最初的文件夹开始。
		DoubleClick("01 子目录");
		await Until(() => title.Text == "01 子目录", "enter before switching items");
		string counter = Get<TextBlock>("Counter").Text;
		Check(Press(Key.Right), "switch to the next item");
		await Until(() => TextOf(Get<RichTextBox>("Body")).Contains("neighbour"), "next item");
		Check(!back.IsVisible && Get<TextBlock>("Counter").Text != counter, "switching items clears the trail");
		Check(Press(Key.Left), "switch back to the folder");
		await Until(() => entries.IsVisible && title.Text == rootTitle, "folder again");
		Check(!back.IsVisible && entries.Items.Count == 5, "folder starts from the first level");

		// 文件：列出后被删除的停在列表并提示原因，其余交给默认程序打开并收起预览。
		File.Delete(Path.Combine(tree, "b.bin"));
		DoubleClick("b.bin");
		Check(opened == null && window.IsVisible && status.Text.Contains(L.FilePreviewCantOpen("b.bin")), "deleted file stays in the listing");
		entries.SelectedItem = Row("a.txt");
		Check(Press(Key.Enter), "enter key on a file");
		await Until(() => !Application.Current.Windows.OfType<FilePreviewWindow>().Any(), "enter closes the preview");
		Check(opened == Path.Combine(tree, "a.txt"), "enter opens the file");
		opened = null;
		await Open([new DirectoryInfo(tree)]);
		entries = Get<ListBox>("Entries");
		title = Get<TextBlock>("FileTitle");
		DoubleClick("01 子目录");
		await Until(() => title.Text == "01 子目录", "enter before opening a file");
		DoubleClick("说明.txt");
		await Until(() => !Application.Current.Windows.OfType<FilePreviewWindow>().Any(), "double-click closes the preview");
		Check(opened == Path.Combine(tree, "01 子目录", "说明.txt"), "double-click opens a file in a subfolder");

		// 阅读视图的文字可以选中：代码不折行、行号对齐，滚轮和窗口按键照常，Ctrl+A 全选，选区可以复制。不按 Ctrl+C，免得改动剪贴板。
		string wide = "var wide = \"" + new string('x', 400) + "\"; // 不折行";
		File.WriteAllText(Local("lines.cs"), string.Join("\n", Enumerable.Range(1, 60).Select(i => i == 30 ? wide : $"int line{i} = {i};")) + "\n");
		await Open([new FileInfo(Local("lines.cs"))]);
		var body = Get<RichTextBox>("Body");
		var reader = Get<ScrollViewer>("Reader");
		var numbers = Get<TextBlock>("LineNumbers");
		await Until(() => body.IsVisible && TextOf(body).Contains("line60"), "code text");
		window.UpdateLayout();
		File.AppendAllText(report, $"code width extent={reader.ExtentWidth:0.#} viewport={reader.ViewportWidth:0.#} body={body.ActualWidth:0.#} page={body.Document.PageWidth:0.#} bar={reader.HorizontalScrollBarVisibility} body height={body.ActualHeight:0.#} numbers={numbers.ActualHeight:0.#}\n");
		Check(body.IsReadOnly && reader.ScrollableWidth > 100, "code keeps long lines on one row");
		var breaks = ((Paragraph)body.Document.Blocks.FirstBlock).Inlines.OfType<LineBreak>().ToArray();
		double LineTop(TextPointer position) => body.TranslatePoint(position.GetCharacterRect(LogicalDirection.Forward).TopLeft, numbers).Y;
		double first = LineTop(body.Document.Blocks.FirstBlock.ContentStart);
		double fiftieth = LineTop(breaks[48].ElementEnd);
		File.AppendAllText(report, $"code rows first={first:0.##} fiftieth={fiftieth:0.##} line={numbers.LineHeight} numbers={numbers.ActualHeight:0.##}\n");
		Check(breaks.Length == 59 && first >= 0 && first < numbers.LineHeight && Math.Abs(fiftieth - first - 49 * numbers.LineHeight) < 1
				&& Math.Abs(numbers.ActualHeight - 60 * numbers.LineHeight) < 1, "line numbers stay aligned with the code");
		Snapshot("code-selectable");
		var under = body.InputHitTest(new Point(60, 40));
		var roll = new MouseWheelEventArgs(Mouse.PrimaryDevice, Environment.TickCount, -120) { RoutedEvent = Mouse.MouseWheelEvent };
		under?.RaiseEvent(roll);
		window.UpdateLayout();
		Check(under != null && reader.VerticalOffset > 1, "wheel over the text scrolls the reader");
		Check(body.GetPositionFromPoint(new Point(60, 40), true) != null, "the mouse can place a selection in the text");
		Check(Press(Key.A, ModifierKeys.Control) && body.Selection.Text.Contains("line1 ") && body.Selection.Text.Contains("line60"), "ctrl+A selects the whole text");
		Check(ApplicationCommands.Copy.CanExecute(null, body), "the selection can be copied");
		double scrolled = reader.VerticalOffset;
		Check(Press(Key.Down), "down key with the text focused");
		window.UpdateLayout();
		Check(reader.VerticalOffset > scrolled, "plain keys still scroll the reader");
		var menu = body.ContextMenu.Items.OfType<MenuItem>().ToArray();
		Check(menu.Length == 2 && (string)menu[0].Header == L.FilePreviewCopy && menu[0].Command == ApplicationCommands.Copy
				&& (string)menu[1].Header == L.SelectAll && menu[1].Command == ApplicationCommands.SelectAll, "text menu offers copy and select all");

		File.WriteAllText(Local("select.md"), "# 第一节\n\n正文第一段。\n\n| 列一 | 列二 |\n| --- | --- |\n| 甲 | 乙 |\n\n```\ncode line\n```\n\n> 引用\n\n## 第二节\n\n结尾。\n");
		await Open([new FileInfo(Local("select.md"))]);
		body = Get<RichTextBox>("Body");
		await Until(() => TextOf(body).Contains("结尾"), "markdown text");
		window.UpdateLayout();
		Check(Get<ListBox>("Sections").Items.Count == 2 && body.Document.Blocks.OfType<Table>().Count() == 1, "markdown builds headings and a table");
		Check(Press(Key.A, ModifierKeys.Control) && new[] { "第一节", "正文第一段", "列二", "乙", "code line", "引用", "第二节", "结尾" }.All(body.Selection.Text.Contains),
				"markdown selection spans every block");
		Snapshot("markdown-selected");
		var heading = body.Document.Blocks.FirstBlock.ContentStart.GetCharacterRect(LogicalDirection.Forward);
		Check(Math.Abs(body.TranslatePoint(heading.TopLeft, Get<Grid>("TextSurface")).X) < 0.5, "text starts flush with the reading column");
		File.AppendAllText(report, "wheel paging and folder navigation OK\n");
		controller.Close();
		owner.Close();
	}
}
