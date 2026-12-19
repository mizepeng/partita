namespace MyDesktop.Core;

/// <summary>
/// 只由速览的有效输入触发。检测和启动分离，已经运行但未就绪的客户端不会被重复启动。
/// </summary>
internal sealed class EverythingStartup(Func<bool, CancellationToken, ToolState> detect, Func<string, CancellationToken, bool> launch)
{
	public const int Budget = 3500;
	readonly SemaphoreSlim _gate = new(1, 1);
	long _retryAfter;
	int _issue;
	int _running;

	public EverythingStartup() : this(FileSearch.Detect, BundledEverything.Start)
	{
	}

	// 首次等待超时后，在用户下一次输入时只检查就绪状态，不再次启动。
	public bool Started => Interlocked.Read(ref _retryAfter) != 0;

	// 最近一次启动检查时，本程序的组件已在运行但未就绪（数据库未加载或暂时无响应）。不启动它，之后的输入只检查就绪状态。
	public bool Running => Volatile.Read(ref _running) != 0;

	// 最近一次检测或启动的原因，供速览在失败时写诊断日志。
	public ToolIssue LastIssue => (ToolIssue)Volatile.Read(ref _issue);

	public SearchEndpoint? Probe(CancellationToken token) => Detect(false, token).Endpoint;

	ToolState Detect(bool checkInstall, CancellationToken token)
	{
		try
		{
			var state = detect(checkInstall, token);
			Volatile.Write(ref _issue, (int)state.Issue);
			return state;
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			Volatile.Write(ref _issue, (int)ToolIssue.DetectFailed);
			throw;
		}
	}

	// 由后台线程调用。连续输入共享启动冷却时间，查询取消后不结束用户的客户端。
	public async Task<SearchEndpoint?> EnsureAsync(CancellationToken token)
	{
		await _gate.WaitAsync(token);
		try
		{
			var state = Detect(true, token);
			token.ThrowIfCancellationRequested();
			Volatile.Write(ref _running, state.Endpoint == null && state.Control != null ? 1 : 0);
			if (state.Endpoint != null)
			{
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
					Volatile.Write(ref _issue, (int)ToolIssue.LaunchFailed);
					return null;
				}
				Interlocked.Exchange(ref _retryAfter, Environment.TickCount64 + 10000);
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
}
