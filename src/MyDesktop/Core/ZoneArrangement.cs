using MyDesktop.Native;

namespace MyDesktop.Core;

internal enum ZoneCommand
{
	Left,
	CenterX,
	Right,
	Top,
	CenterY,
	Bottom,
	DistributeX,
	DistributeY,
}

internal enum ArrangementError
{
	None,
	Selection,
	WorkArea,
	Locked,
	NoSpace,
	Overlap,
}

/// <summary>
/// 批量摆放只平移占位矩形。所有检查都通过后才把结果交给窗口，避免只改了一半。
/// </summary>
internal static class ZoneArrangement
{
	internal readonly record struct Zone(RECT Bounds, bool Locked);

	public static int MinimumCount(ZoneCommand command) => command is ZoneCommand.DistributeX or ZoneCommand.DistributeY ? 3 : 2;

	public static ArrangementError Plan(ZoneCommand command, Zone[] zones, RECT work, IReadOnlyList<RECT> obstacles, out RECT[] result)
	{
		result = [];
		if (zones.Length < MinimumCount(command))
		{
			return ArrangementError.Selection;
		}
		if (zones.Any(z => !Inside(z.Bounds, work)))
		{
			return ArrangementError.WorkArea;
		}

		bool horizontal = command is ZoneCommand.Left or ZoneCommand.CenterX or ZoneCommand.Right or ZoneCommand.DistributeX;
		int Start(int i) => horizontal ? zones[i].Bounds.Left : zones[i].Bounds.Top;
		int Length(int i) => horizontal ? zones[i].Bounds.Width : zones[i].Bounds.Height;
		int End(int i) => Start(i) + Length(i);

		var indices = Enumerable.Range(0, zones.Length).ToArray();
		int first = indices.Min(Start);
		int last = indices.Max(End);
		int[] positions = new int[zones.Length];
		if (command is ZoneCommand.DistributeX or ZoneCommand.DistributeY)
		{
			// 不能靠重排互相套住的首尾来腾位置。按累计比例取整，余数分散到各段，末项精确回到原位。
			var order = indices.OrderBy(Start).ThenBy(End).ToArray();
			int remaining = last - first - indices.Sum(Length);
			if (remaining < 0 || End(order[^1]) != last)
			{
				return ArrangementError.NoSpace;
			}
			int next = first;
			for (int n = 0; n < order.Length; n++)
			{
				int i = order[n];
				positions[i] = next + (int)Math.Round((double)remaining * n / (order.Length - 1));
				next += Length(i);
			}
		}
		else
		{
			// 有锁定项时用它的边或中心作基准。居中按剩余长度的一半计算，负坐标和奇数尺寸都只取整一次。
			int anchor = Array.FindIndex(zones, z => z.Locked);
			if (anchor >= 0)
			{
				first = Start(anchor);
				last = End(anchor);
			}
			foreach (int i in indices)
			{
				positions[i] = command switch
				{
					ZoneCommand.Left or ZoneCommand.Top => first,
					ZoneCommand.Right or ZoneCommand.Bottom => last - Length(i),
					ZoneCommand.CenterX or ZoneCommand.CenterY => first + (int)Math.Floor((last - first - Length(i)) / 2.0),
					ZoneCommand.DistributeX or ZoneCommand.DistributeY => throw new InvalidOperationException(),
				};
			}
		}

		var targets = new RECT[zones.Length];
		foreach (int i in indices)
		{
			int offset = positions[i] - Start(i);
			if (offset != 0 && zones[i].Locked)
			{
				return ArrangementError.Locked;
			}
			var target = zones[i].Bounds.Offset(horizontal ? offset : 0, horizontal ? 0 : offset);
			if (!Inside(target, work))
			{
				return ArrangementError.NoSpace;
			}
			if (obstacles.Any(target.IntersectsWith) || targets.Take(i).Any(target.IntersectsWith))
			{
				return ArrangementError.Overlap;
			}
			targets[i] = target;
		}
		result = targets;
		return ArrangementError.None;
	}

	internal static bool Inside(RECT rect, RECT work) => rect.Left >= work.Left && rect.Top >= work.Top && rect.Right <= work.Right && rect.Bottom <= work.Bottom;
}
