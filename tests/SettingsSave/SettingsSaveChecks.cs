using System.Diagnostics;
using System.Reflection;
using System.Text.Json;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;

namespace MyDesktop.Tests;

/// <summary>
/// 配置保存的后台测试：连续保存时配置文件一刻也不能不在，被别的程序开着、只读、损坏和首次运行时的表现。
/// 只读写参数指定的临时目录，不建窗口，不接管桌面。由 Test-SettingsSave.ps1 编译运行，参数是临时目录和结果日志。
/// </summary>
internal static class SettingsSaveChecks
{
	const int Rounds = 500;

	const FileShare Everything = FileShare.ReadWrite | FileShare.Delete;

	static readonly List<string> Lines = [];
	static int _failed;

	static string Current => AppPaths.SettingsFile;

	static string Previous => Current + ".bak";

	static int Main(string[] args)
	{
		if (args is not [var work, var report] || !Directory.Exists(work))
		{
			return 2;
		}
		Log.Init(work);
		L.Init(UiLanguage.Chinese);
		(string Name, Action Run)[] checks =
		[
			("首次运行和留上一版", KeepsPrevious),
			("连续保存时配置文件一直都在", NeverMissing),
			("别的程序开着配置文件", HeldByOthers),
			("别的程序占着不放", LockedByOthers),
			("配置文件只读", ReadOnlyFile),
			("上一版被占着", PreviousLocked),
			("损坏后从上一版恢复", RestoresPrevious),
			("删掉配置文件可以重置", ResetsWhenDeleted),
			("激活文件一直都在", LicenseNeverMissing),
		];
		for (int i = 0; i < checks.Length; i++)
		{
			AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(work, $"data-{i}")).FullName);
			Lines.Add($"== {checks[i].Name}");
			try
			{
				checks[i].Run();
			}
			catch (Exception ex)
			{
				Check(false, $"意外的异常：{ex}");
			}
		}
		Lines.Add(_failed == 0 ? "全部通过" : $"不符 {_failed} 项");
		File.WriteAllLines(report, Lines);
		return _failed == 0 ? 0 : 1;
	}

	static void Check(bool passed, string what)
	{
		Lines.Add($"{(passed ? "通过" : "不符")}：{what}");
		if (!passed)
		{
			_failed++;
		}
	}

	/// <summary>
	/// 用一个数认出是第几次保存的配置。
	/// </summary>
	static AppSettings Numbered(int number) => new() { SnapGap = number };

	static int NumberIn(string file)
	{
		using var stream = new FileStream(file, FileMode.Open, FileAccess.Read, Everything);
		using var document = JsonDocument.Parse(stream);
		return (int)document.RootElement.GetProperty(nameof(AppSettings.SnapGap)).GetDouble();
	}

	static void CheckNoLeftovers(params string[] expected)
	{
		var files = Directory.GetFiles(AppPaths.DataDir).Select(Path.GetFileName).Order(StringComparer.Ordinal);
		Check(files.SequenceEqual(expected.Order(StringComparer.Ordinal)), $"目录里只有 {string.Join("、", expected)}，实际是 {string.Join("、", files)}");
	}

	static void KeepsPrevious()
	{
		SettingsStore.Load(out bool first);
		Check(first, "没有配置文件是首次运行");
		SettingsStore.Save(Numbered(1));
		CheckNoLeftovers("settings.json");
		SettingsStore.Save(Numbered(2));
		SettingsStore.Save(Numbered(3));
		Check((NumberIn(Current), NumberIn(Previous)) == (3, 2), "配置文件是最新的，.bak 是上一版");
		CheckNoLeftovers("settings.json", "settings.json.bak");
		Check((int)SettingsStore.Load(out first).SnapGap == 3 && !first, "再启动时读到最新的");
	}

	/// <summary>
	/// 一边连着保存，一边在另外两个线程里不停地看文件在不在、读出来完不完整。
	/// </summary>
	static void Watch(string file, Action<int> save, Action<string> read)
	{
		save(0);
		bool stop = false;
		long looks = 0;
		long missing = 0;
		long reads = 0;
		string? broken = null;
		var looker = new Thread(() =>
		{
			while (!Volatile.Read(ref stop))
			{
				looks++;
				missing += File.Exists(file) ? 0 : 1;
			}
		});
		var reader = new Thread(() =>
		{
			while (!Volatile.Read(ref stop))
			{
				try
				{
					read(file);
					reads++;
				}
				catch (Exception ex)
				{
					broken ??= $"{ex.GetType().Name} {ex.Message}";
				}
			}
		});
		looker.Start();
		reader.Start();
		int failures = 0;
		string? reason = null;
		double slowest = 0;
		for (int i = 1; i <= Rounds; i++)
		{
			long start = Stopwatch.GetTimestamp();
			try
			{
				save(i);
			}
			catch (Exception ex)
			{
				failures++;
				reason ??= $"{ex.GetType().Name} {ex.Message}";
			}
			slowest = Math.Max(slowest, Stopwatch.GetElapsedTime(start).TotalMilliseconds);
		}
		Volatile.Write(ref stop, true);
		looker.Join();
		reader.Join();
		Check(missing == 0 && looks > Rounds, $"看了 {looks} 次，文件不在 {missing} 次");
		Check(broken == null && reads > 0, $"读了 {reads} 次，每次都完整 {broken}");
		Check(failures == 0, $"保存 {Rounds} 次，失败 {failures} 次，最慢 {slowest:0.0} 毫秒 {reason}");
	}

	static void NeverMissing()
	{
		Watch(Current, i => SettingsStore.Save(Numbered(i)), file => NumberIn(file));
		Check(NumberIn(Current) == Rounds, "最后一次保存的在配置文件里");
	}

	/// <summary>
	/// 杀毒、备份、搜索索引这类程序打开文件时允许别人改名和删除，这时保存不能失败。
	/// </summary>
	static void HeldByOthers()
	{
		SettingsStore.Save(Numbered(1));
		SettingsStore.Save(Numbered(2));
		using (var held = new FileStream(Current, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete))
		using (var previous = new FileStream(Previous, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete))
		{
			SettingsStore.Save(Numbered(3));
			Check((NumberIn(Current), NumberIn(Previous)) == (3, 2), "配置文件和上一版都开着时照样保存");
			using var document = JsonDocument.Parse(held);
			Check(document.RootElement.GetProperty(nameof(AppSettings.SnapGap)).GetDouble() == 2, "开着的那一份读到的还是原来的内容");
		}
		CheckNoLeftovers("settings.json", "settings.json.bak");
	}

	static void LockedByOthers()
	{
		SettingsStore.Save(Numbered(1));
		using (new FileStream(Current, FileMode.Open, FileAccess.Read, FileShare.Read))
		{
			try
			{
				SettingsStore.Save(Numbered(2));
				Check(false, "应该报错");
			}
			catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
			{
				Check(true, $"报错 {ex.GetType().Name}，由调用处记日志");
			}
		}
		Check(NumberIn(Current) == 1, "原来的配置没有动");
		SettingsStore.Save(Numbered(3));
		Check(NumberIn(Current) == 3, "放开以后能接着保存");
	}

	static void ReadOnlyFile()
	{
		SettingsStore.Save(Numbered(1));
		File.SetAttributes(Current, FileAttributes.ReadOnly);
		try
		{
			SettingsStore.Save(Numbered(2));
			Check(false, "应该报错");
		}
		catch (UnauthorizedAccessException)
		{
			Check(true, "报错，由调用处记日志");
		}
		Check(NumberIn(Current) == 1, "原来的配置没有动");
		File.SetAttributes(Current, FileAttributes.Normal);
		SettingsStore.Save(Numbered(3));
		SettingsStore.Save(Numbered(4));
		Check((NumberIn(Current), NumberIn(Previous)) == (4, 3), "去掉只读以后能接着保存，上一版也跟着更新");
	}

	static void PreviousLocked()
	{
		SettingsStore.Save(Numbered(1));
		SettingsStore.Save(Numbered(2));
		using (new FileStream(Previous, FileMode.Open, FileAccess.Read, FileShare.None))
		{
			SettingsStore.Save(Numbered(3));
			Check(NumberIn(Current) == 3, "留不下上一版也照样保存");
		}
		SettingsStore.Save(Numbered(4));
		Check((NumberIn(Current), NumberIn(Previous)) == (4, 3), "放开以后上一版接着更新");
		CheckNoLeftovers("settings.json", "settings.json.bak");
	}

	static void RestoresPrevious()
	{
		SettingsStore.Save(Numbered(1));
		SettingsStore.Save(Numbered(2));
		File.WriteAllBytes(Current, new byte[4096]);
		Check((int)SettingsStore.Load(out bool first).SnapGap == 1 && !first, "用上一版恢复，不算首次运行");
		Check(NumberIn(Current) == 1, "恢复的内容写回了配置文件");
		Check(Directory.GetFiles(AppPaths.DataDir, "settings.json.broken-*").Length == 1, "坏掉的另存了一份");
	}

	static void ResetsWhenDeleted()
	{
		SettingsStore.Save(Numbered(7));
		SettingsStore.Save(Numbered(8));
		File.Delete(Current);
		Check(SettingsStore.Load(out bool first).SnapGap == new AppSettings().SnapGap && first, "上一版还在，也按首次运行处理");
	}

	static void LicenseNeverMissing()
	{
		var save = typeof(SponsorLicense).GetMethod("Save", BindingFlags.Static | BindingFlags.NonPublic)!;
		Watch(SponsorLicense.FilePath, i => save.Invoke(null, [$"TEST{i}"]), file =>
		{
			using var stream = new FileStream(file, FileMode.Open, FileAccess.Read, Everything);
			JsonDocument.Parse(stream).Dispose();
		});
		CheckNoLeftovers(SponsorLicense.FileName);
	}
}
