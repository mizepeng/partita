using System.Windows.Threading;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 通知区的一条通知。Clicked 是用户点击它时要做的事，不需要时为 null。
/// </summary>
internal readonly record struct Notice(string Title, string Text, Action? Clicked);

/// <summary>
/// 启动时的通知先在这里排队，等启动动画播完再发，每条只发一次。
/// 动画窗口盖满整个屏幕，系统当成有全屏程序在用，这时发的通知不弹横幅、只进通知中心（Win10 虚拟机实测，SHQueryUserNotificationState 返回 QUNS_BUSY）。
/// 动画窗口关掉以后系统要过一会儿才缓过来。一直没缓过来就是用户真的在全屏用别的程序，照常发，由系统收进通知中心。
/// </summary>
internal sealed class NoticeQueue
{
	/// <summary>
	/// 隔多久看一次系统状态，要连着几次都可以通知才发：动画窗口刚关掉时状态可能来回跳。
	/// </summary>
	static readonly TimeSpan PollInterval = TimeSpan.FromMilliseconds(250);
	const int SteadyPolls = 2;

	/// <summary>
	/// 动画播完以后最多等多久。
	/// </summary>
	static readonly TimeSpan SettleLimit = TimeSpan.FromSeconds(5);

	readonly Action<Notice> _show;
	readonly Func<int> _state;
	readonly TimeSpan _holdLimit;
	readonly Queue<Notice> _waiting = new();
	readonly DispatcherTimer _timer = new() { Interval = PollInterval };
	Stage _stage = Stage.Starting;
	DateTime _deadline;
	int _steady;

	/// <summary>
	/// 还没定下播不播启动动画；动画还没播完；播完了，等系统缓过来；不用再等。
	/// </summary>
	enum Stage
	{
		Starting,
		Animating,
		Settling,
		Open,
	}

	/// <param name="show">真正发出一条通知。</param>
	/// <param name="state">系统现在能不能通知，测试时换成假的。</param>
	/// <param name="holdLimit">最多等动画多久。动画正常几秒就结束，这是防止意外收不到结束的消息，把以后的通知都压住。</param>
	public NoticeQueue(Action<Notice> show, Func<int>? state = null, TimeSpan? holdLimit = null)
	{
		_show = show;
		_state = state ?? ReadState;
		_holdLimit = holdLimit ?? TimeSpan.FromMinutes(1);
		_timer.Tick += (_, _) => Poll();
	}

	/// <summary>
	/// 发一条通知。启动还没完成、动画还没播完时先排着。
	/// </summary>
	public void Post(Notice notice)
	{
		if (_stage == Stage.Open && _waiting.Count == 0)
		{
			_show(notice);
			return;
		}
		_waiting.Enqueue(notice);
	}

	/// <summary>
	/// 这次启动要播动画，等 Release。
	/// </summary>
	public void Hold()
	{
		if (_stage == Stage.Starting)
		{
			_stage = Stage.Animating;
			_deadline = DateTime.UtcNow + _holdLimit;
			_timer.Start();
		}
	}

	/// <summary>
	/// 启动动画播完、出错或者不播了。没有播过的马上发，播过的等系统缓过来。重复调用没有影响。
	/// </summary>
	public void Release()
	{
		if (_stage == Stage.Starting)
		{
			_stage = Stage.Open;
			// 和以前一样，启动这一段忙完就发
			_timer.Dispatcher.InvokeAsync(Flush, DispatcherPriority.Background);
		}
		else if (_stage == Stage.Animating)
		{
			_stage = Stage.Settling;
			_deadline = DateTime.UtcNow + SettleLimit;
			_steady = 0;
		}
	}

	/// <summary>
	/// 不再等，把排着的都发出去。退出时在去掉托盘图标之前调用。
	/// </summary>
	public void Flush()
	{
		_stage = Stage.Open;
		_timer.Stop();
		while (_waiting.TryDequeue(out var notice))
		{
			_show(notice);
		}
	}

	void Poll()
	{
		bool late = DateTime.UtcNow >= _deadline;
		if (_stage == Stage.Animating)
		{
			if (late)
			{
				Log.Warn("一直没有等到启动动画结束，不再压着通知");
				Release();
			}
			return;
		}
		int state = _state();
		_steady = state == QUNS_BUSY ? 0 : _steady + 1;
		if (_steady < SteadyPolls && !late)
		{
			return;
		}
		if (_waiting.Count > 0)
		{
			Log.Info($"启动动画播完，发出 {_waiting.Count} 条通知，系统状态 {state}{(_steady < SteadyPolls ? "，一直有全屏程序，交给系统收进通知中心" : string.Empty)}");
		}
		Flush();
	}

	/// <summary>
	/// 查不到时当作可以通知。
	/// </summary>
	static int ReadState() => SHQueryUserNotificationState(out int state) == 0 ? state : QUNS_ACCEPTS_NOTIFICATIONS;
}
