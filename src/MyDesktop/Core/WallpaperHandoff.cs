namespace MyDesktop.Core;

/// <summary>
/// 桌面那一组顶层窗口里的一个：Progman，或者资源管理器的 WorkerW。只收看得见的。
/// Icons 是装着图标视图，Full 是盖住全部显示器。ClickThrough 是鼠标能穿过（WS_EX_TRANSPARENT）：画壁纸的 WorkerW 都是，淡入用的分层窗口也是，普通的不是。
/// </summary>
internal readonly record struct DesktopLayer(bool Progman, bool Icons, bool ClickThrough, bool Full);

/// <summary>
/// 看了一次桌面以后怎么办。
/// </summary>
internal enum HandoffAction
{
	/// <summary>
	/// 没到时间，或者没有壁纸层撤走过。
	/// </summary>
	None,

	/// <summary>
	/// 锁着屏，解锁以后再看。
	/// </summary>
	Locked,

	/// <summary>
	/// 剩下的不是要重画的布局，不用管。
	/// </summary>
	Covered,

	/// <summary>
	/// 刚重画过，晚一点再看。
	/// </summary>
	Later,

	/// <summary>
	/// 让图标视图重画背景。
	/// </summary>
	Repaint,
}

/// <summary>
/// Windows 10 上判断壁纸层撤走以后要不要让桌面重画背景（#42）。只做判断，不碰窗口，也不计时，时刻都由调用方传进来。
/// <para>
/// 系统换壁纸、切换主题时会铺出画壁纸的窗口，把图标视图从 Progman 搬进一个 WorkerW。它们全撤走以后，只剩这个 WorkerW 盖着 Progman，
/// 壁纸画在 Progman 上，被它挡住，它自己又没有重画。图标列表藏着时，整个桌面就是黑的，直到图标视图搬回 Progman。
/// </para>
/// <para>
/// 壁纸层存在了多久和黑不黑没有关系：反馈者的日志里是 38～102 毫秒，开着淡入时约 1.3 秒，切回主题时撤走的那一层已经铺了 20 秒（虚拟机实测）。
/// 所以每撤走一层就看一次最后剩下什么，还有别的壁纸层在就不动，等它撤走时再看。从屏幕上看到桌面全黑时也看一次，作兜底。
/// 规则和 Rust 版相同，样本在 tools/Win10DesktopProbe/samples.txt。
/// </para>
/// </summary>
internal sealed class WallpaperHandoff
{
	/// <summary>
	/// 最后一层撤走以后等这么久（毫秒）再看。撤走的那一刻就黑了，所以不能等太久。切换主题时常驻的那层先撤走，6～17 毫秒后换上新的，
	/// 几层也往往相差十几毫秒撤走（虚拟机实测），等过这一阵就行。
	/// </summary>
	public const int Settle = 100;

	/// <summary>
	/// 两次重画至少隔这么久（毫秒），不到时间的推迟，不丢掉。
	/// </summary>
	public const int Interval = 1000;

	/// <summary>
	/// 从屏幕上看到变黑时，同一次变黑最多再重画这么多回。壁纸本来就是一张黑图的，也就到此为止。
	/// </summary>
	public const int BlackTries = 2;

	public const long Never = long.MaxValue;

	bool _locked;
	int _tries;
	long _repainted = -Interval;

	/// <summary>
	/// 什么时候要看一次桌面，不用看时是 Never。
	/// </summary>
	public long Due { get; private set; } = Never;

	/// <summary>
	/// 有一个鼠标能穿过的 WorkerW 撤走了（隐藏或者销毁）。
	/// </summary>
	public void LayerGone(long now) => Due = now + Settle;

	/// <summary>
	/// 会话解锁或者重新连上了。锁屏时撤走的，这时才看得到黑。
	/// </summary>
	public void Unlocked(long now)
	{
		if (_locked)
		{
			_locked = false;
			Due = now + Settle;
		}
	}

	/// <summary>
	/// 从屏幕上看到桌面全黑。兜底用：壁纸层撤走时没认出来，或者那一次没画上。布局不对的不管，已经定了时间的等它。
	/// </summary>
	public void Black(long now, IReadOnlyList<DesktopLayer> desktop)
	{
		if (_tries < BlackTries && Due == Never && IsBare(desktop))
		{
			_tries++;
			Due = now;
		}
	}

	/// <summary>
	/// 从屏幕上看到桌面不黑了，下一次变黑重新数。
	/// </summary>
	public void NotBlack() => _tries = 0;

	/// <summary>
	/// 资源管理器换了进程，以前的都不算数。
	/// </summary>
	public void Cancel()
	{
		_locked = false;
		_tries = 0;
		Due = Never;
	}

	/// <summary>
	/// 到时间了，看一次。返回 Repaint 时由调用方去做，做成了再调 Repainted。
	/// </summary>
	/// <param name="now">现在的时刻，毫秒。</param>
	/// <param name="locked">锁着屏，或者会话断开了。</param>
	/// <param name="desktop">现在看得见的桌面窗口，从上到下排。</param>
	public HandoffAction Check(long now, bool locked, IReadOnlyList<DesktopLayer> desktop)
	{
		if (now < Due)
		{
			return HandoffAction.None;
		}
		Due = Never;
		if (locked)
		{
			_locked = true;
			return HandoffAction.Locked;
		}
		if (!IsBare(desktop))
		{
			return HandoffAction.Covered;
		}
		if (now - _repainted < Interval)
		{
			Due = _repainted + Interval;
			return HandoffAction.Later;
		}
		return HandoffAction.Repaint;
	}

	public void Repainted(long now) => _repainted = now;

	/// <summary>
	/// 壁纸层都撤走了，只剩装着图标视图的 WorkerW 盖在 Progman 上面。
	/// 铺满屏幕的 WorkerW 只要还有别的就不算：动态壁纸、幻灯片放映的常驻层在它下面，搬图标视图的半路上旧的那个也还没藏起来。
	/// </summary>
	public static bool IsBare(IReadOnlyList<DesktopLayer> desktop)
	{
		bool host = false;
		bool progman = false;
		foreach (var layer in desktop)
		{
			if (layer.Progman)
			{
				// 图标视图在 Progman 里，或者 Progman 在上面，都没有被挡住
				if (layer.Icons || !host)
				{
					return false;
				}
				progman = true;
			}
			else if (layer.Icons)
			{
				if (host || !layer.Full)
				{
					return false;
				}
				host = true;
			}
			else if (layer.Full)
			{
				return false;
			}
		}
		return host && progman;
	}
}
