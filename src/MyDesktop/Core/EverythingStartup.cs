namespace MyDesktop.Core;

/// <summary>
/// 只由速览的有效输入触发。检测和启动分离，已经运行但未就绪的客户端不会被重复启动。
/// </summary>
internal sealed class EverythingStartup(Func<bool, CancellationToken, ToolState> detect, Func<string, CancellationToken, bool> launch)
{
	public const int Budget = 3500;
	const int WaitInterval = 250;
	readonly SemaphoreSlim _gate = new(1, 1);
	long _retryAfter;
	int _issue;
	int _running;
	volatile ToolState? _last;

	public EverythingStartup() : this(FileSearch.Detect, BundledEverything.Start)
	{
	}

	// 首次等待超时后，在用户下一次输入时只检查就绪状态，不再次启动。
	public bool Started => Interlocked.Read(ref _retryAfter) != 0;

	// 最近一次启动检查时，本程序的组件已在运行但未就绪（数据库未加载或暂时无响应）。不启动它，之后的输入只检查就绪状态。
	public bool Running => Volatile.Read(ref _running) != 0;

	// 最近一次检测时，本程序的组件在运行，索引还没有加载好或者建好，可以接着等。
	public bool Unready => _last?.Unready == true;

	// 正在建索引。没有索引、从头建的马上就是，有索引的先当作在加载，组件启动 3.5 秒以后还没好才是。
	public bool Building => _last is { Unready: true, Control: { } control }
			&& (BundledEverything.Fresh || DateTime.UtcNow.ToFileTimeUtc() - control.Started >= Budget * TimeSpan.TicksPerMillisecond);

	// 最近一次检测或启动的原因，供速览在失败时写诊断日志。
	public ToolIssue LastIssue => (ToolIssue)Volatile.Read(ref _issue);

	public SearchEndpoint? Probe(CancellationToken token) => Detect(false, token).Endpoint;

	ToolState Detect(bool checkInstall, CancellationToken token)
	{
		try
		{
			var state = detect(checkInstall, token);
			_last = state;
			Volatile.Write(ref _issue, (int)state.Issue);
			BundledEverything.Watch(state.Endpoint != null);
			return state;
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			Volatile.Write(ref _issue, (int)ToolIssue.DetectFailed);
			throw;
		}
	}

	// 由后台线程调用。连续输入共享启动冷却时间，查询取消后不结束用户的客户端。启动了组件就报告一次，没有索引、要从头建时报告真。
	public async Task<SearchEndpoint?> EnsureAsync(CancellationToken token, IProgress<bool>? launched = null)
	{
		await _gate.WaitAsync(token);
		try
		{
			var state = Detect(true, token);
			token.ThrowIfCancellationRequested();
			if (BundledEverything.Unjam(state))
			{
				Interlocked.Exchange(ref _retryAfter, 0);
				state = Detect(true, token);
			}
			Volatile.Write(ref _running, state.Endpoint == null && state.Control != null ? 1 : 0);
			if (state.Endpoint != null || state.Unready)
			{
				// 已经在运行、索引还没好的，不用再启动，由 WaitAsync 接着等。
				return state.Endpoint;
			}
			if (Environment.TickCount64 >= _retryAfter)
			{
				if (state.Executable == null)
				{
					return null;
				}
				if (!launch(state.Executable, token))
				{
					Volatile.Write(ref _issue, (int)(BundledEverything.Abandoned ? ToolIssue.IndexDamaged : ToolIssue.LaunchFailed));
					return null;
				}
				Interlocked.Exchange(ref _retryAfter, Environment.TickCount64 + 10000);
				launched?.Report(BundledEverything.Fresh);
			}
		}
		finally
		{
			_gate.Release();
		}
		for (int i = 0; i < 20; i++)
		{
			await Task.Delay(i < 4 ? 60 : 150, token);
			if (Probe(token) is { } endpoint)
			{
				return endpoint;
			}
		}
		return null;
	}

	/// <summary>
	/// 组件在运行、索引还没好时一直等，直到能搜、被取消，或者组件不在了。等的时候弹了「索引坏了」的错误框，就重建以后接着等。
	/// 每次都报告是不是在建索引。
	/// </summary>
	public async Task<SearchEndpoint?> WaitAsync(IProgress<bool> building, CancellationToken token)
	{
		while (_last is { Unready: true, Control: { } control })
		{
			building.Report(Building);
			await Task.Delay(WaitInterval, token);
			// 已经核对过是哪个进程，只问它好了没有。每次都从头核对程序文件，建索引时会多占处理器。
			bool waiting = control.Alive() && EverythingSearch.Readiness(control.Window, token) is ToolIssue.Loading or ToolIssue.NoResponse;
			BundledEverything.Watch(false);
			var endpoint = !waiting ? Probe(token) : SearchIndex.Reported(control.Pid) ? await EnsureAsync(token, building) : null;
			if (endpoint != null)
			{
				return endpoint;
			}
		}
		return null;
	}
}
