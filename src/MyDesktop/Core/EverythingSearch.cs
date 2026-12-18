using System.Buffers.Binary;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Windows.Interop;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 直接使用 Everything 1.4.1 的 QUERY2W。只有回复窗口在界面线程，发送和解码都在后台。
/// </summary>
internal sealed class EverythingSearch : IDisposable
{
	const int Query2W = 18;
	const int FullName = 4;
	const int DateModified = 64;
	const int Fields = FullName | DateModified;
	const int Header = 20;
	const int Item = 8;
	const int VersionMessage = 0x400;
	const int Loaded = 401;
	static readonly Encoding Unicode = new UnicodeEncoding(false, false, true);

	HwndSource? _receiver;
	int _id;
	int _pid;
	TaskCompletionSource<byte[]>? _pending;

	public static bool Ready(nint window, CancellationToken token) => Readiness(window, token) == ToolIssue.None;

	// 区分无响应、版本不符和数据库未加载，只用于诊断日志。-1 表示消息超时或窗口无响应。
	internal static ToolIssue Readiness(nint window, CancellationToken token)
	{
		int Probe(int command)
		{
			token.ThrowIfCancellationRequested();
			return SendMessageTimeout(window, VersionMessage, command, 0, SMTO_ABORTIFHUNG, 100, out var value) == 0 ? -1 : (int)value;
		}
		int major = Probe(0);
		if (major != 1)
		{
			return major < 0 ? ToolIssue.NoResponse : ToolIssue.Version;
		}
		int minor = Probe(1);
		if (minor != 5)
		{
			int revision = minor == 4 ? Probe(2) : 0;
			if (minor < 0 || revision < 0)
			{
				return ToolIssue.NoResponse;
			}
			if (minor != 4 || revision < 1)
			{
				return ToolIssue.Version;
			}
		}
		int loaded = Probe(Loaded);
		return loaded == 1 ? ToolIssue.None : loaded < 0 ? ToolIssue.NoResponse : ToolIssue.Loading;
	}

	public async Task<SearchBatch> QueryAsync(SearchEndpoint endpoint, string text, CancellationToken token)
	{
		if (!FileSearch.CanQuery(text))
		{
			throw new ArgumentException(nameof(text));
		}
		const int extra = 8;
		bool initials = SearchInitials.Eligible(text);
		int limit = initials ? FileSearch.Limit - extra : FileSearch.Limit;
		var literal = await RequestAsync(endpoint, "file:\"" + text + "\"", limit, token);
		if (!initials)
		{
			return literal;
		}
		// 两次查询复用同一个实例，总数仍不超过 32。补查失败不影响已返回的普通结果。
		using var bounded = CancellationTokenSource.CreateLinkedTokenSource(token);
		bounded.CancelAfter(160);
		try
		{
			var apps = await RequestAsync(endpoint, SearchInitials.ApplicationQuery(text), extra, bounded.Token);
			return new([.. literal.Files, .. apps.Files], literal.Truncated || apps.Truncated);
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return literal;
		}
	}

	async Task<SearchBatch> RequestAsync(SearchEndpoint endpoint, string expression, int limit, CancellationToken token)
	{
		token.ThrowIfCancellationRequested();
		if (_receiver == null)
		{
			_receiver = new HwndSource(new HwndSourceParameters("Partita.Search") { ParentWindow = -3, WindowStyle = 0 });
			_receiver.AddHook(Receive);
		}
		var receiver = _receiver.Handle;
		var id = RandomNumberGenerator.GetInt32(1, int.MaxValue);
		var reply = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
		_pending = reply;
		_pid = endpoint.Pid;
		_id = id;
		try
		{
			var packet = Encode(expression, receiver, id, limit);
			await Task.Run(() => Send(endpoint, receiver, packet, token), token).WaitAsync(token);
			var data = await reply.Task.WaitAsync(token);
			var batch = await Task.Run(() => Decode(data), token);
			if (batch.Files.Count > limit)
			{
				throw new InvalidDataException();
			}
			return batch;
		}
		finally
		{
			if (_pending == reply)
			{
				_pending = null;
			}
		}
	}

	static byte[] Encode(string expression, nint receiver, int id, int limit)
	{
		// 固定七个 DWORD，64 位系统的回复窗口句柄也只传低 32 位。
		string query = expression + "\0";
		byte[] data = new byte[28 + Unicode.GetByteCount(query)];
		BinaryPrimitives.WriteInt32LittleEndian(data, unchecked((int)receiver));
		BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(4), id);
		BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(16), limit);
		BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(20), Fields);
		BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(24), 1);
		Unicode.GetBytes(query, data.AsSpan(28));
		return data;
	}

	static unsafe void Send(SearchEndpoint endpoint, nint receiver, byte[] packet, CancellationToken token)
	{
		if (!endpoint.Alive())
		{
			throw new IOException();
		}
		fixed (byte* buffer = packet)
		{
			var data = new COPYDATASTRUCT { dwData = Query2W, cbData = packet.Length, lpData = (nint)buffer };
			token.ThrowIfCancellationRequested();
			if (SendCopyDataTimeout(endpoint.Window, WM_COPYDATA, receiver, ref data, SMTO_ABORTIFHUNG, 100, out var ok) == 0 || ok == 0)
			{
				throw new IOException();
			}
		}
	}

	nint Receive(nint hwnd, int message, nint sender, nint pointer, ref bool handled)
	{
		if (message != WM_COPYDATA || pointer == 0 || _pending == null)
		{
			return 0;
		}
		handled = true;
		var data = Marshal.PtrToStructure<COPYDATASTRUCT>(pointer);
		if (data.dwData != _id || data.cbData is < Header or > FileSearch.MaxBytes || data.lpData == 0)
		{
			return 0;
		}
		if (sender != 0)
		{
			GetWindowThreadProcessId(sender, out uint pid);
			if (pid != _pid)
			{
				return 0;
			}
		}
		// 消息返回后系统回收内存，只在回调内复制有界数据。
		byte[] bytes = new byte[data.cbData];
		Marshal.Copy(data.lpData, bytes, 0, bytes.Length);
		return _pending.TrySetResult(bytes) ? 1 : 0;
	}

	internal static SearchBatch Decode(byte[] data)
	{
		int Read(int offset) => BinaryPrimitives.ReadInt32LittleEndian(data.AsSpan(offset));
		if (data.Length is < Header or > FileSearch.MaxBytes)
		{
			throw new InvalidDataException();
		}
		int total = Read(0), count = Read(4), fields = Read(12);
		if (count is < 0 or > FileSearch.Limit || total < count || Read(8) != 0 || fields is not (FullName or Fields) || data.Length < Header + count * Item)
		{
			throw new InvalidDataException();
		}
		var batch = new SearchBatch([], total > count);
		for (int i = 0; i < count; i++)
		{
			int row = Header + i * Item;
			if ((Read(row) & 3) != 0)
			{
				continue;
			}
			int offset = Read(row + 4);
			if (offset < Header + count * Item || offset > data.Length - 4)
			{
				throw new InvalidDataException();
			}
			int chars = Read(offset);
			if (chars is <= 0 or > 32767)
			{
				throw new InvalidDataException();
			}
			int end = offset + 4 + 2 * chars;
			if (end > data.Length - (fields == Fields ? 10 : 2) || data[end] != 0 || data[end + 1] != 0)
			{
				throw new InvalidDataException();
			}
			string path = Unicode.GetString(data, offset + 4, chars * 2);
			long ticks = fields == Fields ? BinaryPrimitives.ReadInt64LittleEndian(data.AsSpan(end + 2)) : 0;
			DateTime? modified = ticks > 0 && ticks <= DateTime.MaxValue.ToFileTimeUtc() ? DateTime.FromFileTimeUtc(ticks) : null;
			batch.Files.Add(new(path, modified));
		}
		return batch;
	}

	public void Dispose()
	{
		_pending?.TrySetCanceled();
		_receiver?.Dispose();
		_receiver = null;
	}
}
