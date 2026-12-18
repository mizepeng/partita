using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace MyDesktop.Core;

/// <summary>
/// 内置预览用到的系统 WinRT 接口：Windows.Graphics.Imaging 解码图片，Windows.Data.Pdf 渲染 PDF。
/// 不引用 C#/WinRT 的 Windows SDK 投影（单文件 exe 会多约 24 MB、在线包多约 3.6 MB，2026-12 实测），
/// 和 WindowsHello、GlassCapture 一样手写调用：RoGetActivationFactory、RoActivateInstance 取对象，按虚函数表的序号调方法。
/// IID 和序号取自 Windows SDK 10.0.26100 的 windows.graphics.imaging.idl、windows.data.pdf.idl、windows.storage.streams.idl；
/// WinRT 接口的序号从 6 开始，0～2 是 IUnknown，3～5 是 IInspectable。
/// </summary>
internal static class WinRTInterop
{
	static readonly Guid IID_IAsyncInfo = new("00000036-0000-0000-c000-000000000046");
	static readonly Guid IID_IClosable = new("30d5a829-7fa4-4026-83bb-d75bae4ea99e");

	[DllImport("combase.dll")]
	static extern int RoGetActivationFactory(nint classId, in Guid iid, out nint factory);

	[DllImport("combase.dll")]
	static extern int RoActivateInstance(nint classId, out nint instance);

	[DllImport("combase.dll", CharSet = CharSet.Unicode)]
	static extern int WindowsCreateString(string text, int length, out nint hstring);

	[DllImport("combase.dll")]
	static extern int WindowsDeleteString(nint hstring);

	[DllImport("combase.dll")]
	static extern int CoIncrementMTAUsage(out nint cookie);

	static WinRTInterop()
	{
		// 解码跑在线程池线程上，这些线程不一定进过 COM 套间。
		// 保留一份多线程套间的使用计数，未初始化的线程按隐式 MTA 调用，进程结束前不释放。
		_ = CoIncrementMTAUsage(out _);
	}

	public static unsafe void* Slot(nint instance, int index) => (*(void***)instance)[index];

	/// <summary>
	/// 失败的 HRESULT 转成异常，不读线程上残留的 IErrorInfo。
	/// </summary>
	public static void Check(int hresult)
	{
		if (hresult < 0)
		{
			Marshal.ThrowExceptionForHR(hresult, -1);
		}
	}

	public static nint Query(nint instance, in Guid iid)
	{
		Check(Marshal.QueryInterface(instance, in iid, out var result));
		return result;
	}

	public static void Release(ref nint instance)
	{
		if (instance != 0)
		{
			Marshal.Release(instance);
			instance = 0;
		}
	}

	/// <summary>
	/// 先调 IClosable.Close 释放系统资源（文件、页面），再释放接口指针。
	/// </summary>
	public static unsafe void Close(ref nint instance)
	{
		if (instance == 0)
		{
			return;
		}
		if (Marshal.QueryInterface(instance, in IID_IClosable, out var closable) >= 0)
		{
			((delegate* unmanaged[Stdcall]<nint, int>)Slot(closable, 6))(closable);
			Marshal.Release(closable);
		}
		Release(ref instance);
	}

	public static nint Factory(string className, in Guid iid)
	{
		var name = Name(className);
		try
		{
			Check(RoGetActivationFactory(name, iid, out var factory));
			return factory;
		}
		finally
		{
			WindowsDeleteString(name);
		}
	}

	public static nint Activate(string className, in Guid iid)
	{
		var name = Name(className);
		try
		{
			Check(RoActivateInstance(name, out var instance));
			try
			{
				return Query(instance, iid);
			}
			finally
			{
				Marshal.Release(instance);
			}
		}
		finally
		{
			WindowsDeleteString(name);
		}
	}

	static nint Name(string text)
	{
		Check(WindowsCreateString(text, text.Length, out var name));
		return name;
	}

	/// <summary>
	/// 等 IAsyncOperation&lt;T&gt;（T 为运行时类）完成并取结果，返回结果的默认接口指针，由调用方释放。operation 由这里释放。
	/// handler 是对应 AsyncOperationCompletedHandler&lt;T&gt; 的 IID。
	/// </summary>
	public static async Task<nint> ResultAsync(nint operation, Guid handler)
	{
		try
		{
			await CompletedAsync(operation, handler);
			return Results(operation);
		}
		finally
		{
			Marshal.Release(operation);
		}
	}

	/// <summary>
	/// 等 IAsyncAction 完成。action 由这里释放。
	/// </summary>
	public static async Task ActionAsync(nint action)
	{
		try
		{
			await CompletedAsync(action, WinRTCompletion.ActionHandler);
			Results(action);
		}
		finally
		{
			Marshal.Release(action);
		}
	}

	/// <summary>
	/// 挂上完成回调后等它触发，不轮询状态。出错时按 IAsyncInfo.ErrorCode 抛出，和投影的 await 一致；被取消时抛 OperationCanceledException。
	/// </summary>
	static async Task CompletedAsync(nint operation, Guid handler)
	{
		var completion = new WinRTCompletion(handler);
		Listen(operation, completion);
		int status = await completion.Task;
		if (status == 1)
		{
			return;
		}
		if (status == 2)
		{
			throw new OperationCanceledException("WinRT 异步操作被取消");
		}
		Check(ErrorCode(operation));
		throw new InvalidOperationException($"WinRT 异步操作状态异常：{status}");
	}

	static unsafe void Listen(nint operation, WinRTCompletion completion)
	{
		var handler = Marshal.GetComInterfaceForObject(completion, typeof(IWinRTCompletedHandler));
		try
		{
			// IAsyncOperation<T> 与 IAsyncAction：6 put_Completed，7 get_Completed，8 GetResults。已完成时系统在这里同步回调。
			Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(operation, 6))(operation, handler));
		}
		finally
		{
			Marshal.Release(handler);
		}
	}

	static unsafe nint Results(nint operation)
	{
		nint result = 0;
		Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(operation, 8))(operation, &result));
		return result;
	}

	static unsafe int ErrorCode(nint operation)
	{
		var info = Query(operation, IID_IAsyncInfo);
		try
		{
			// IAsyncInfo：6 get_Id，7 get_Status，8 get_ErrorCode
			int error;
			Check(((delegate* unmanaged[Stdcall]<nint, int*, int>)Slot(info, 8))(info, &error));
			return error;
		}
		finally
		{
			Marshal.Release(info);
		}
	}
}

/// <summary>
/// WinRT 对象的接口指针，Dispose 时释放。可关闭的对象（流、PDF 页面）先调 IClosable.Close。
/// </summary>
internal class WinRTObject : IDisposable
{
	nint _pointer;
	readonly bool _closable;

	protected WinRTObject(nint pointer, bool closable)
	{
		_pointer = pointer;
		_closable = closable;
	}

	public nint Pointer => _pointer != 0 ? _pointer : throw new ObjectDisposedException(GetType().Name);

	public virtual void Dispose()
	{
		if (_closable)
		{
			WinRTInterop.Close(ref _pointer);
		}
		else
		{
			WinRTInterop.Release(ref _pointer);
		}
	}
}

/// <summary>
/// Windows.Storage.Streams.IRandomAccessStream。
/// </summary>
internal sealed class WinRTStream : WinRTObject
{
	static readonly Guid IID_IRandomAccessStream = new("905a0fe1-bc53-11df-8c49-001e4fc686da");

	[DllImport("shcore.dll")]
	static extern int CreateRandomAccessStreamOverStream(nint stream, int options, in Guid iid, out nint result);

	WinRTStream(nint pointer) : base(pointer, true)
	{
	}

	/// <summary>
	/// 在已打开的文件句柄上建只读流，按位置读取，不改动句柄，也不随流关闭。
	/// </summary>
	public static WinRTStream OpenFile(SafeFileHandle handle, long length)
	{
		var stream = Marshal.GetComInterfaceForObject(new FileReadStream(handle, length), typeof(IFileReadStream));
		try
		{
			// BSOS_DEFAULT：读写能力按 IStream.Stat 的 grfMode（只读）决定
			WinRTInterop.Check(CreateRandomAccessStreamOverStream(stream, 0, IID_IRandomAccessStream, out var result));
			return new(result);
		}
		finally
		{
			Marshal.Release(stream);
		}
	}

	public static WinRTStream CreateInMemory() => new(WinRTInterop.Activate("Windows.Storage.Streams.InMemoryRandomAccessStream", IID_IRandomAccessStream));

	public unsafe void Seek(ulong position)
	{
		// IRandomAccessStream：6 get_Size，7 put_Size，8 GetInputStreamAt，9 GetOutputStreamAt，10 get_Position，11 Seek
		WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, ulong, int>)WinRTInterop.Slot(Pointer, 11))(Pointer, position));
	}
}

/// <summary>
/// Windows.Graphics.Imaging.BitmapDecoder 及其首帧（IBitmapFrame）。
/// </summary>
internal sealed class WinRTBitmapDecoder : WinRTObject
{
	static readonly Guid IID_IBitmapDecoderStatics = new("438ccb26-bcef-4e95-bad6-23a822e58d01");
	static readonly Guid IID_IBitmapFrame = new("72a49a1c-8081-438d-91bc-94ecfc8185c6");
	static readonly Guid IID_IBitmapTransform = new("ae755344-e268-4d35-adcf-e995d31a8d34");
	// AsyncOperationCompletedHandler<BitmapDecoder>、AsyncOperationCompletedHandler<PixelDataProvider>
	static readonly Guid DecoderHandler = new("bb6514f2-3cfb-566f-82bc-60aabd302d53");
	static readonly Guid PixelsHandler = new("37bdf4be-2f39-592c-a4f7-d16a09d2b2db");
	const int Bgra8 = 87;
	const int Premultiplied = 0;

	nint _frame;

	WinRTBitmapDecoder(nint decoder) : base(decoder, false)
	{
		try
		{
			_frame = WinRTInterop.Query(decoder, IID_IBitmapFrame);
		}
		catch
		{
			base.Dispose();
			throw;
		}
	}

	public static async Task<WinRTBitmapDecoder> CreateAsync(WinRTStream stream)
	{
		var operation = Create(stream);
		return new(await WinRTInterop.ResultAsync(operation, DecoderHandler));
	}

	static unsafe nint Create(WinRTStream stream)
	{
		var statics = WinRTInterop.Factory("Windows.Graphics.Imaging.BitmapDecoder", IID_IBitmapDecoderStatics);
		try
		{
			// IBitmapDecoderStatics：14 CreateAsync(IRandomAccessStream)
			nint operation;
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, nint, nint*, int>)WinRTInterop.Slot(statics, 14))(statics, stream.Pointer, &operation));
			return operation;
		}
		finally
		{
			Marshal.Release(statics);
		}
	}

	/// <summary>
	/// IBitmapDecoder：8 get_FrameCount。
	/// </summary>
	public uint FrameCount => Get(Pointer, 8);

	/// <summary>
	/// IBitmapFrame：12 get_PixelWidth，13 get_PixelHeight，14 get_OrientedPixelWidth，15 get_OrientedPixelHeight。
	/// </summary>
	public uint PixelWidth => Get(Frame, 12);

	public uint PixelHeight => Get(Frame, 13);

	public uint OrientedPixelWidth => Get(Frame, 14);

	public uint OrientedPixelHeight => Get(Frame, 15);

	nint Frame => _frame != 0 ? _frame : throw new ObjectDisposedException(nameof(WinRTBitmapDecoder));

	static unsafe uint Get(nint instance, int slot)
	{
		uint value;
		WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint*, int>)WinRTInterop.Slot(instance, slot))(instance, &value));
		return value;
	}

	/// <summary>
	/// 首帧缩放到 width×height（未按 EXIF 旋转前的方向）后的预乘 BGRA 像素。
	/// </summary>
	public async Task<byte[]> GetPixelsAsync(uint width, uint height, bool respectOrientation, bool colorManage)
	{
		var operation = Transform(width, height, respectOrientation, colorManage);
		var provider = await WinRTInterop.ResultAsync(operation, PixelsHandler);
		try
		{
			return Detach(provider);
		}
		finally
		{
			Marshal.Release(provider);
		}
	}

	unsafe nint Transform(uint width, uint height, bool respectOrientation, bool colorManage)
	{
		var transform = WinRTInterop.Activate("Windows.Graphics.Imaging.BitmapTransform", IID_IBitmapTransform);
		try
		{
			// IBitmapTransform：7 put_ScaledWidth，9 put_ScaledHeight
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint, int>)WinRTInterop.Slot(transform, 7))(transform, width));
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint, int>)WinRTInterop.Slot(transform, 9))(transform, height));
			// IBitmapFrame：17 GetPixelDataTransformedAsync(格式, 透明度, 变换, EXIF 方向, 色彩管理)
			nint operation;
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, int, int, nint, int, int, nint*, int>)WinRTInterop.Slot(Frame, 17))(
					Frame, Bgra8, Premultiplied, transform, respectOrientation ? 1 : 0, colorManage ? 1 : 0, &operation));
			return operation;
		}
		finally
		{
			Marshal.Release(transform);
		}
	}

	static unsafe byte[] Detach(nint provider)
	{
		// IPixelDataProvider：6 DetachPixelData，数组由系统用 CoTaskMemAlloc 分配，取走后由调用方释放
		uint length;
		byte* data;
		WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint*, byte**, int>)WinRTInterop.Slot(provider, 6))(provider, &length, &data));
		try
		{
			return new ReadOnlySpan<byte>(data, checked((int)length)).ToArray();
		}
		finally
		{
			Marshal.FreeCoTaskMem((nint)data);
		}
	}

	public override void Dispose()
	{
		WinRTInterop.Release(ref _frame);
		base.Dispose();
	}
}

/// <summary>
/// Windows.Data.Pdf.PdfDocument。
/// </summary>
internal sealed class WinRTPdfDocument : WinRTObject
{
	static readonly Guid IID_IPdfDocumentStatics = new("433a0b5f-c007-4788-90f2-08143d922599");
	// AsyncOperationCompletedHandler<PdfDocument>
	static readonly Guid DocumentHandler = new("8d4950b3-629d-5d7d-84cc-04c0dcf7942b");

	WinRTPdfDocument(nint document) : base(document, false)
	{
	}

	public static async Task<WinRTPdfDocument> LoadAsync(WinRTStream stream)
	{
		var operation = Load(stream);
		return new(await WinRTInterop.ResultAsync(operation, DocumentHandler));
	}

	static unsafe nint Load(WinRTStream stream)
	{
		var statics = WinRTInterop.Factory("Windows.Data.Pdf.PdfDocument", IID_IPdfDocumentStatics);
		try
		{
			// IPdfDocumentStatics：8 LoadFromStreamAsync(IRandomAccessStream)
			nint operation;
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, nint, nint*, int>)WinRTInterop.Slot(statics, 8))(statics, stream.Pointer, &operation));
			return operation;
		}
		finally
		{
			Marshal.Release(statics);
		}
	}

	/// <summary>
	/// IPdfDocument：7 get_PageCount。
	/// </summary>
	public unsafe uint PageCount
	{
		get
		{
			uint count;
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint*, int>)WinRTInterop.Slot(Pointer, 7))(Pointer, &count));
			return count;
		}
	}

	/// <summary>
	/// IPdfDocument：6 GetPage。
	/// </summary>
	public unsafe WinRTPdfPage GetPage(uint index)
	{
		nint page;
		WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint, nint*, int>)WinRTInterop.Slot(Pointer, 6))(Pointer, index, &page));
		return new(page);
	}
}

/// <summary>
/// Windows.Data.Pdf.PdfPage。
/// </summary>
internal sealed class WinRTPdfPage(nint page) : WinRTObject(page, true)
{
	static readonly Guid IID_IPdfPageRenderOptions = new("3c98056f-b7cf-4c29-9a04-52d90267f425");

	/// <summary>
	/// IPdfPage：10 get_Size，Windows.Foundation.Size 是两个 float。
	/// </summary>
	public unsafe (float Width, float Height) Size
	{
		get
		{
			float* size = stackalloc float[2];
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, float*, int>)WinRTInterop.Slot(Pointer, 10))(Pointer, size));
			return (size[0], size[1]);
		}
	}

	/// <summary>
	/// 按目标像素尺寸渲染到流里，编码格式用系统默认。
	/// </summary>
	public Task RenderAsync(WinRTStream output, uint width, uint height) => WinRTInterop.ActionAsync(Render(output, width, height));

	unsafe nint Render(WinRTStream output, uint width, uint height)
	{
		var options = WinRTInterop.Activate("Windows.Data.Pdf.PdfPageRenderOptions", IID_IPdfPageRenderOptions);
		try
		{
			// IPdfPageRenderOptions：9 put_DestinationWidth，11 put_DestinationHeight
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint, int>)WinRTInterop.Slot(options, 9))(options, width));
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, uint, int>)WinRTInterop.Slot(options, 11))(options, height));
			// IPdfPage：7 RenderWithOptionsToStreamAsync(IRandomAccessStream, PdfPageRenderOptions)
			nint action;
			WinRTInterop.Check(((delegate* unmanaged[Stdcall]<nint, nint, nint, nint*, int>)WinRTInterop.Slot(Pointer, 7))(Pointer, output.Pointer, options, &action));
			return action;
		}
		finally
		{
			Marshal.Release(options);
		}
	}
}

/// <summary>
/// 各种完成回调（AsyncOperationCompletedHandler&lt;T&gt;、AsyncActionCompletedHandler）的虚表都是 IUnknown 加 Invoke(IAsyncInfo*, AsyncStatus)。
/// 接口自身的 IID 用 AsyncActionCompletedHandler 的，其他 IID 由 WinRTCompletion 的 ICustomQueryInterface 应答。
/// </summary>
[ComVisible(true), Guid("a4ed5c81-76c9-40bd-8be6-b1d90fb20ae7"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWinRTCompletedHandler
{
	[PreserveSig]
	int Invoke(nint info, int status);
}

/// <summary>
/// 异步操作的完成回调。系统可能在任意线程回调；.NET 的 COM 包装本身是灵活对象（应答 IAgileObject），不切回原线程。
/// </summary>
[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public sealed class WinRTCompletion : IWinRTCompletedHandler, ICustomQueryInterface
{
	internal static readonly Guid ActionHandler = new("a4ed5c81-76c9-40bd-8be6-b1d90fb20ae7");
	readonly Guid _iid;
	readonly TaskCompletionSource<int> _status = new(TaskCreationOptions.RunContinuationsAsynchronously);

	internal WinRTCompletion(Guid iid)
	{
		_iid = iid;
	}

	internal Task<int> Task => _status.Task;

	public int Invoke(nint info, int status)
	{
		_status.TrySetResult(status);
		return 0;
	}

	public CustomQueryInterfaceResult GetInterface(ref Guid iid, out nint pointer)
	{
		if (iid == _iid)
		{
			pointer = Marshal.GetComInterfaceForObject(this, typeof(IWinRTCompletedHandler), CustomQueryInterfaceMode.Ignore);
			return CustomQueryInterfaceResult.Handled;
		}
		pointer = 0;
		return CustomQueryInterfaceResult.NotHandled;
	}
}

/// <summary>
/// COM 的 IStream（含 ISequentialStream 的 Read、Write），参数都按指针传递，读取时不经托管数组中转。
/// </summary>
[ComVisible(true), Guid("0000000c-0000-0000-c000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IFileReadStream
{
	[PreserveSig]
	int Read(nint buffer, uint count, nint read);

	[PreserveSig]
	int Write(nint buffer, uint count, nint written);

	[PreserveSig]
	int Seek(long move, int origin, nint position);

	[PreserveSig]
	int SetSize(ulong size);

	[PreserveSig]
	int CopyTo(nint target, ulong count, nint read, nint written);

	[PreserveSig]
	int Commit(int flags);

	[PreserveSig]
	int Revert();

	[PreserveSig]
	int LockRegion(ulong offset, ulong count, int type);

	[PreserveSig]
	int UnlockRegion(ulong offset, ulong count, int type);

	[PreserveSig]
	int Stat(nint stat, int flags);

	[PreserveSig]
	int Clone(out nint stream);
}

/// <summary>
/// 已打开文件句柄上的只读 IStream。按位置读（RandomAccess），各个克隆自带读取位置，不改动句柄的文件指针。
/// 句柄由调用方持有和关闭；关闭后系统组件再来读只会得到错误码，不会读到别的文件。
/// </summary>
[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public sealed unsafe class FileReadStream : IFileReadStream, ICustomQueryInterface
{
	static readonly Guid IID_ISequentialStream = new("0c733a30-2a1c-11ce-ade5-00aa0044773d");
	const int E_NOTIMPL = unchecked((int)0x80004001);
	const int E_FAIL = unchecked((int)0x80004005);
	const int STG_E_INVALIDFUNCTION = unchecked((int)0x80030001);
	const int STG_E_ACCESSDENIED = unchecked((int)0x80030005);

	readonly SafeFileHandle _handle;
	readonly long _length;
	readonly Lock _sync = new();
	long _position;

	internal FileReadStream(SafeFileHandle handle, long length, long position = 0)
	{
		_handle = handle;
		_length = length;
		_position = position;
	}

	/// <summary>
	/// 和 STATSTG 的布局相同（x64 下 80 字节）。
	/// </summary>
	[StructLayout(LayoutKind.Sequential)]
	struct StreamStat
	{
		public nint Name;
		public uint Type;
		public ulong Size;
		public long Modified;
		public long Created;
		public long Accessed;
		public uint Mode;
		public uint Locks;
		public Guid Class;
		public uint State;
		public uint Reserved;
	}

	public int Read(nint buffer, uint count, nint read)
	{
		try
		{
			int total = 0;
			lock (_sync)
			{
				while (total < count && _position < _length)
				{
					int want = (int)Math.Min(count - (uint)total, Math.Min(int.MaxValue, _length - _position));
					int got = RandomAccess.Read(_handle, new Span<byte>((byte*)buffer + total, want), _position);
					if (got <= 0)
					{
						break;
					}
					total += got;
					_position += got;
				}
			}
			if (read != 0)
			{
				*(uint*)read = (uint)total;
			}
			return 0;
		}
		catch (Exception ex)
		{
			return ex.HResult < 0 ? ex.HResult : E_FAIL;
		}
	}

	public int Write(nint buffer, uint count, nint written) => STG_E_ACCESSDENIED;

	public int Seek(long move, int origin, nint position)
	{
		lock (_sync)
		{
			// STREAM_SEEK_SET、STREAM_SEEK_CUR、STREAM_SEEK_END
			long target = origin switch
			{
				0 => move,
				1 => _position + move,
				2 => _length + move,
				_ => -1,
			};
			if (target < 0)
			{
				return STG_E_INVALIDFUNCTION;
			}
			_position = target;
			if (position != 0)
			{
				*(long*)position = target;
			}
			return 0;
		}
	}

	public int SetSize(ulong size) => STG_E_ACCESSDENIED;

	public int CopyTo(nint target, ulong count, nint read, nint written) => E_NOTIMPL;

	public int Commit(int flags) => 0;

	public int Revert() => 0;

	public int LockRegion(ulong offset, ulong count, int type) => STG_E_INVALIDFUNCTION;

	public int UnlockRegion(ulong offset, ulong count, int type) => STG_E_INVALIDFUNCTION;

	public int Stat(nint stat, int flags)
	{
		// 不给名称；STGTY_STREAM，grfMode 为 STGM_READ（0）
		*(StreamStat*)stat = new StreamStat { Type = 2, Size = (ulong)_length };
		return 0;
	}

	public int Clone(out nint stream)
	{
		long position;
		lock (_sync)
		{
			position = _position;
		}
		stream = Marshal.GetComInterfaceForObject(new FileReadStream(_handle, _length, position), typeof(IFileReadStream));
		return 0;
	}

	public CustomQueryInterfaceResult GetInterface(ref Guid iid, out nint pointer)
	{
		if (iid == IID_ISequentialStream)
		{
			pointer = Marshal.GetComInterfaceForObject(this, typeof(IFileReadStream), CustomQueryInterfaceMode.Ignore);
			return CustomQueryInterfaceResult.Handled;
		}
		pointer = 0;
		return CustomQueryInterfaceResult.NotHandled;
	}
}
