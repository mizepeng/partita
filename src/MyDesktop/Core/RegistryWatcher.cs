using System.Text;
using Microsoft.Win32;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 监视一个注册表键下的值的增删改，变化时在后台线程触发 Changed。
/// 商店版开着注册表写入虚拟化，在包里注册的变更通知收不到包外的改动（值读得到，通知不触发，2026-12-07 实测），改成定时比对键下的值。
/// </summary>
internal sealed class RegistryWatcher : IDisposable
{
	static readonly TimeSpan PollInterval = TimeSpan.FromSeconds(2);

	readonly RegistryKey _key;
	readonly ManualResetEvent _stop = new(false);
	readonly Thread _thread;

	/// <param name="key">要监视的键，由本对象负责释放。</param>
	public RegistryWatcher(RegistryKey key)
	{
		_key = key;
		_thread = new Thread(Run) { IsBackground = true, Name = "RegistryWatcher" };
		_thread.Start();
	}

	public event Action? Changed;

	void Run()
	{
		if (StoreEdition.IsStore)
		{
			Poll();
			return;
		}
		using var changed = new AutoResetEvent(false);
		WaitHandle[] handles = [changed, _stop];
		// 异步通知在注册它的线程退出时失效，所以每次触发后都在本线程重新注册
		while (RegNotifyChangeKeyValue(_key.Handle, false, REG_NOTIFY_CHANGE_LAST_SET, changed.SafeWaitHandle, true) == 0
				&& WaitHandle.WaitAny(handles) == 0)
		{
			Changed?.Invoke();
		}
	}

	void Poll()
	{
		try
		{
			var last = Snapshot();
			while (!_stop.WaitOne(PollInterval))
			{
				var current = Snapshot();
				if (current != last)
				{
					last = current;
					Changed?.Invoke();
				}
			}
		}
		catch (IOException ex)
		{
			// 键被删除等：和变更通知注册失败时一样不再监视，日志里留下原因
			Log.Warn($"监视注册表键停止：{_key.Name}", ex);
		}
	}

	/// <summary>
	/// 键下全部值的名字、类型和数据连成的文本，用来比对有没有变化。
	/// </summary>
	string Snapshot()
	{
		var text = new StringBuilder();
		foreach (var name in _key.GetValueNames())
		{
			var value = _key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
			text.Append(name).Append('=').Append(value?.GetType().Name).Append(':')
					.Append(value switch
					{
						byte[] bytes => Convert.ToHexString(bytes),
						string[] lines => string.Join("\n", lines),
						_ => value?.ToString(),
					})
					.Append('\0');
		}
		return text.ToString();
	}

	public void Dispose()
	{
		_stop.Set();
		_thread.Join();
		_key.Dispose();
		_stop.Dispose();
	}
}
