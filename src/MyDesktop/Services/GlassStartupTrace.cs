using System.Diagnostics;
using MyDesktop.Core;
using MyDesktop.Native;

namespace MyDesktop.Services;

/// <summary>
/// 每次启动只记录分区的首次取景会话和首张可用画面。取景在渲染线程推进，飞入起止由界面线程标记。
/// </summary>
internal sealed class GlassStartupTrace
{
	const int Idle = 0, Flying = 1, Submitted = 2;
	int _flight;
	int _sessions;
	readonly Dictionary<nint, (int Number, long At)> _opened = [];
	bool _received;
	readonly Action<string> _write;
	// 与启动一分钟内存采样对齐。稍后手动开的取景不算作启动记录。
	readonly long _deadline = Environment.TickCount64 + 60_000;

	public GlassStartupTrace(Action<string> write) => _write = write;

	// 仅在系统已成功启动取景会话后调用。全遮挡、切屏等导致的重建只更新内部序号。
	public void Opened(GlassSource source)
	{
		if (_received || Environment.TickCount64 >= _deadline)
		{
			return;
		}
		_opened[source.Handle] = (++_sessions, Stopwatch.GetTimestamp());
		if (_sessions == 1)
		{
			_write($"实时取景：显示器取景会话已建立，{source.Width}×{source.Height}，HDR={source.Hdr}");
		}
	}

	public void FirstFrame(GlassSource source, GlassCoverage coverage)
	{
		if (_received || !_opened.TryGetValue(source.Handle, out var opened) || coverage.Active <= 0 || Environment.TickCount64 >= _deadline)
		{
			return;
		}
		_received = true;
		var elapsed = Stopwatch.GetElapsedTime(opened.At);
		_opened.Clear();
		_write($"实时取景：收到首个有效画面，{source.Width}×{source.Height}，第 {opened.Number} 个会话，距该会话建立 {elapsed.TotalMilliseconds:0} 毫秒，"
				+ $"可用分区 {coverage.Active}/{coverage.Total}");
	}

	public void BeginFlight() => Volatile.Write(ref _flight, Flying);

	// 只计实际提交给交换链的新取景画面。仅有选源、授权、历史帧或静态背景都不计入。
	public void Presented()
	{
		if (Volatile.Read(ref _flight) == Flying)
		{
			Interlocked.CompareExchange(ref _flight, Submitted, Flying);
		}
	}

	public bool EndFlight() => Interlocked.Exchange(ref _flight, Idle) == Submitted;
}
