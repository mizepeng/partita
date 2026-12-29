using System.ComponentModel;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

sealed partial class Scenarios
{
	// 只创建私有桌面的模拟窗口。直接调用候选程序集的层级诊断，不复制其相交判定。
	public int CheckGlassOrder()
	{
		Register();
		Create("Shell_TrayWnd");
		var desktop = Create("Progman");
		Create("SHELLDLL_DefView", desktop);
		if ((nint)Call(host, "FindDesktopWindow")! != desktop)
		{
			throw new InvalidOperationException("未能定位探针桌面");
		}

		nint a = Create("Static"), b = Create("Static"), back = Create("Static"), divider = Create("Static");
		var labels = new Dictionary<nint, string> { [a] = "A", [b] = "B", [back] = "背景" };
		var backdrops = (HashSet<nint>)host.GetProperty("Backdrops", Static)!.GetValue(null)!;
		backdrops.Add(back);
		// 允许用同一份测试复现修复前版本的告警。旧接口的分区配对尚未记录玻璃外扩量。
		var parameter = host.GetMethod("CheckZOrder", Static)!.GetParameters()[0].ParameterType;
		var original = new RECT(2884, 0, 3362, 49);
		var neighbor = new RECT(3362, 0, 3840, 49);

		static void Place(nint window, RECT rect)
		{
			if (!SetWindowPos(window, HWND_TOP, rect.Left, rect.Top, rect.Width, rect.Height, SWP_NOACTIVATE | SWP_SHOWWINDOW)
					|| !GetWindowRect(window).Equals(rect))
			{
				throw new Win32Exception("探针未能复现目标窗口矩形");
			}
		}

		string? Diagnose(int padding, bool duplicate = false)
		{
			(nint Fence, nint Backdrop, int Padding)[] pairs = [(a, back, padding), (b, duplicate ? back : 0, 0)];
			object input = parameter.IsInstanceOfType(pairs) ? pairs : pairs.Select(p => (p.Fence, p.Backdrop)).ToArray();
			var result = (string?)Call(host, "CheckZOrder", input, labels);
			return result?.Split('；')[0];
		}

		void Case(string name, RECT front, RECT other, int padding, string? expected = null, nint owner = 0, bool split = false,
				bool inverted = false, RECT? actual = null, bool duplicate = false)
		{
			Call(host, "SetGlassFront", back, owner, true);
			Place(divider, other);
			Place(b, other);
			Place(back, actual ?? front.Inflate(padding));
			if (split)
			{
				Place(divider, other);
			}
			Place(a, front);
			if (inverted)
			{
				Place(back, front.Inflate(padding));
			}
			var problem = Diagnose(padding, duplicate);
			Check(problem == expected, $"{name}，诊断={problem ?? "正常"}");
		}

		const string covers = "背景在B上面";
		Case("实测日志：主体水平贴边，阴影交集 51×49", original, neighbor, 51, owner: a);
		Case("静态玻璃仅外扩相交", original, neighbor, 51);
		Case("负坐标、不同外扩量", original.Offset(-3840, -200), neighbor.Offset(-3840, -200), 12, owner: a);
		Case("纵向贴边，层级之间有其他窗口", original, original.Offset(0, 49), 34, split: true);
		Case("扩边恰好不接触", original, neighbor.Offset(51, 0), 51);
		Case("取景玻璃合法叠放", original, neighbor.Offset(-100, 0), 51, owner: a);
		Case("未登记的玻璃主体遮挡一像素", original, neighbor.Offset(-1, 0), 51, covers);
		Case("取景玻璃主体重叠但层级脱离", original, neighbor.Offset(-100, 0), 51, covers, owner: a, split: true);
		Case("自身玻璃反盖", original, neighbor, 51, "背景在A上面", owner: a, inverted: true);
		Case("亚克力主体相交", original, neighbor.Offset(-1, 0), 0, covers);
		Case("亚克力贴边", original, neighbor, 0);
		Case("玻璃所属窗口错位", original, neighbor, 51, covers, owner: b);
		Case("重复配对", original, neighbor, 51, covers, owner: a, duplicate: true);
		Case("背板实际位置偏移", original, neighbor, 51, covers, owner: a, actual: original.Inflate(51).Offset(1, 0));
		Case("背板四边外扩量与设置不符", original, neighbor, 51, covers, owner: a, actual: original.Inflate(52));
		// 即使配对正确，前景消失或背板掉到桌面以下也必须保留原有告警。
		Place(back, original.Inflate(51));
		Place(a, original);
		ShowWindowAsync(a, SW_HIDE);
		Pump();
		Check(Diagnose(51) == "A没显示，背景却显示着", "只显示背板");
		Place(a, original);
		if (!SetWindowPos(back, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE))
		{
			throw new Win32Exception();
		}
		Check(Diagnose(51) == "背景在桌面下面", "背板低于桌面");
		Console.WriteLine($"checks={checks} failures={failures}");
		GC.KeepAlive(callback);
		return failures;
	}
}
