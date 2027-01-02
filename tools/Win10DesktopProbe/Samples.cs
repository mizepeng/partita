using System.Globalization;
using System.Text.RegularExpressions;
using MyDesktop.Core;

/// <summary>
/// 拿 samples.txt 里记录下来的窗口变化核对 WallpaperHandoff。时间是假的，不碰任何窗口。
/// </summary>
static class Samples
{
	readonly record struct Step(long At, string Text, List<DesktopLayer>? Desktop);

	public static int Run()
	{
		int checks = 0;
		int failures = 0;
		using var stream = typeof(Samples).Assembly.GetManifestResourceStream("samples.txt")!;
		foreach (string block in new StreamReader(stream).ReadToEnd().ReplaceLineEndings("\n").Split("\n== ")[1..])
		{
			var lines = block.Split('\n').Where(line => !line.StartsWith('#') && line.Trim().Length > 0).ToList();
			string[] numbers = [""];
			if (lines[2].StartsWith("N = "))
			{
				numbers = lines[2][4..].Split(", ");
				lines.RemoveAt(2);
			}
			foreach (string n in numbers)
			{
				var expected = lines[1] == "不重画" ? [] : lines[1]["重画 ".Length..].Split(' ').Select(time => time.Split('+').Sum(part => Number(part, n))).ToList();
				var actual = Replay(lines[2..].Select(line => Parse(line, n)).ToList());
				bool ok = actual.SequenceEqual(expected);
				checks++;
				failures += ok ? 0 : 1;
				Console.WriteLine($"{(ok ? "PASS" : "FAIL")} {lines[0]}{(n.Length > 0 ? $"，N={n}" : "")}：重画 [{string.Join("，", actual)}]"
						+ $"{(ok ? "" : $"，应为 [{string.Join("，", expected)}]")}");
			}
		}
		Console.WriteLine($"samples={checks} failures={failures}");
		return failures;
	}

	static long Number(string text, string n) => long.Parse(text == "N" ? n : text, CultureInfo.InvariantCulture);

	static Step Parse(string line, string n)
	{
		int space = line.IndexOf(' ');
		long at = Number(space < 0 ? line : line[..space], n);
		string rest = space < 0 ? "" : line[(space + 1)..];
		return rest is "锁屏" or "解锁" or "全黑" or "不黑" ? new Step(at, rest, null) : new Step(at, rest, rest.Length == 0 ? [] : [.. rest.Split(" > ").Select(Layer)]);
	}

	static DesktopLayer Layer(string text)
	{
		var match = Regex.Match(text, @"^(Progman|WorkerW)(\[图标\])? ([0-9A-F]+)( 小)?$");
		if (!match.Success)
		{
			throw new InvalidDataException($"样本写错了：{text}");
		}
		long style = long.Parse(match.Groups[3].Value, NumberStyles.HexNumber, CultureInfo.InvariantCulture);
		return new DesktopLayer(match.Groups[1].Value == "Progman", match.Groups[2].Success, (style & 0x20) != 0, !match.Groups[4].Success);
	}

	static List<long> Replay(List<Step> steps)
	{
		var handoff = new WallpaperHandoff();
		var repaints = new List<long>();
		List<DesktopLayer>? desktop = null;
		string layers = "";
		bool locked = false;
		// 和程序里一样，定的时间到了才看，看的是那时的桌面。从 100 秒起算，不挨着限频的初值
		const long start = 100_000;
		void Until(long time)
		{
			while (handoff.Due < time)
			{
				long now = handoff.Due;
				if (handoff.Check(now, locked, desktop!) == HandoffAction.Repaint)
				{
					handoff.Repainted(now);
					repaints.Add(now - start);
				}
			}
		}
		foreach (var step in steps)
		{
			long now = start + step.At;
			Until(now);
			if (step.Desktop == null)
			{
				switch (step.Text)
				{
					case "锁屏":
						locked = true;
						break;
					case "解锁":
						locked = false;
						handoff.Unlocked(now);
						break;
					case "全黑":
						handoff.Black(now, desktop!);
						break;
					case "不黑":
						handoff.NotBlack();
						break;
				}
				continue;
			}
			bool gone = desktop != null && Regex.Matches(layers, "80[08]00A0").CountBy(match => match.Value)
					.Any(kind => Regex.Count(step.Text, kind.Key) < kind.Value);
			desktop = step.Desktop;
			layers = step.Text;
			if (gone)
			{
				handoff.LayerGone(now);
			}
		}
		Until(WallpaperHandoff.Never);
		return repaints;
	}
}
