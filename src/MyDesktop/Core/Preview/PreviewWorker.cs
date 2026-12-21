using System.Diagnostics;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32.SafeHandles;
using MyDesktop.Native;

namespace MyDesktop.Core;

internal static class PreviewWorker
{
	public const string Argument = "--preview-worker";
	internal static bool IsServing { get; private set; }
	public static string PipeName(Guid id) => $"MyDesktop.Preview.{id:N}";

	[DllImport("kernel32.dll")]
	static extern bool GetNamedPipeClientProcessId(SafePipeHandle pipe, out uint id);

	[DllImport("kernel32.dll")]
	public static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint id);

	public static bool SameProgram(uint pid)
	{
		using var handle = NativeMethods.OpenProcess(NativeMethods.PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
		var path = new StringBuilder(32768);
		int size = path.Capacity;
		return !handle.IsInvalid && NativeMethods.QueryFullProcessImageName(handle, 0, path, ref size)
				&& string.Equals(path.ToString(), Environment.ProcessPath, StringComparison.OrdinalIgnoreCase);
	}

	public static void Run(string[] args)
	{
		if (args is not [_, var key, var parent] || !Guid.TryParseExact(key, "N", out var id) || !uint.TryParse(parent, out var pid) || Environment.IsPrivilegedProcess)
		{
			return;
		}
		try
		{
			ServeAsync(id, pid).GetAwaiter().GetResult();
		}
		catch (Exception)
		{
			// 父进程退出、超时或协议无效时静默结束。工作进程不初始化日志和用户目录。
		}
		finally
		{
			IsServing = false;
		}
	}

	static async Task ServeAsync(Guid id, uint parent)
	{
		using var identity = WindowsIdentity.GetCurrent();
		var security = new PipeSecurity();
		security.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.NetworkSid, null), PipeAccessRights.FullControl, AccessControlType.Deny));
		security.AddAccessRule(new PipeAccessRule(identity.User!, PipeAccessRights.FullControl, AccessControlType.Allow));
		using var pipe = NamedPipeServerStreamAcl.Create(PipeName(id), PipeDirection.InOut, 1, PipeTransmissionMode.Byte,
				PipeOptions.Asynchronous | PipeOptions.FirstPipeInstance, 0, 0, security);
		using var handshake = new CancellationTokenSource(TimeSpan.FromSeconds(4));
		await pipe.WaitForConnectionAsync(handshake.Token);
		if (!GetNamedPipeClientProcessId(pipe.SafePipeHandle, out uint pid) || pid != parent || !SameProgram(pid))
		{
			return;
		}
		IsServing = true;
		using var budget = new PreviewBudget();
		long previous = 0;
		while (pipe.IsConnected)
		{
			using var idle = new CancellationTokenSource(TimeSpan.FromSeconds(12));
			var request = await PreviewProtocol.ReceiveAsync<PreviewRequest>(pipe, idle.Token);
			if (request.Id <= previous || request.Edge is < 1 or > PreviewProtocol.MaxEdge || request.Page < 0 || request.Path.Length > 32767
					|| request.TextPages is < 0 or > 100000)
			{
				return;
			}
			previous = request.Id;
			// 即使主进程意外消失，卡死的系统解码器也不应一直驻留。
			using var watchdog = new Timer(_ => Environment.Exit(1), null, 7000, Timeout.Infinite);
			var result = await PreviewDecoder.ReadAsync(request);
			result = result with { Id = request.Id };
			int bytes = result.Validate(request.Id);
			if (bytes != (result.Pixels?.Length ?? 0))
			{
				return;
			}
			await PreviewProtocol.SendAsync(pipe, result, idle.Token);
			if (result.Pixels != null)
			{
				await pipe.WriteAsync(result.Pixels, idle.Token);
				result.Pixels = null;
			}
		}
	}
}

internal sealed class PreviewWorkerClient : IDisposable
{
	readonly SemaphoreSlim _gate = new(1, 1);
	readonly CancellationTokenSource _lifetime = new();
	Process? _process;
	NamedPipeClientStream? _pipe;
	long _lastUsed;
	long _sequence;
	int _failures;
	long _retryAfter;

	// 全部等待和启动都在后台执行。取消排队时不启动子进程。
	public Task<PreviewResult> ReadAsync(PreviewRequest request, CancellationToken token) =>
			Task.Run(() => ReadCoreAsync(request, token), token);

	async Task<PreviewResult> ReadCoreAsync(PreviewRequest request, CancellationToken token)
	{
		using var active = CancellationTokenSource.CreateLinkedTokenSource(token, _lifetime.Token);
		await _gate.WaitAsync(active.Token);
		bool release = true;
		CancellationTokenSource? exchange = null;
		Task<PreviewResult>? reply = null;
		try
		{
			active.Token.ThrowIfCancellationRequested();
			if (Environment.TickCount64 < _retryAfter)
			{
				return PreviewResult.Info(PreviewStatus.WorkerFailed);
			}
			if (_pipe == null || _process is not { HasExited: false } || Environment.TickCount64 - _lastUsed >= 10000)
			{
				Stop();
				active.CancelAfter(2500);
				await StartAsync(active.Token);
			}
			// 一次往返只受超时和程序退出约束，不随调用方取消中断：读到一半停下，管道里留着半帧，只能结束进程。
			exchange = CancellationTokenSource.CreateLinkedTokenSource(_lifetime.Token);
			exchange.CancelAfter(4000);
			// 主图和缩略图共用同一个进程，在真正发出时分配单调递增的协议编号。
			reply = ExchangeAsync(_pipe!, request with { Id = ++_sequence }, exchange.Token);
			var result = await reply.WaitAsync(token);
			_lastUsed = Environment.TickCount64;
			_failures = 0;
			return result with { Id = request.Id };
		}
		catch (OperationCanceledException) when (reply is { IsFaulted: false, IsCanceled: false } && token.IsCancellationRequested
				&& !_lifetime.IsCancellationRequested)
		{
			// 调用方不再需要这次结果（比如快速换文件）。后台把回复读完再复用工作进程，读不完才结束它；期间后续请求排队。
			release = false;
			_ = DrainAsync(reply, exchange!);
			exchange = null;
			throw;
		}
		catch (Exception ex)
		{
			// 中途取消时不能让下一次请求读到半帧。只回收这个会话经过校验的进程。
			exchange?.Cancel();
			Stop();
			token.ThrowIfCancellationRequested();
			_lifetime.Token.ThrowIfCancellationRequested();
			if (++_failures >= 3)
			{
				_retryAfter = Environment.TickCount64 + 5000;
				_failures = 0;
			}
			return PreviewResult.Info(ex is OperationCanceledException ? PreviewStatus.Timeout : PreviewStatus.WorkerFailed);
		}
		finally
		{
			if (reply is { IsCompleted: false } && exchange != null)
			{
				// 管道已关闭，未完成的往返随后失败，在这里接住它的异常。
				_ = reply.ContinueWith(static t => _ = t.Exception, CancellationToken.None, TaskContinuationOptions.OnlyOnFaulted, TaskScheduler.Default);
			}
			exchange?.Dispose();
			if (release)
			{
				_gate.Release();
			}
		}
	}

	static async Task<PreviewResult> ExchangeAsync(NamedPipeClientStream pipe, PreviewRequest message, CancellationToken token)
	{
		await PreviewProtocol.SendAsync(pipe, message, token);
		var result = await PreviewProtocol.ReceiveAsync<PreviewResult>(pipe, token);
		int length = result.Validate(message.Id);
		if (length > 0)
		{
			result.Pixels = new byte[length];
			await pipe.ReadExactlyAsync(result.Pixels, token);
		}
		return result;
	}

	// 被取消的请求最多再等 300 毫秒。读完回复就保留工作进程，否则结束它；不计入失败次数。
	async Task DrainAsync(Task<PreviewResult> reply, CancellationTokenSource exchange)
	{
		try
		{
			exchange.CancelAfter(300);
			await reply;
			_lastUsed = Environment.TickCount64;
		}
		catch (Exception)
		{
			Stop();
		}
		finally
		{
			exchange.Dispose();
			_gate.Release();
		}
	}

	async Task StartAsync(CancellationToken token)
	{
		var id = Guid.NewGuid();
		var command = $"{PreviewWorker.Argument} {id:N} {Environment.ProcessId}";
		string path = Environment.ProcessPath!;
		if (Environment.IsPrivilegedProcess)
		{
			// 不能让媒体和文档解析继承管理员权限。
			await Task.Run(() => ExplorerShell.Open(path, command, AppContext.BaseDirectory), token).WaitAsync(token);
		}
		else
		{
			_process = Process.Start(new ProcessStartInfo(path, command)
			{
				UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = AppContext.BaseDirectory,
			}) ?? throw new IOException();
		}
		_pipe = new NamedPipeClientStream(".", PreviewWorker.PipeName(id), PipeDirection.InOut,
				PipeOptions.Asynchronous, TokenImpersonationLevel.Identification);
		await _pipe.ConnectAsync(token);
		using var user = WindowsIdentity.GetCurrent();
		if (_pipe.GetAccessControl().GetOwner(typeof(SecurityIdentifier)) as SecurityIdentifier != user.User ||
				!PreviewWorker.GetNamedPipeServerProcessId(_pipe.SafePipeHandle, out uint pid) || !PreviewWorker.SameProgram(pid) ||
				(_process != null && _process.Id != pid) || pid == Environment.ProcessId)
		{
			throw new UnauthorizedAccessException();
		}
		if (_process == null)
		{
			// 提权时子进程由资源管理器启动，只能按 PID 找到它。立即持有进程句柄（读取 SafeHandle 会缓存句柄），
			// 之后判断是否退出和结束进程都按这个句柄，工作进程空闲退出后 PID 被系统复用也不会找错进程。
			var process = Process.GetProcessById(checked((int)pid));
			_ = process.SafeHandle;
			if (process.HasExited || !PreviewWorker.SameProgram(pid))
			{
				process.Dispose();
				throw new UnauthorizedAccessException();
			}
			_process = process;
		}
	}

	void Stop()
	{
		_pipe?.Dispose();
		_pipe = null;
		using var process = _process;
		_process = null;
		try
		{
			if (process is { HasExited: false } && !process.WaitForExit(100))
			{
				process.Kill(entireProcessTree: true);
				process.WaitForExit(150);
			}
		}
		catch (Exception)
		{
			// 进程已退出或正在结束。
		}
	}

	public void Dispose()
	{
		_lifetime.Cancel();
		_ = Task.Run(async () =>
		{
			await _gate.WaitAsync();
			try
			{
				Stop();
			}
			finally
			{
				_gate.Release();
			}
		});
	}
}
