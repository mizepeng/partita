using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal sealed partial class FenceManager
{
	// 使用窗口顺序，避免同坐标的分区随框选顺序变换位置。隐藏标签跟随当前标签，不算独立一项。
	FenceWindow[] ArrangementSelection() => _fencesHidden ? [] : _windows.Where(w => _selectedFences.Contains(w) && w.CanArrangeZone && !IsHiddenTab(w)).ToArray();

	public bool HasArrangementSelection(FenceWindow source) => _selectedFences.Count >= 2 && _selectedFences.Contains(source);

	public ExtraMenuItem? ArrangementMenu(FenceWindow source)
	{
		if (!HasArrangementSelection(source) || ArrangementSelection() is not { Length: >= 2 } selected || !selected.Contains(source))
		{
			return null;
		}
		ExtraMenuItem Item(ZoneCommand command, string label) => new(label, () => Arrange(selected, command), Enabled: selected.Length >= ZoneArrangement.MinimumCount(command));
		return new(L.ArrangeZones, Children:
		[
			Item(ZoneCommand.Left, L.ZoneAlignLeft),
			Item(ZoneCommand.CenterX, L.ZoneCenterX),
			Item(ZoneCommand.Right, L.ZoneAlignRight),
			ExtraMenuItem.Separator,
			Item(ZoneCommand.Top, L.ZoneAlignTop),
			Item(ZoneCommand.CenterY, L.ZoneCenterY),
			Item(ZoneCommand.Bottom, L.ZoneAlignBottom),
			ExtraMenuItem.Separator,
			Item(ZoneCommand.DistributeX, L.ZoneDistributeX),
			Item(ZoneCommand.DistributeY, L.ZoneDistributeY),
		]);
	}

	void Arrange(FenceWindow[] selected, ZoneCommand command)
	{
		// 原生菜单打开时仍会处理窗口消息，执行前再核对选区、锁定和实际占位。
		if (!ArrangementSelection().SequenceEqual(selected))
		{
			MessageDialog.Show(L.ArrangeZones, L.ZoneSelectionChanged, L.Ok);
			return;
		}
		var zones = selected.Select(w => new ZoneArrangement.Zone(w.GetLayoutBounds(), w.Model.Locked)).ToArray();
		var first = zones[0].Bounds;
		var (work, _) = GetMonitorWorkArea(MonitorFromRect(ref first, MONITOR_DEFAULTTONEAREST));
		var obstacles = _windows.Where(w => !selected.Contains(w) && !IsHiddenTab(w)).Select(w => w.GetLayoutBounds()).ToArray();
		var error = ZoneArrangement.Plan(command, zones, work, obstacles, out var targets);
		string? message = error switch
		{
			ArrangementError.None => null,
			ArrangementError.Selection => L.ZoneSelectionChanged,
			ArrangementError.WorkArea => L.ZoneWorkArea,
			ArrangementError.Locked => L.ZoneLocked,
			ArrangementError.NoSpace => L.ZoneNoSpace,
			ArrangementError.Overlap => L.ZoneWouldOverlap,
		};
		if (message != null)
		{
			MessageDialog.Show(L.ArrangeZones, message, L.Ok);
			return;
		}

		for (int i = 0; i < selected.Length; i++)
		{
			int dx = targets[i].Left - zones[i].Bounds.Left;
			int dy = targets[i].Top - zones[i].Bounds.Top;
			if (dx != 0 || dy != 0)
			{
				selected[i].OffsetZone(dx, dy);
				SyncGroup(selected[i]);
			}
		}
		SaveSoon();
		OnFenceLayoutChanged();
	}
}
