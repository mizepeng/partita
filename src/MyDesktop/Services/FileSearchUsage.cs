using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using MyDesktop.Core;

namespace MyDesktop.Services;

/// <summary>
/// 只记录通过速览文件组成功交给系统的打开请求。每个数据目录独立密钥，不保存路径、搜索词和逐次明细。
/// </summary>
internal static class FileSearchUsage
{
	sealed record Score(double Value, DateTime Updated)
	{
		public double At(DateTime now) => Value * Math.Pow(0.5, Math.Max(0, (now - Updated).TotalDays) / 14);
	}

	sealed record History(byte[] Key, Dictionary<string, Score> Items)
	{
		public string Id(string path) => Convert.ToHexString(HMACSHA256.HashData(Key, Encoding.UTF8.GetBytes(Path.GetFullPath(path).ToUpperInvariant())));
	}

	static readonly Lock Gate = new();
	static History? _history;
	static string FileName => Path.Combine(AppPaths.DataDir, "file-search.json");

	static History Empty() => new(RandomNumberGenerator.GetBytes(32), []);

	static History Load()
	{
		try
		{
			if (new FileInfo(FileName) is { Exists: true, Length: <= 262144 }
					&& JsonSerializer.Deserialize<History>(File.ReadAllBytes(FileName)) is { Key.Length: 32, Items.Count: <= 500 } loaded
					&& loaded.Items.All(p => p.Key.Length == 64 && p.Key.All(char.IsAsciiHexDigit) && p.Value is { Value: >= 0 }))
			{
				return loaded;
			}
		}
		catch
		{
			Log.Warn("无法读取速览文件使用记录");
		}
		return Empty();
	}

	public static double Get(string path, DateTime now)
	{
		lock (Gate)
		{
			var history = _history ??= Load();
			return history.Items.TryGetValue(history.Id(path), out var score) ? score.At(now) : 0;
		}
	}

	// 写入与清除用同一把锁串行完成，不留下能在清除之后回写的旧任务。
	public static void Add(string path)
	{
		lock (Gate)
		{
			var history = _history ??= Load();
			var now = DateTime.UtcNow;
			var id = history.Id(path);
			history.Items[id] = new(Get(path, now) + 1, now);
			var kept = history.Items.Where(p => p.Value.At(now) >= 0.05).OrderByDescending(p => p.Value.At(now)).Take(500).ToDictionary();
			_history = history with { Items = kept };
			try
			{
				Directory.CreateDirectory(AppPaths.DataDir);
				File.WriteAllBytes(FileName + ".tmp", JsonSerializer.SerializeToUtf8Bytes(_history));
				File.Move(FileName + ".tmp", FileName, true);
			}
			catch
			{
				Log.Warn("无法保存速览文件使用记录");
			}
		}
	}

	public static bool Clear()
	{
		lock (Gate)
		{
			_history = Empty();
			bool success = true;
			foreach (string file in new[] { FileName, FileName + ".tmp" })
			{
				try
				{
					File.Delete(file);
				}
				catch
				{
					success = false;
				}
			}
			return success;
		}
	}
}
