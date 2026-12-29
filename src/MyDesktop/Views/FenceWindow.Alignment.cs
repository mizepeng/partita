using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class FenceWindow
{
	readonly ZoneSnap _snap = new();
	readonly List<GuideWindow> _guides = [];
	bool _guideFailed;

	public bool CanArrangeZone => IsVisible && !_autoHidden && !_preparingTab && !_allowClose && !_inSizeMove;

	// 批量排列按布局占位整体平移。卷起和临时展开的窗口都保留原来的展开尺寸、卷起方向与状态。
	public void OffsetZone(int dx, int dy)
	{
		_slideVersion++;
		Model.X += dx;
		Model.Y += dy;
		if (!Model.RolledUp)
		{
			Model.RollEdge = Model.RollDirection ?? AutoRollEdge(ExpandedRect);
		}
		Model.LayoutDpi = GetDpiForRect(ExpandedRect);
		ApplyBounds();
	}

	void AlignDrag(IntPtr lParam, int edge, (List<int> Widths, List<int> Heights) grid)
	{
		var system = Marshal.PtrToStructure<RECT>(lParam);
		var cursor = NativeMethods.GetCursorPos();
		int minWidth = (int)Math.Ceiling(MinWidth * ScaleFactor);
		int minHeight = (int)Math.Ceiling(MinHeight * ScaleFactor);
		var raw = ZoneSnap.Proposed(_dragRectStart, system, edge, cursor.X - _dragCursorStart.X, cursor.Y - _dragCursorStart.Y, minWidth, minHeight);
		var monitor = MonitorFromRect(ref raw, MONITOR_DEFAULTTONEAREST);
		var (work, scale) = GetMonitorWorkArea(monitor);
		bool pause = GetAsyncKeyState(VK_CONTROL) < 0 || _mergeTarget != null;
		var options = new ZoneSnap.Options(work, scale, pause ? 0 : Settings.SnapGap, Settings.SnapScreenMargin,
				Settings.SnapToEdges && !pause, Settings.ShowSnapGuides, Settings.SnapToGrid && !pause && !IsCollapsed);

		// 单个窗口拖过外边界时先算松手本来就要做的回收，鼠标在两屏交界处时仍允许跨屏。
		if (edge == 0 && options.Edges && _companions.Count == 0 && !Model.RolledUp && !ZoneArrangement.Inside(raw, work))
		{
			raw = FenceManager.PullIntoWorkArea(raw) ?? raw;
		}
		if (edge != 0 && options.Edges && !ZoneArrangement.Inside(raw, work) && MonitorFromPoint(cursor, MONITOR_DEFAULTTONULL) == monitor)
		{
			raw = ZoneSnap.LimitSizing(raw, edge, work, minWidth, minHeight);
		}
		var neighbors = new List<ZoneSnap.Neighbor>();
		foreach (var other in _manager.Windows)
		{
			if (other == this || _manager.IsHiddenTab(other) || _companions.Any(c => c.Window == other))
			{
				continue;
			}
			neighbors.Add(new(other.GetLayoutBounds(), other.IsVisible && !other._autoHidden));
		}
		neighbors.Sort(static (a, b) => (a.Bounds.Left, a.Bounds.Top, a.Bounds.Right, a.Bounds.Bottom)
				.CompareTo((b.Bounds.Left, b.Bounds.Top, b.Bounds.Right, b.Bounds.Bottom)));

		bool GroupFits(RECT rect)
		{
			foreach (var (window, _) in _companions)
			{
				var layout = window.GetLayoutBounds().Offset(rect.Left - _dragRectStart.Left, rect.Top - _dragRectStart.Top);
				var area = GetMonitorWorkArea(MonitorFromRect(ref layout, MONITOR_DEFAULTTONEAREST)).WorkArea;
				if (!ZoneArrangement.Inside(layout, area) || neighbors.Any(n => layout.IntersectsWith(n.Bounds)))
				{
					return false;
				}
			}
			return true;
		}

		var result = _snap.Resolve(_dragRectStart, raw, edge, minWidth, minHeight, options, neighbors, grid, Model.RolledUp, _companions.Count == 0 ? null : GroupFits);
		if (Model.RolledUp && result.Guides.Count > 0)
		{
			// 悬停展开时的窗口尺寸可能被工作区裁过，松手只按最终卷起条检查，避免显示将被避让改写的落点。
			var (expanded, direction) = RolledBoundsAfterDrag(result.Bounds);
			var strip = CollapsedRect(expanded, direction);
			if (neighbors.Any(n => n.Bounds.IntersectsWith(strip)) || (edge == 0 && FenceManager.PullIntoWorkArea(strip) != null))
			{
				_snap.Clear();
				result.Guides.Clear();
			}
		}
		Marshal.StructureToPtr(result.Bounds, lParam, false);
		_dragLastRect = result.Bounds;
		UpdateGuides(Settings.ShowSnapGuides && IsVisible ? result.Guides : [], scale);
	}

	// 横线和竖线分池复用，同一位图不会因横竖交替扩到整块屏幕。
	sealed class GuideWindow(bool horizontal) : IDisposable
	{
		readonly DrawFrameWindow _window = DrawFrameWindow.CreateGuide();
		ZoneSnap.Guide? _last;
		double _scale;

		public bool Horizontal => horizontal;
		public bool Used;

		public void Show(ZoneSnap.Guide line, double scale)
		{
			Used = true;
			if (line != _last || scale != _scale)
			{
				_window.ShowGuide(line, scale);
				_last = line;
				_scale = scale;
			}
		}

		public void Hide()
		{
			_window.Hide();
			_last = null;
		}

		public void Dispose() => _window.Dispose();
	}

	void UpdateGuides(List<ZoneSnap.Guide> lines, double scale)
	{
		if (_guideFailed)
		{
			return;
		}
		try
		{
			foreach (var guide in _guides)
			{
				guide.Used = false;
			}
			foreach (var line in lines)
			{
				var guide = _guides.FirstOrDefault(g => !g.Used && g.Horizontal == line.Horizontal);
				if (guide == null)
				{
					guide = new GuideWindow(line.Horizontal);
					_guides.Add(guide);
				}
				guide.Show(line, scale);
			}
			foreach (var guide in _guides)
			{
				if (!guide.Used)
				{
					guide.Hide();
				}
			}
		}
		catch (InvalidOperationException ex)
		{
			// 辅助线资源不足时不打断正在进行的系统拖动。
			Log.Warn("显示分区辅助线失败", ex);
			EndAlignment();
			_guideFailed = true;
		}
	}

	void EndAlignment()
	{
		_snap.Clear();
		foreach (var guide in _guides)
		{
			guide.Dispose();
		}
		_guides.Clear();
		_guideFailed = false;
	}
}
