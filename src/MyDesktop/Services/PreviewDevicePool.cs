using System.Runtime.CompilerServices;
using MyDesktop.Core;
using MyDesktop.Native;

namespace MyDesktop.Services;

/// <summary>
/// 仅同一个预览控制器的连续会话可以交接设备。窗口、帧和取景器都在上一次会话返回前销毁。
/// 正在绘制时不排队，重叠会话各用独立线程，只有最新线程有资格短暂等待。
/// </summary>
internal sealed class PreviewDevicePool
{
	internal delegate void Session(ref GlassDevice? device);
	internal const int IdleMilliseconds = 750;
	readonly object _gate = new();
	Worker? _current;

	internal bool IsIdle
	{
		get { lock (_gate) { return _current is { Until: > 0 }; } }
	}

	public void Start(Session session)
	{
		lock (_gate)
		{
			if (_current is { Until: > 0 } idle && Environment.TickCount64 < idle.Until)
			{
				idle.Next = session;
				idle.Until = 0;
				Monitor.PulseAll(_gate);
				return;
			}
			var worker = new Worker(this) { Next = session };
			_current = worker;
			Monitor.PulseAll(_gate);
			new Thread(worker.Run) { IsBackground = true, Name = "PreviewGlass" }.Start();
		}
	}

	// 已经交给线程的请求仍须走完清理流程，但旧线程不能再把设备放回空闲位置。
	public void Clear()
	{
		lock (_gate)
		{
			_current = null;
			Monitor.PulseAll(_gate);
		}
	}

	sealed class Worker(PreviewDevicePool pool)
	{
		public Session? Next;
		public long Until;

		// 等待时连上一次调用栈里的委托也不能保留，否则会间接持有已关闭窗口。
		[MethodImpl(MethodImplOptions.NoInlining)]
		void Render(ref GlassDevice? device)
		{
			var session = Next!;
			Next = null;
			session(ref device);
		}

		bool WaitForNext(out bool reuse)
		{
			reuse = false;
			lock (pool._gate)
			{
				if (pool._current != this)
				{
					return false;
				}
				Until = Environment.TickCount64 + IdleMilliseconds;
				Monitor.Wait(pool._gate, IdleMilliseconds);
				Until = 0;
				reuse = pool._current == this;
				return Next != null;
			}
		}

		public void Run()
		{
			GlassDevice? device = null;
			try
			{
				while (true)
				{
					Render(ref device);
					if (device == null || !device.PrepareForPreviewReuse() || !WaitForNext(out bool reuse))
					{
						return;
					}
					// 等待期间也可能发生设备重置。已接收的新请求仍在本线程重新创建设备。
					if (!reuse || !device.IsAvailable)
					{
						device.Dispose();
						device = null;
					}
				}
			}
			catch (Exception ex)
			{
				Log.Warn("文件预览无法复用图形设备", ex);
			}
			finally
			{
				lock (pool._gate)
				{
					if (pool._current == this)
					{
						pool._current = null;
					}
				}
				device?.Dispose();
			}
		}
	}
}
