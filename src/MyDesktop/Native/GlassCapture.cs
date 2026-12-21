using System.Runtime.InteropServices;

namespace MyDesktop.Native;

/// <summary>
/// 选定的显示器只在本次运行有效，不能序列化进样式或备份。非显示器项仅供进程内合成测试。
/// </summary>
internal sealed record GlassSource(nint Handle, bool Monitor, int Left, int Top, int Width, int Height, uint Process, bool Hdr)
{
	public RECT Bounds => new(Left, Top, Left + Width, Top + Height);
	public bool Borderless { get; init; }
	public bool RequireBorderless { get; init; }
	public bool AllowsSession(bool applied) => !RequireBorderless || Borderless && applied;
	public GlassSource ForLookup() => this with { Hdr = false, Borderless = false, RequireBorderless = false };

}

internal enum GlassCaptureStage
{
	Source, Platform, Item, Size, Device, Pool, Session, Cursor, Exclusion, Texture, Start, FirstFrame, Frame,
}

internal sealed unsafe partial class GlassDevice
{
	// 每个显示器独占工作纹理。只有当前绘制批次才绑定到着色器，不能把上一屏的视图留给下一屏。
	readonly Dictionary<GlassImage, (nint View, bool Hdr)> _displays = new(ReferenceEqualityComparer.Instance);
	GlassImage? _live;
	nint _liveView;
	bool _liveHdr;
	bool _monitorSource;

	public void UseLive(GlassImage? image, nint view, bool hdr, bool monitor = false)
	{
		_live = image;
		_liveView = view;
		_liveHdr = hdr;
		_monitorSource = monitor;
	}

	/// <summary>
	/// WinRT 帧池和 D3D11 纹理均归渲染线程所有。帧先在显存内复制，归还帧池后才绘制各分区。
	/// ABI 见 Windows SDK 的 windows.graphics.capture.h 和 windows.graphics.capture.interop.h。
	/// </summary>
	internal sealed class Capture : IDisposable
	{
		[DllImport("combase.dll")]
		static extern int RoInitialize(int type);

		[DllImport("combase.dll")]
		static extern void RoUninitialize();

		[DllImport("combase.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
		static extern int WindowsCreateString(string text, int length, out nint handle);

		[DllImport("combase.dll")]
		static extern int WindowsDeleteString(nint handle);

		[DllImport("combase.dll")]
		static extern int RoGetActivationFactory(nint name, in Guid iid, out nint value);

		[DllImport("d3d11.dll")]
		static extern int CreateDirect3D11DeviceFromDXGIDevice(nint device, out nint value);

		[DllImport("windows.ui.dll")]
		static extern int GetWindowIdFromWindow(nint hwnd, out ulong id);

		readonly GlassDevice _owner;
		readonly int _format;
		readonly long _size;
		bool _initialized;
		nint _device;
		nint _item;
		nint _pool;
		nint _session;
		nint _display;
		nint _texture;
		nint _view;
		ulong _iteration;
		nint[] _excluded = [];
		// 检查是否有新画面时先取出、尚未复制的一帧，下一次 Update 优先使用。
		nint _held;
		// IGraphicsCaptureSession5，用来限制系统出帧的最小间隔。旧系统没有时为 0。
		nint _rate;
		long _defaultRate;
		long _rateTicks;
		// 上次实际复制的可见块和时刻。可见块不变、新帧的变化又都在块外时，不必再复制和重绘。
		RECT[] _copied = [];
		long _copiedAt;
		public GlassSource Source { get; }
		public GlassImage Image { get; }
		public bool Ready { get; private set; }
		public bool Borderless { get; }
		public long FrameTime { get; private set; }

		static nint Factory(string name, Guid iid)
		{
			Check(WindowsCreateString(name, name.Length, out var str));
			try
			{
				Check(RoGetActivationFactory(str, in iid, out nint value));
				return value;
			}
			finally
			{
				WindowsDeleteString(str);
			}
		}

		static nint Query(nint value, Guid iid)
		{
			Check(Marshal.QueryInterface(value, in iid, out nint result));
			return result;
		}

		static void Close(ref nint value)
		{
			if (value == 0)
			{
				return;
			}
			Guid iid = new("30d5a829-7fa4-4026-83bb-d75bae4ea99e");
			if (Marshal.QueryInterface(value, in iid, out var closable) >= 0)
			{
				((delegate* unmanaged[Stdcall]<nint, int>)Slot(closable, 6))(closable);
				Release(ref closable);
			}
			Release(ref value);
		}

		// 确定取景范围后由界面线程调用。只请求 Borderless，不请求 Programmatic。
		internal static nint RequestBorderless()
		{
			var factory = Factory("Windows.Graphics.Capture.GraphicsCaptureAccess", new("743ed370-06ec-5040-a58a-901f0f757095"));
			try
			{
				nint operation;
				Check(((delegate* unmanaged[Stdcall]<nint, int, nint*, int>)Slot(factory, 6))(factory, 0, &operation));
				return operation;
			}
			finally
			{
				Release(ref factory);
			}
		}

		internal static bool? BorderlessResult(nint operation)
		{
			var info = Query(operation, new("00000036-0000-0000-c000-000000000046"));
			try
			{
				int status;
				Check(((delegate* unmanaged[Stdcall]<nint, int*, int>)Slot(info, 7))(info, &status));
				if (status == 0)
				{
					return null;
				}
				if (status != 1)
				{
					return false;
				}
				// IAsyncOperation<AppCapabilityAccessStatus>.GetResults，只有 Allowed 才允许请求去掉边框。
				int access;
				Check(((delegate* unmanaged[Stdcall]<nint, int*, int>)Slot(operation, 8))(operation, &access));
				return access == 4;
			}
			finally
			{
				Release(ref info);
			}
		}

		static bool TryRemoveBorder(nint session)
		{
			Guid iid = new("f2cdd966-22ae-5ea1-9596-3a289344c3be");
			if (Marshal.QueryInterface(session, in iid, out var options) < 0)
			{
				return false;
			}
			try
			{
				// IGraphicsCaptureSession3。系统可能忽略请求，读回本会话的设置。
				byte required = 1;
				return ((delegate* unmanaged[Stdcall]<nint, byte, int>)Slot(options, 7))(options, 0) >= 0
						&& ((delegate* unmanaged[Stdcall]<nint, byte*, int>)Slot(options, 6))(options, &required) >= 0 && required == 0;
			}
			finally
			{
				Release(ref options);
			}
		}

		public Capture(GlassDevice owner, GlassSource source, nint[] excluded, nint suppliedItem = 0, bool prepareOnly = false)
		{
			_owner = owner;
			Source = source;
			Image = new GlassImage(source.Left, source.Top, source.Width, source.Height, []);
			_format = source.Hdr ? 10 : Bgra8;
			_size = (long)source.Height << 32 | (uint)source.Width;
			var stage = GlassCaptureStage.Platform;
			nint interop = 0, poolFactory = 0, dxgi = 0, cursor = 0;
			try
			{
				Check(RoInitialize(1));
				_initialized = true;
				nint item;
				if (suppliedItem != 0)
				{
					// 独立图形测试使用进程内合成视觉对象，和真实窗口共用同一帧池。
					Marshal.AddRef(suppliedItem);
					item = suppliedItem;
				}
				else
				{
					interop = Factory("Windows.Graphics.Capture.GraphicsCaptureItem", new("3628e81b-3cac-4c60-b7f4-23ce0e0c3356"));
					Guid itemId = new("79c3f95b-31f7-4ec2-a464-632ef5d30760");
					if (!source.Monitor)
					{
						throw new InvalidOperationException("实时取景仅允许选择显示器");
					}
					var createItem = (delegate* unmanaged[Stdcall]<nint, nint, Guid*, nint*, int>)Slot(interop, 4);
					stage = GlassCaptureStage.Item;
					Check(createItem(interop, source.Handle, &itemId, &item));
				}
				_item = item;
				stage = GlassCaptureStage.Size;
				CheckSize(item, 7);
				stage = GlassCaptureStage.Device;
				dxgi = Query(owner._device, new("54ec77fa-1377-44e6-8c32-88fd5f44c84c"));
				Check(CreateDirect3D11DeviceFromDXGIDevice(dxgi, out var inspectable));
				try
				{
					_device = Query(inspectable, new("a37624ab-8d5f-4650-9d3e-9eae3d9bc670"));
				}
				finally
				{
					Release(ref inspectable);
				}
				stage = GlassCaptureStage.Pool;
				poolFactory = Factory("Windows.Graphics.Capture.Direct3D11CaptureFramePool", new("589b103f-6bbc-5df5-a991-02e28b3b66d5"));
				var createPool = (delegate* unmanaged[Stdcall]<nint, nint, int, int, long, nint*, int>)Slot(poolFactory, 6);
				nint pool;
				Check(createPool(poolFactory, _device, _format, 2, _size, &pool));
				_pool = pool;
				stage = GlassCaptureStage.Session;
				nint session;
				Check(((delegate* unmanaged[Stdcall]<nint, nint, nint*, int>)Slot(pool, 10))(pool, item, &session));
				_session = session;
				Borderless = source.Borderless && TryRemoveBorder(session);
				// 系统可能允许申请但忽略设置。预览只在本会话读回成功时启动，避免额外触发带边框取景。
				if (!source.AllowsSession(Borderless))
				{
					throw new UnauthorizedAccessException("系统未允许本次预览无边框取景");
				}
				stage = GlassCaptureStage.Cursor;
				cursor = Query(session, new("2c39ae40-7d2e-5044-804e-8b6799d4cf9e"));
				Check(((delegate* unmanaged[Stdcall]<nint, byte, int>)Slot(cursor, 7))(cursor, 0));
				ConfigureUpdates(session);
				if (source.Monitor)
				{
					// 不能隔离本会话时不启动屏幕捕获，也不修改窗口的全局录屏属性。
					stage = GlassCaptureStage.Exclusion;
					_display = Query(session, new("bb91f61b-218a-587d-8580-2701a74c0525"));
					if (!prepareOnly)
					{
						SetExclusions(excluded);
					}
				}
				stage = GlassCaptureStage.Texture;
				var desc = new TextureDesc { Width = source.Width, Height = source.Height, Format = _format, Mips = 1, Layers = 1, Samples = 1, Bind = BindShaderResource };
				nint texture;
				Check(((delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(owner._device, 5))(owner._device, &desc, null, &texture));
				_texture = texture;
				_view = owner.CreateView(texture, 7);
				if (!prepareOnly)
				{
					stage = GlassCaptureStage.Start;
					Start();
				}
			}
			catch (Exception ex)
			{
				ex.Data[nameof(GlassCaptureStage)] = stage;
				Release(ref cursor);
				Release(ref dxgi);
				Release(ref poolFactory);
				Release(ref interop);
				Dispose();
				throw;
			}
			finally
			{
				Release(ref cursor);
				Release(ref dxgi);
				Release(ref poolFactory);
				Release(ref interop);
			}
		}

		/// <summary>
		/// Win11 24H2 起可以让系统随帧报告变化区域（画面仍完整提供），并限制出帧间隔。
		/// 旧系统没有这些接口时保持原来的取景方式。
		/// </summary>
		void ConfigureUpdates(nint session)
		{
			Guid dirtyId = new("ae99813c-c257-5759-8ed0-668c9b557ed4");
			if (Marshal.QueryInterface(session, in dirtyId, out var dirty) >= 0)
			{
				// IGraphicsCaptureSession4.put_DirtyRegionMode(ReportOnly)
				((delegate* unmanaged[Stdcall]<nint, int, int>)Slot(dirty, 7))(dirty, 0);
				Release(ref dirty);
			}
			Guid rateId = new("67c0ea62-1f85-5061-925a-239be0ac09cb");
			if (Marshal.QueryInterface(session, in rateId, out var rate) >= 0)
			{
				long current;
				// IGraphicsCaptureSession5.get_MinUpdateInterval。记下系统默认值，取消限制时写回它。
				if (((delegate* unmanaged[Stdcall]<nint, long*, int>)Slot(rate, 6))(rate, &current) >= 0)
				{
					_rate = rate;
					_defaultRate = _rateTicks = current;
				}
				else
				{
					Release(ref rate);
				}
			}
		}

		/// <summary>
		/// 让系统出帧间隔不短于 milliseconds，0 表示恢复系统默认。只在数值变化时调用系统接口。
		/// </summary>
		public void LimitRate(int milliseconds)
		{
			long ticks = milliseconds > 0 ? milliseconds * 10000L : _defaultRate;
			if (_rate == 0 || ticks == _rateTicks)
			{
				return;
			}
			_rateTicks = ticks;
			// IGraphicsCaptureSession5.put_MinUpdateInterval。系统拒绝时保持原频率，不影响取景。
			((delegate* unmanaged[Stdcall]<nint, long, int>)Slot(_rate, 7))(_rate, ticks);
		}

		/// <summary>
		/// 帧里变化的区域是否都落在 areas（屏幕坐标）之外。系统不报告变化区域、报告为空或数量过多时按有变化处理。
		/// </summary>
		bool ChangesOutside(nint frame, List<RECT> areas)
		{
			Guid frameId = new("37869cfa-2b48-5ebf-9afb-dffd805defdb");
			if (Marshal.QueryInterface(frame, in frameId, out var revision) < 0)
			{
				return false;
			}
			nint view = 0;
			try
			{
				// IDirect3D11CaptureFrame2.get_DirtyRegions，返回 IVectorView<RectInt32>。
				if (((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(revision, 6))(revision, &view) < 0 || view == 0)
				{
					return false;
				}
				uint count;
				if (((delegate* unmanaged[Stdcall]<nint, uint*, int>)Slot(view, 7))(view, &count) < 0 || count is 0 or > 64)
				{
					return false;
				}
				int* rect = stackalloc int[4];
				for (uint index = 0; index < count; index++)
				{
					if (((delegate* unmanaged[Stdcall]<nint, uint, int*, int>)Slot(view, 6))(view, index, rect) < 0)
					{
						return false;
					}
					// 变化区域相对于所取的显示器，换算到屏幕坐标再比较。
					var changed = new RECT(rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]).Offset(Source.Left, Source.Top);
					foreach (var area in areas)
					{
						if (changed.IntersectsWith(area))
						{
							return false;
						}
					}
				}
				return true;
			}
			finally
			{
				Release(ref view);
				Release(ref revision);
			}
		}

		/// <summary>
		/// 是否有与 areas（屏幕坐标）相关的新帧。变化都在 areas 之外的帧直接还给帧池：纹理里这些范围的像素与它一致。
		/// 相关的帧留到下一次 Update 使用。
		/// </summary>
		public bool HasNews(List<RECT> areas)
		{
			for (int i = 0; i < 2; ++i)
			{
				if (_held == 0)
				{
					nint frame;
					Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(_pool, 7))(_pool, &frame));
					if (frame == 0)
					{
						return false;
					}
					_held = frame;
				}
				if (!Ready || !ChangesOutside(_held, areas))
				{
					return true;
				}
				Close(ref _held);
			}
			return false;
		}

		static bool Same(List<RECT> visible, RECT[] copied)
		{
			if (visible.Count != copied.Length)
			{
				return false;
			}
			for (int i = 0; i < copied.Length; i++)
			{
				var a = visible[i];
				var b = copied[i];
				if (a.Left != b.Left || a.Top != b.Top || a.Right != b.Right || a.Bottom != b.Bottom)
				{
					return false;
				}
			}
			return true;
		}

		// 预热只准备帧池、会话和工作纹理。实际进入后核实排除名单，才允许系统开始供帧。
		public void Start()
		{
			if (Source.Monitor && _excluded.Length == 0)
			{
				throw new InvalidOperationException("未核实取景窗口排除名单");
			}
			Check(((delegate* unmanaged[Stdcall]<nint, int>)Slot(_session, 6))(_session));
		}

		bool CheckSize(nint obj, int slot)
		{
			long size;
			Check(((delegate* unmanaged[Stdcall]<nint, long*, int>)Slot(obj, slot))(obj, &size));
			// 创建项的首个尺寸可能尚未就绪，允许等待有效帧。已运行的源变为零则立即失效。
			if (size == 0 && !Ready)
			{
				return false;
			}
			if (size != _size)
			{
				throw new InvalidDataException($"取景尺寸变化，期望 {Source.Width}×{Source.Height}，收到 {(uint)size}×{size >> 32}");
			}
			return true;
		}

		void VerifyExclusions(ulong[] ids)
		{
			nint view;
			Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(_display, 7))(_display, &view));
			if (view == 0)
			{
				throw new InvalidDataException("无法确认取景窗口排除列表");
			}
			try
			{
				uint count;
				Check(((delegate* unmanaged[Stdcall]<nint, uint*, int>)Slot(view, 7))(view, &count));
				var pending = ids.ToHashSet();
				for (uint index = 0; index < count; index++)
				{
					ulong id;
					Check(((delegate* unmanaged[Stdcall]<nint, uint, ulong*, int>)Slot(view, 6))(view, index, &id));
					pending.Remove(id);
				}
				if (pending.Count != 0)
				{
					throw new InvalidDataException("取景会话没有排除全部指定窗口");
				}
			}
			finally
			{
				Release(ref view);
			}
		}

		public void SetExclusions(ReadOnlySpan<nint> windows, bool force = false)
		{
			if (!Source.Monitor)
			{
				return;
			}
			if (windows.Length == 0)
			{
				throw new InvalidOperationException("没有可验证的排除窗口");
			}
			if (!force && _excluded.AsSpan().SequenceEqual(windows))
			{
				return;
			}
			var ids = new ulong[windows.Length];
			for (int i = 0; i < windows.Length; i++)
			{
				Check(GetWindowIdFromWindow(windows[i], out ids[i]));
			}
			nint list = Marshal.GetComInterfaceForObject(new WindowIds(ids), typeof(IWindowIds));
			try
			{
				ulong iteration;
				Check(((delegate* unmanaged[Stdcall]<nint, nint, ulong*, int>)Slot(_display, 6))(_display, list, &iteration));
				VerifyExclusions(ids);
				_iteration = iteration;
				_excluded = windows.ToArray();
				FrameTime = 0;
				Ready = false;
				_copied = [];
				_owner._displays.Remove(Image);
			}
			finally
			{
				Release(ref list);
			}
		}

		void CopyFrame(nint source, List<RECT>? visible)
		{
			var context = _owner._context;
			if (visible == null)
			{
				if (Source.Monitor)
				{
					throw new InvalidOperationException("显示器帧缺少可见区域");
				}
				((delegate* unmanaged[Stdcall]<nint, nint, nint, void>)Slot(context, 47))(context, _texture, source);
				return;
			}
			// ID3D11DeviceContext.CopySubresourceRegion。坐标相对于源显示器，保留原位置供分区共同取样。
			var copy = (delegate* unmanaged[Stdcall]<nint, nint, uint, uint, uint, uint, nint, uint, uint*, void>)Slot(context, 46);
			uint* box = stackalloc uint[6];
			foreach (var rect in visible)
			{
				var local = rect.Offset(-Source.Left, -Source.Top);
				if (local.Left < 0 || local.Top < 0 || local.Width <= 0 || local.Height <= 0 || local.Right > Source.Width || local.Bottom > Source.Height)
				{
					throw new InvalidDataException("取景裁剪超出授权显示器");
				}
				box[0] = (uint)local.Left;
				box[1] = (uint)local.Top;
				box[2] = 0;
				box[3] = (uint)local.Right;
				box[4] = (uint)local.Bottom;
				box[5] = 1;
				copy(context, _texture, 0, box[0], box[1], 0, source, 0, box);
			}
		}

		public bool Update(List<RECT>? visible = null)
		{
			bool changed = false;
			// 最多取双缓冲中的两帧，避免高帧率源持续占用渲染线程。
			for (int i = 0; i < 2; ++i)
			{
				nint frame = _held, revision = 0, surface = 0, access = 0, texture = 0;
				_held = 0;
				try
				{
					if (frame == 0)
					{
						Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(_pool, 7))(_pool, &frame));
						if (frame == 0)
						{
							break;
						}
					}
					if (Source.Monitor)
					{
						revision = Query(frame, new("71616dc8-fea5-5741-a3d8-591acc39a9ee"));
						ulong version;
						Check(((delegate* unmanaged[Stdcall]<nint, ulong*, int>)Slot(revision, 6))(revision, &version));
						if (version != _iteration)
						{
							_copiedAt = 0;
							continue;
						}
					}
					// SystemRelativeTime 以 100 纳秒计，和本机性能计数器同源。撤掉遮挡后不能复用之前排队的帧。
					long timestamp;
					Check(((delegate* unmanaged[Stdcall]<nint, long*, int>)Slot(frame, 7))(frame, &timestamp));
					if (timestamp <= 0 || timestamp < FrameTime || !CheckSize(frame, 8))
					{
						// 跳过的帧没有核对变化区域，下一帧必须完整复制。
						_copiedAt = 0;
						continue;
					}
					// 可见块和上次复制时相同、这一帧的变化又都在块外时，纹理里要用的像素已是最新，只更新帧时间。
					// 至少每秒完整复制一次，防止系统报告的变化区域不全时长时间显示旧画面。
					long now = Environment.TickCount64;
					if (Ready && visible != null && _copiedAt != 0 && now - _copiedAt < 1000 && Same(visible, _copied) && ChangesOutside(frame, visible))
					{
						FrameTime = timestamp;
						continue;
					}
					Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(frame, 6))(frame, &surface));
					access = Query(surface, new("a9b3d012-3df2-4ee3-b8d1-8695f457d3c1"));
					Guid textureId = new("6f15aaf2-d208-4e89-9ab4-489535d34f9c");
					Check(((delegate* unmanaged[Stdcall]<nint, Guid*, nint*, int>)Slot(access, 3))(access, &textureId, &texture));
					TextureDesc desc;
					((delegate* unmanaged[Stdcall]<nint, TextureDesc*, void>)Slot(texture, 10))(texture, &desc);
					if (desc.Width != Source.Width || desc.Height != Source.Height || desc.Format != _format)
					{
						throw new InvalidDataException("取景帧与目标纹理不一致");
					}
					CopyFrame(texture, visible);
					FrameTime = timestamp;
					Ready = changed = true;
					_copied = visible?.ToArray() ?? [];
					_copiedAt = now;
					if (Source.Monitor)
					{
						_owner._displays[Image] = (_view, Source.Hdr);
					}
					else
					{
						_owner.UseLive(Image, _view, Source.Hdr);
					}
				}
				finally
				{
					Release(ref texture);
					Release(ref access);
					Release(ref surface);
					Release(ref revision);
					Close(ref frame);
				}
			}
			return changed;
		}

		public void Dispose()
		{
			_owner._displays.Remove(Image);
			if (ReferenceEquals(_owner._live, Image))
			{
				_owner.UseLive(null, 0, false);
			}
			bool releaseTexture = _texture != 0;
			Close(ref _held);
			Release(ref _rate);
			Release(ref _display);
			Close(ref _session);
			Close(ref _pool);
			Release(ref _item);
			Close(ref _device);
			Release(ref _view);
			Release(ref _texture);
			if (releaseTexture && _owner._context != 0)
			{
				// 停止后可能长期没有下一次呈现。此时提交 D3D11 推迟的资源释放，不在逐帧路径刷新。
				((delegate* unmanaged[Stdcall]<nint, void>)Slot(_owner._context, 111))(_owner._context);
			}
			if (_initialized)
			{
				RoUninitialize();
				_initialized = false;
			}
		}
	}
}

// WinRT 的 IIterable<WindowId> 与 IIterator<WindowId>。保留 IInspectable 的三个槽，窗口标识为 UInt64。
[ComVisible(true), Guid("745698bf-22ad-5c0d-b0e0-07d35a1c9719"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWindowIds
{
	[PreserveSig] int GetIids(out int count, out nint values);
	[PreserveSig] int GetRuntimeClassName(out nint name);
	[PreserveSig] int GetTrustLevel(out int level);
	[PreserveSig] int First(out nint iterator);
}

[ComVisible(true), Guid("ba0a30a1-c082-5671-ac07-7aaa4f269670"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWindowIterator
{
	[PreserveSig] int GetIids(out int count, out nint values);
	[PreserveSig] int GetRuntimeClassName(out nint name);
	[PreserveSig] int GetTrustLevel(out int level);
	[PreserveSig] int Current(out ulong id);
	[PreserveSig] int HasCurrent(out byte has);
	[PreserveSig] int MoveNext(out byte has);
	[PreserveSig] int GetMany(uint capacity, nint buffer, out uint written);
}

[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public sealed class WindowIds(ulong[] values) : IWindowIds, IWindowIterator
{
	int _position;
	public int GetIids(out int count, out nint ids)
	{
		count = 0;
		ids = 0;
		return 0;
	}

	public int GetRuntimeClassName(out nint name)
	{
		name = 0;
		return 0;
	}

	public int GetTrustLevel(out int level)
	{
		level = 0;
		return 0;
	}

	public int First(out nint iterator)
	{
		iterator = Marshal.GetComInterfaceForObject(new WindowIds(values), typeof(IWindowIterator));
		return 0;
	}

	public int Current(out ulong id)
	{
		bool valid = _position < values.Length;
		id = valid ? values[_position] : 0;
		return valid ? 0 : unchecked((int)0x8000000b);
	}

	public int HasCurrent(out byte has)
	{
		has = (byte)(_position < values.Length ? 1 : 0);
		return 0;
	}

	public int MoveNext(out byte has)
	{
		if (_position < values.Length)
		{
			_position++;
		}
		return HasCurrent(out has);
	}

	public int GetMany(uint capacity, nint buffer, out uint written)
	{
		written = 0;
		while (written < capacity && _position < values.Length)
		{
			Marshal.WriteInt64(buffer, checked((int)written * 8), unchecked((long)values[_position++]));
			written++;
		}
		return 0;
	}
}
