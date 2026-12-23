using System.Diagnostics;
using System.Runtime.InteropServices;
using MyDesktop.Native;
using MyDesktop.Views;

namespace MyDesktop.Services;

/// <summary>
/// 渲染线程独占。玻璃分区重叠时从下到上安排绘制，让上层取到下层本轮的画面，并判断下层是否重画过。
/// 没有重叠时保持原有顺序，不建立索引。
/// </summary>
internal sealed class GlassStackPlan
{
	// 只因下层变化而重画上层的最短间隔（毫秒）。高刷新率或不限帧率时，下层动画不会让上层同样满速重画。
	internal const double FollowInterval = 15;
	// 界面线程跟不上下层移动或展开时，前景最多沿用这么久（毫秒）。
	const int KeepForeground = 400;

	readonly Dictionary<GlassBackdrop, GlassLayers> _layers = [];
	readonly Dictionary<GlassBackdrop, GlassLayers> _links = [];
	readonly Dictionary<nint, GlassBackdrop> _fences = [];
	readonly Dictionary<nint, nint[]> _tabs = [];
	readonly HashSet<GlassBackdrop> _placed = [];
	readonly List<GlassBackdrop> _order = [];
	readonly List<GlassLower> _lowers = [];
	readonly List<GlassPatch> _patches = [];
	readonly Dictionary<GlassBackdrop, (GlassOverlay Overlay, long Time)> _foregrounds = [];

	public bool Stacked => _links.Count != 0;

	public GlassLayers? Layers(GlassBackdrop window) => _layers.GetValueOrDefault(window);

	public List<GlassBackdrop> Arrange(Dictionary<GlassBackdrop, GlassFrame> frames, GlassDisplaySet feed,
			Dictionary<GlassBackdrop, (GlassDevice.Surface Surface, GlassFrame Frame)> surfaces)
	{
		_layers.Clear();
		_links.Clear();
		_fences.Clear();
		_tabs.Clear();
		_order.Clear();
		foreach (var (window, frame) in frames)
		{
			_order.Add(window);
			if (frame.Fence == 0)
			{
				continue;
			}
			var layers = feed.Layers(frame.Fence, window.Layers);
			if (layers != null)
			{
				_layers.Add(window, layers);
			}
			// 等待新取景帧时暂时没有名单。按正在显示的名单排序，先画下层，再决定上层能否保留原画面。
			if ((layers ?? surfaces.GetValueOrDefault(window).Frame.Layers) is { } links)
			{
				_links.Add(window, links);
			}
		}
		if (_links.Count == 0)
		{
			_foregrounds.Clear();
			return _order;
		}
		foreach (var (window, frame) in frames)
		{
			if (frame.Fence != 0)
			{
				_fences[frame.Fence] = window;
				if (frame.TabWindows is { } tabs)
				{
					_tabs[frame.Fence] = tabs;
				}
			}
		}
		_order.Clear();
		_placed.Clear();
		foreach (var window in frames.Keys)
		{
			Place(window);
		}
		return _order;
	}

	// 各屏分别核对层级，调整层级途中结果可能不一致。每个分区只安排一次，不会循环。
	void Place(GlassBackdrop window)
	{
		if (!_placed.Add(window))
		{
			return;
		}
		if (_links.TryGetValue(window, out var links))
		{
			bool stale = !_layers.ContainsKey(window);
			foreach (var slice in links.Slices)
			{
				if (_fences.TryGetValue(slice.Window, out var lower) && !(stale && Below(lower, links.Fence)))
				{
					Place(lower);
				}
			}
		}
		_order.Add(window);
	}

	// 刚调换层级时，原来的上层还留着旧名单，会和新的上层互相列为下层。以新名单为准，
	// 否则新的上层可能先画，把另一个分区里还带着它自己的旧画面叠进来，出现重影。
	bool Below(GlassBackdrop upper, nint fence)
	{
		if (_layers.TryGetValue(upper, out var layers))
		{
			foreach (var slice in layers.Slices)
			{
				if (slice.Window == fence)
				{
					return true;
				}
			}
		}
		return false;
	}

	// 下层已呈现的画面必须与名单里的位置一致。刚移动、还没重画的下层不叠加，免得画到别处。
	bool Find(in GlassSlice slice, Dictionary<GlassBackdrop, (GlassDevice.Surface Surface, GlassFrame Frame)> surfaces,
			out GlassBackdrop window, out (GlassDevice.Surface Surface, GlassFrame Frame) shown)
	{
		shown = default;
		return _fences.TryGetValue(slice.Window, out window!) && !window.Closed && surfaces.TryGetValue(window, out shown)
				&& shown.Frame.Bounds.Equals(slice.Bounds);
	}

	/// <summary>
	/// 名单内各层画面的合并版本。任何一层重画、改变整体透明度或失效都会得到不同的值。没有下层时为 0。
	/// </summary>
	public long Version(GlassLayers? layers, Dictionary<GlassBackdrop, (GlassDevice.Surface Surface, GlassFrame Frame)> surfaces)
	{
		if (layers == null)
		{
			return 0;
		}
		long version = 1;
		foreach (var slice in layers.Slices)
		{
			long part = Find(slice, surfaces, out var window, out var shown) ? shown.Surface.Version << 8 | window.Alpha : 0;
			version = unchecked(version * 1099511628211 ^ part);
		}
		return version;
	}

	public ReadOnlySpan<GlassLower> Lowers(GlassLayers? layers, Dictionary<GlassBackdrop, (GlassDevice.Surface Surface, GlassFrame Frame)> surfaces)
	{
		_lowers.Clear();
		if (layers != null)
		{
			for (int i = 0; i < layers.Slices.Length; i++)
			{
				if (Find(layers.Slices[i], surfaces, out var window, out var shown) && window.Alpha != 0)
				{
					_lowers.Add(new(shown.Surface.Shown, shown.Frame, layers.Slices[i].Area, window.Alpha / 255f, i));
				}
			}
		}
		return CollectionsMarshal.AsSpan(_lowers);
	}

	public void Forget(GlassBackdrop window) => _foregrounds.Remove(window);

	/// <summary>
	/// 取与当前名单对应的下层前景。下层移动、展开或取景重新开始时名单会换新，界面线程要过一会儿才能重画，
	/// 期间按每块的位移沿用原来的图标和文字，免得它们闪一下。上下两层切换标签时同样沿用，直到新标签画好。
	/// 撤销取景后来源不同，旧前景不会再用。
	/// </summary>
	public GlassOverlay? Foreground(GlassBackdrop window, GlassOverlay? requested, GlassLayers? layers, GlassOverlay? shown)
	{
		if (layers == null)
		{
			return null;
		}
		if (requested != null)
		{
			_foregrounds[window] = (requested, Environment.TickCount64);
		}
		else if (_foregrounds.TryGetValue(window, out var recent) && Environment.TickCount64 - recent.Time <= KeepForeground)
		{
			requested = recent.Overlay;
		}
		else
		{
			_foregrounds.Remove(window);
			return null;
		}
		if (ReferenceEquals(requested.Layers, layers))
		{
			return requested;
		}
		if (shown != null && ReferenceEquals(shown.Target, layers) && ReferenceEquals(shown.Layers, requested.Layers) && ReferenceEquals(shown.Image, requested.Image))
		{
			return shown;
		}
		var before = requested.Layers;
		if (!ReferenceEquals(before.Source, layers.Source) || before.Fence != layers.Fence && !Grouped(layers.Fence, before.Fence))
		{
			return null;
		}
		if (before.Slices.AsSpan().SequenceEqual(layers.Slices))
		{
			return requested with { Target = layers };
		}
		_patches.Clear();
		for (int i = 0; i < layers.Slices.Length; i++)
		{
			var slice = layers.Slices[i];
			nint origin = Origin(slice.Window, before.Slices);
			foreach (var patch in requested.Patches)
			{
				var old = before.Slices[patch.Slice];
				if (old.Window != origin)
				{
					continue;
				}
				int x = Shift(old.Bounds.Left, old.Bounds.Right, slice.Bounds.Left, slice.Bounds.Right);
				int y = Shift(old.Bounds.Top, old.Bounds.Bottom, slice.Bounds.Top, slice.Bounds.Bottom);
				var area = patch.Area.Offset(x, y).Intersect(slice.Area);
				if (area.Width > 0 && area.Height > 0)
				{
					_patches.Add(new(i, area, patch.X + x, patch.Y + y));
				}
			}
		}
		return _patches.Count == 0 ? null : requested with { Target = layers, Patches = _patches.ToArray() };
	}

	bool Grouped(nint window, nint other) => _tabs.TryGetValue(window, out var tabs) && Array.IndexOf(tabs, other) >= 0;

	// 下层切换标签后句柄变了，位置和大小不变。旧前景里没有新标签时，取同组原来那个标签的。
	nint Origin(nint window, GlassSlice[] slices)
	{
		nint found = window;
		foreach (var slice in slices)
		{
			if (slice.Window == window)
			{
				return window;
			}
			if (Grouped(window, slice.Window))
			{
				found = slice.Window;
			}
		}
		return found;
	}

	/// <summary>
	/// 给每个下层分区在前景图里各排一格，互不遮挡，这样中间一层移开时，更下层的图标和文字已经在图里。
	/// 同一分区被切成几块时保持相对位置。只有一个分区时图的范围就是它在屏幕上的范围。
	/// </summary>
	public static (RECT Area, GlassPatch[] Patches) Pack(GlassSlice[] slices)
	{
		// 格子之间留出空隙，缩小后采样不会混进相邻的格子。
		const int Gap = 4;
		var cells = new List<(nint Window, RECT Box)>();
		foreach (var slice in slices)
		{
			int at = cells.FindIndex(c => c.Window == slice.Window);
			var (a, b) = (slice.Area, at < 0 ? slice.Area : cells[at].Box);
			var box = new RECT(Math.Min(a.Left, b.Left), Math.Min(a.Top, b.Top), Math.Max(a.Right, b.Right), Math.Max(a.Bottom, b.Bottom));
			if (at < 0)
			{
				cells.Add((slice.Window, box));
			}
			else
			{
				cells[at] = (slice.Window, box);
			}
		}
		// 竖排或横排，取面积小的。
		int gaps = Gap * (cells.Count - 1);
		int wide = cells.Max(c => c.Box.Width), tall = cells.Max(c => c.Box.Height);
		int across = cells.Sum(c => c.Box.Width) + gaps, down = cells.Sum(c => c.Box.Height) + gaps;
		bool column = (long)wide * down <= (long)across * tall;
		int left = cells[0].Box.Left, top = cells[0].Box.Top;
		var area = column ? new RECT(left, top, left + wide, top + down) : new RECT(left, top, left + across, top + tall);
		var patches = new GlassPatch[slices.Length];
		foreach (var (window, box) in cells)
		{
			for (int i = 0; i < slices.Length; i++)
			{
				if (slices[i].Window == window)
				{
					patches[i] = new(i, slices[i].Area, box.Left - left, box.Top - top);
				}
			}
			(left, top) = column ? (left, top + box.Height + Gap) : (left + box.Width + Gap, top);
		}
		return (area, patches);
	}

	// 展开收起和拖动边框时有一条边不动，内容留在原位。两条边都变了才是移动。
	static int Shift(int start, int end, int nextStart, int nextEnd) => start == nextStart || end == nextEnd ? 0 : nextStart - start;

	/// <summary>
	/// 两份名单只差下层的位置。这时前景内容不变，界面线程可以按原来的节奏重画，不必每移动一次就画一遍。
	/// </summary>
	public static bool Moved(GlassLayers before, GlassLayers after)
	{
		if (!ReferenceEquals(before.Source, after.Source) || before.Fence != after.Fence || before.Slices.Length != after.Slices.Length)
		{
			return false;
		}
		for (int i = 0; i < before.Slices.Length; i++)
		{
			var a = before.Slices[i];
			var b = after.Slices[i];
			if (a.Window != b.Window || !a.Area.Offset(b.Bounds.Left - a.Bounds.Left, b.Bounds.Top - a.Bounds.Top).Equals(b.Area)
					|| a.Bounds.Width != b.Bounds.Width || a.Bounds.Height != b.Bounds.Height)
			{
				return false;
			}
		}
		return true;
	}

	/// <summary>
	/// 上层自身没有变化、只是下层重画过时，距上次呈现不足 <see cref="FollowInterval"/> 就等一等。返回还需等待的毫秒数，0 表示现在就画。
	/// </summary>
	public static int Wait(long presentedAt, in GlassFrame shown, in GlassFrame next)
	{
		if (next.Layers == null || shown.Below == next.Below || shown with { Below = next.Below } != next)
		{
			return 0;
		}
		double elapsed = Stopwatch.GetElapsedTime(presentedAt).TotalMilliseconds;
		return elapsed >= FollowInterval ? 0 : (int)Math.Ceiling(FollowInterval - elapsed);
	}
}
