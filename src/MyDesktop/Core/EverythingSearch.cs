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

	public static bool Ready(nint window, CancellationToken token)
	{
		int Probe(int command)
		{
			token.ThrowIfCancellationRequested();
			return SendMessageTimeout(window, VersionMessage, command, 0, SMTO_ABORTIFHUNG, 100, out var value) == 0 ? -1 : (int)value;
		}
		if (Probe(0) != 1)
		{
			return false;
		}
		int minor = Probe(1);
		return (minor == 5 || minor == 4 && Probe(2) >= 1) && Probe(Loaded) == 1;
	}

	public async Task<SearchBatch> QueryAsync(SearchEndpoint endpoint, string text, CancellationToken token)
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
			var packet = Encode(text, receiver, id);
			await Task.Run(() => Send(endpoint, receiver, packet, token), token).WaitAsync(token);
			var data = await reply.Task.WaitAsync(token);
			return await Task.Run(() => Decode(data), token);
		}
		finally
		{
			if (_pending == reply)
			{
				_pending = null;
			}
		}
	}

	internal static byte[] Encode(string text, nint receiver, int id)
	{
		// 固定七个 DWORD，64 位系统的回复窗口句柄也只传低 32 位。
		string query = "file:\"" + text + "\"\0";
		byte[] data = new byte[28 + Unicode.GetByteCount(query)];
		BinaryPrimitives.WriteInt32LittleEndian(data, unchecked((int)receiver));
		BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(4), id);
		BinaryPrimitives.WriteInt32LittleEndian(data.AsSpan(16), FileSearch.Limit);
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
