using System.Diagnostics;
using System.Numerics;
using System.Runtime.InteropServices;
using MyDesktop.Models;

namespace MyDesktop.Native;

/// <summary>
/// 每张图的原点、尺寸和窗口参数均为物理像素。像素按 BGRA8、自上而下排列，交给渲染线程后只读。
/// </summary>
internal sealed record GlassImage(int Left, int Top, int Width, int Height, byte[] Pixels);

// 只缓存与上层相交的下层可见前景块。换源、换层或下层可见范围变化时重新核对。
internal readonly record struct GlassPanel(GlassImage Image, RECT[] Areas);
internal readonly record struct GlassSlice(nint Window, RECT Area, RECT Bounds);
internal sealed record GlassLayers(GlassSource Source, nint Fence, GlassSlice[] Slices);
// 各下层分区的图标和文字。每个分区在图中单独占一格，Patches 按从下到上的顺序列出各块，与下层玻璃逐层交替绘制。
internal sealed record GlassOverlay(GlassLayers Layers, RECT Area, GlassImage Image, GlassPatch[] Patches)
{
	// 沿用旧前景时对应的当前名单。
	public GlassLayers? Target { get; init; }
}
// Slice 是名单里的序号，Area 是要画的屏幕范围。整张图从 GlassOverlay.Area 移动 X、Y 后，这一块正好落在 Area 上。
internal readonly record struct GlassPatch(int Slice, RECT Area, int X, int Y);

internal readonly record struct GlassFrame(int Left, int Top, int Width, int Height, float Radius, float Scale, float Strength, float Softness,
		float Dispersion, float Shine, float PointerX, float PointerY, float Hover, GlassImage[] Screens)
{
	public GlassStyle? Style { get; init; }
	public GlassQuality? Quality { get; init; }
	public GlassMotionFrame Motion { get; init; }
	public float Margin { get; init; }
	// 使用实际接收输入的分区 HWND 判断前后关系，不能用始终在最下层的装饰窗口代替。
	public nint Fence { get; init; }
	// 标签页切换时前景句柄会变，共用的背景和整组窗口名单保持不变。
	public nint Backdrop { get; init; }
	// 预览的底层亚克力只在没有可用实时画面时透出。取景必须同时排除本窗、合成层和底层。
	public nint PreviewBase { get; init; }
	// 同一组设置窗口可共用取景，必须同时排除组内每个窗口的三层。
	public bool IsSettingsGlass { get; init; }
	public float FrostScale { get; init; }
	public nint[]? TabWindows { get; init; }
	public bool SuppressLive { get; init; }
	public RECT[]? LiveAreas { get; init; }
	public GlassPanel[]? Panels { get; init; }
	public bool Moving { get; init; }
	public RECT Bounds => new RECT(Left, Top, Left + Width, Top + Height).Inflate(-(int)Margin);
	public GlassOverlay? Overlay { get; init; }
	// 压在其他玻璃上面时的下层名单，以及合成所用的各层画面版本。下层重画或淡入淡出时版本变化，本区随之重画。
	public GlassLayers? Layers { get; init; }
	public long Below { get; init; }
	public float Ratio => FrostScale > 0 ? FrostScale : (Quality?.Percent ?? 100) * 0.01f;
	public GlassTransition Transition { get; init; }

	// 按即将提交给 GPU 的时刻插值。即使 WPF 正在排版、鼠标没有移动，仍能连续画到终点。
	public GlassFrame Resolve(long now, out bool running)
	{
		running = false;
		if (Transition == default || Style is not { } m)
		{
			return this;
		}
		var motion = Motion;
		float hover = Hover;
		float speed = m.Speed * 0.01f;
		if (Transition.TabStart != 0)
		{
			float t = Math.Clamp((float)Stopwatch.GetElapsedTime(Transition.TabStart, now).TotalSeconds * speed * 4, 0, 1);
			if (t < 1)
			{
				running = true;
				if (Transition.From != default && motion.Capsule != default && motion.State.Y > 0)
				{
					float ease = t * t * (3 - 2 * t);
					var tab = Vector4.Lerp(Transition.From, motion.Capsule, ease);
					float stretch = MathF.Sin(ease * MathF.PI) * 6 * Scale;
					tab += Transition.Vertical ? new Vector4(0, -stretch, 0, stretch) : new Vector4(-stretch, 0, stretch, 0);
					motion = motion with { Capsule = tab };
				}
				if (Transition.Previous != null)
				{
					m = m.BlendFrom(Transition.Previous, t);
				}
			}
		}
		if (Transition.Hover != default)
		{
			running |= Transition.Hover.Apply(now, m, Quality?.Motion ?? 2, ref motion, out hover);
		}
		int detail = Quality?.Motion ?? 2;
		running |= Transition.Clicks.Apply(now, m, detail, ref motion);
		if (Transition.Drag != default && detail == 2)
		{
			var drag = Transition.Drag.Sample(now, m);
			running |= drag != default;
			motion = motion with { Travel = new(drag.Offset * (m.Deform * 0.01f), motion.Travel.Z, motion.Travel.W) };
		}
		if (detail != 0 && (Transition.Flights.Active(now) || Transition.Landings.Active(now, m)))
		{
			motion = motion with { Flights = Transition.Flights, Landings = Transition.Landings, ClickTime = now };
			running = true;
		}
		if (Transition.SweepStart != 0 && m.HoverSweep > 0)
		{
			float t = Math.Max(0, (float)Stopwatch.GetElapsedTime(Transition.SweepStart, now).TotalSeconds * speed * 1.7f);
			if (t < 1)
			{
				running = true;
				motion = motion with { Travel = motion.Travel with { Z = t } };
			}
		}
		return this with
		{
			Transition = default, Motion = motion, Hover = hover, Style = m, Strength = m.Refraction * 0.01f,
			Softness = m.Softness, Dispersion = m.Dispersion * 0.01f, Shine = m.Shine * 0.01f,
		};
	}
}

internal readonly record struct GlassTransition(long TabStart, Vector4 From, bool Vertical, GlassStyle? Previous, long SweepStart)
{
	public GlassRipples Clicks { get; init; }
	public GlassHover Hover { get; init; }
	public GlassDrag Drag { get; init; }
	public GlassFlights Flights { get; init; }
	public GlassRipples Landings { get; init; }
}

/// <summary>
/// 设置窗口只在位置变化时提交位移。沿用分区的弹簧参数，由渲染线程按实际帧时刻推进，松手后自动停止。
/// </summary>
internal readonly record struct GlassDrag(long Start, Vector2 Offset, Vector2 Velocity)
{
	public GlassDrag Sample(long now, GlassStyle style)
	{
		if (Start == 0)
		{
			return default;
		}
		float remaining = (float)Stopwatch.GetElapsedTime(Start, now).TotalSeconds * (style.Speed * 0.01f);
		if (remaining >= 1.8f)
		{
			return default;
		}
		var offset = Offset;
		var velocity = Velocity;
		while (remaining > 0)
		{
			float step = Math.Min(remaining, 1f / 120);
			velocity += (-offset * (190 + style.Elasticity * 3) - velocity * (9 + style.Damping * 0.28f)) * step;
			offset += velocity * step;
			remaining -= step;
		}
		return offset.LengthSquared() < 0.0001f && velocity.LengthSquared() < 0.0004f ? default : new(now, offset, velocity);
	}

	public GlassDrag Move(Vector2 delta, long now, GlassStyle style)
	{
		// 贴靠或跨屏时的跳变不产生冲击。限制偏移，避免无外边距的设置窗口露出大块空白。
		if (delta.LengthSquared() >= 90000)
		{
			return default;
		}
		var drag = Sample(now, style);
		return new(now, Vector2.Clamp(drag.Offset - delta * (style.Inertia * 0.01f), new(-12), new(12)), drag.Velocity);
	}
}

/// <summary>
/// 移入时轮廓只弹起一次再归位，光照保留至移出。中途反向时继承当前位移、速度和光照。
/// </summary>
internal readonly record struct GlassHover(bool Over, long Start, float From, float Velocity, float LightFrom)
{
	public GlassHover Move(bool over, long now, GlassStyle style)
	{
		if (over == Over)
		{
			return this;
		}
		Sample(now, style, out float position, out float speed, out float light);
		return new(over, now, position, speed, light);
	}

	bool Sample(long now, GlassStyle style, out float position, out float speed, out float light)
	{
		const float peak = 0.2f;
		const float settle = 0.34f;
		float target = Over ? 1 : 0;
		float t = Math.Max(0, (float)Stopwatch.GetElapsedTime(Start, now).TotalSeconds * (style.Speed * 0.01f));
		float frequency = 14 + style.Elasticity * 0.08f;
		float decay = Over ? 7 + style.Damping * 0.05f : frequency;
		if (Start == 0 || t >= (Over ? peak + settle : 7 / decay))
		{
			position = speed = 0;
			light = target;
			return false;
		}
		float u = Math.Min(1, t / 0.16f);
		light = LightFrom + (target - LightFrom) * u * u * (3 - 2 * u);
		if (!Over && From == 0 && Velocity == 0)
		{
			position = speed = 0;
			return u < 1;
		}
		float offset = From - target;
		float v = Velocity + decay * offset;
		float envelope = MathF.Exp(-decay * t);
		float w = Over ? MathF.Sqrt(frequency * frequency - decay * decay) : 0;
		var (sin, cos) = MathF.SinCos(w * t);
		float travel = offset * cos + v * (w > 0 ? sin / w : t);
		position = Math.Clamp(target + envelope * travel, 0, 1.4f);
		speed = envelope * (v * cos - offset * w * sin - decay * travel);
		if (Over && t > peak)
		{
			// 保留第一下弹起的力度，随后用两端斜率为零的曲线收回。速度同步求导，途中移出不会再向外弹。
			float remaining = 1 - (t - peak) / settle;
			float weight = remaining * remaining * (3 - 2 * remaining);
			speed = speed * weight - position * 6 * remaining * (1 - remaining) / settle;
			position *= weight;
		}
		return true;
	}

	public bool Apply(long now, GlassStyle style, int motion, ref GlassMotionFrame frame, out float hover)
	{
		hover = 0;
		if (motion == 0)
		{
			return false;
		}
		bool active = Sample(now, style, out float position, out _, out hover);
		float lift = motion == 1 ? Math.Min(1, position) * 0.4f : position;
		frame = frame with { Elastic = frame.Elastic with { Y = lift } };
		return active;
	}
}

/// <summary>
/// 只在按下时生成新的落点快照。渲染线程和编辑器按各自的显示时刻采样，不改写在途波纹的起点或时间。
/// </summary>
internal readonly record struct GlassRipples
{
	// 点击和图标落点各保留一组，合并上传到 LiquidGlass.hlsl 的 mRipples。
	public const int Capacity = 12;
	const int BasicCapacity = 4;
	readonly record struct Hit(Vector2 Point, long Start, float Impact);
	readonly Hit[]? _hits;

	GlassRipples(Hit[] hits) => _hits = hits;

	static float Duration(GlassStyle style) => 1.38f - style.Decay * 0.005f;
	static float Age(long start, long now, GlassStyle style) =>
			Math.Max(0, (float)Stopwatch.GetElapsedTime(start, now).TotalSeconds * (style.Speed * 0.01f));

	public GlassRipples Press(Vector2 point, long now, GlassStyle style, int motion, float scale, float impact = 0)
	{
		if (motion == 0 || (impact > 0 ? style.Landing : style.Ripple) == 0)
		{
			return default;
		}
		int limit = motion == 1 ? BasicCapacity : Capacity;
		float duration = Duration(style);
		var old = _hits.AsSpan();
		// 同一点过密的脉冲合并到正在起势的波峰。时间从第一次按下算，持续连点也不会把波峰锁在原地。
		float near = 9 * scale;
		int count = 0;
		while (count < old.Length && count < limit)
		{
			float t = Age(old[count].Start, now, style);
			if (t >= duration)
			{
				break;
			}
			if (t < duration / limit && Vector2.DistanceSquared(old[count].Point, point) < near * near)
			{
				return this;
			}
			count++;
		}
		var hits = new Hit[Math.Min(count + 1, limit)];
		hits[0] = new Hit(point, now, impact);
		if (count < limit)
		{
			old[..count].CopyTo(hits.AsSpan(1));
		}
		else
		{
			// 多个位置交替连点时，保留最外层波峰，从时间最密的相邻波峰中腾出一个位置。
			int skip = count - 2;
			for (int i = skip - 1; i > 0; i--)
			{
				if (old[i - 1].Start - old[i + 1].Start < old[skip - 1].Start - old[skip + 1].Start)
				{
					skip = i;
				}
			}
			old[..skip].CopyTo(hits.AsSpan(1));
			old[(skip + 1)..count].CopyTo(hits.AsSpan(skip + 1));
		}
		return new GlassRipples(hits);
	}

	int Strength(GlassStyle style) => _hits is { Length: > 0 } && _hits[0].Impact > 0 ? style.Landing : style.Ripple;

	public bool Active(long now, GlassStyle style) =>
			_hits is { Length: > 0 } && Strength(style) > 0 && Age(_hits[0].Start, now, style) < Duration(style);

	static float Smooth(float x)
	{
		float t = Math.Clamp(x, 0, 1);
		return t * t * (3 - 2 * t);
	}

	public bool Apply(long now, GlassStyle style, int motion, ref GlassMotionFrame frame)
	{
		if (motion == 0 || !Active(now, style))
		{
			return false;
		}
		frame = frame with { Clicks = this, ClickTime = now };
		return true;
	}

	public int Sample(long now, GlassStyle style, int motion, Span<Vector4> destination)
	{
		if (_hits == null || motion == 0 || Strength(style) == 0)
		{
			return 0;
		}
		float duration = Duration(style);
		float gain = Strength(style) * (motion == 1 ? 0.007f : 0.0135f);
		float decay = 1.1f + style.Decay * 0.026f;
		int count = 0;
		foreach (var hit in _hits)
		{
			float t = Age(hit.Start, now, style);
			if (t >= duration || (motion == 1 && count >= BasicCapacity))
			{
				break;
			}
			// 每道波只受自身年龄和材质影响，不因下一次按下而提前衰减。
			float envelope = Smooth(t / 0.022f) * Smooth((duration - t) / (duration * 0.48f));
			destination[count++] = new Vector4(hit.Point, t, gain * envelope * MathF.Exp(-decay * t) * (hit.Impact > 0 ? hit.Impact : 1));
		}
		return count;
	}
}

internal readonly record struct GlassMotionFrame
{
	public Vector4 Travel { get; init; }
	public GlassRipples Clicks { get; init; }
	public long ClickTime { get; init; }
	public GlassFlights Flights { get; init; }
	public GlassRipples Landings { get; init; }
	public Vector4 Landing { get; init; }
	public Vector4 State { get; init; }
	public Vector4 Title { get; init; }
	public Vector4 Scroll { get; init; }
	public Vector4 Icon { get; init; }
	public Vector4 Glow { get; init; }
	public Vector4 Link { get; init; }
	public Vector4 Elastic { get; init; }
	public Vector4 Capsule { get; init; }
	public Vector4 Near { get; init; }
}

/// <summary>
/// D3D11 设备和各分区共享的绘制资源，只在同一渲染线程上操作。
/// 仅调用 Windows SDK 中 d3d11.h、dxgi1_2.h、dcomp.h 定义的接口，槽位从 IUnknown 的 0 开始。
/// </summary>
internal sealed unsafe partial class GlassDevice : IDisposable
{
	const int Bgra8 = 87;
	const int BaseConstantCount = 120;
	const int ConstantCount = BaseConstantCount + 8 * GlassRipples.Capacity + 8 * GlassFlights.Capacity;
	const int TriangleList = 4;
	const int BindConstantBuffer = 4;
	const int BindShaderResource = 8;

	nint _device;
	nint _context;
	nint _factory;
	nint _composition;
	nint _vertex;
	nint _pixel;
	nint _frost;
	nint _constants;
	nint _sampler;
	readonly Dictionary<GlassImage, nint> _textures = new(ReferenceEqualityComparer.Instance);

	[DllImport("d3d11.dll")]
	static extern int D3D11CreateDevice(nint adapter, int type, nint software, int flags, nint levels, int count, int sdk, out nint device, out int level, out nint context);

	[DllImport("dcomp.dll")]
	static extern int DCompositionCreateDevice(nint dxgi, in Guid iid, out nint device);

	[StructLayout(LayoutKind.Sequential)]
	struct TextureDesc
	{
		public int Width, Height, Mips, Layers, Format, Samples, Quality, Usage, Bind, Cpu, Misc;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct SamplerDesc
	{
		public int Filter, U, V, W;
		public float Bias;
		public int Anisotropy, Comparison;
		public float R, G, B, A, MinLod, MaxLod;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct SwapDesc
	{
		public int Width, Height, Format, Stereo, Samples, Quality, Usage, Buffers, Scaling, Effect, Alpha, Flags;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct InitialData
	{
		public byte* Data;
		public int Pitch, Slice;
	}

	static void* Slot(nint obj, int index) => (*(void***)obj)[index];

	static void Check(int result) => Marshal.ThrowExceptionForHR(result, -1);

	static void Release(ref nint obj)
	{
		if (obj != 0)
		{
			Marshal.Release(obj);
			obj = 0;
		}
	}

	public GlassDevice()
	{
		nint dxgi = 0, adapter = 0, factory = 0;
		try
		{
			// 硬件驱动、BGRA 支持、D3D11_SDK_VERSION。设备不满足要求时交给界面降级。
			Check(D3D11CreateDevice(0, 1, 0, 0x20, 0, 0, 7, out _device, out int level, out _context));
			if (level < 0xa000)
			{
				throw new NotSupportedException("液态玻璃需要 Direct3D 功能级别 10.0 或更高");
			}
			Guid dxgiId = new("54ec77fa-1377-44e6-8c32-88fd5f44c84c");
			Check(Marshal.QueryInterface(_device, in dxgiId, out dxgi));
			// IDXGIDevice.GetAdapter、IDXGIObject.GetParent，必须从同一适配器取得工厂。
			Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(dxgi, 7))(dxgi, &adapter));
			Guid factoryId = new("50c83a1c-e072-4c48-87b0-3630fa36a6d0");
			Check(((delegate* unmanaged[Stdcall]<nint, Guid*, nint*, int>)Slot(adapter, 6))(adapter, &factoryId, &factory));
			_factory = factory;
			Check(DCompositionCreateDevice(dxgi, new Guid("c37ea93a-e7aa-450d-b16f-9746cb0407f3"), out _composition));
			_vertex = Shader("LiquidGlass.vs", 12);
			_pixel = Shader("LiquidGlass.ps", 15);

			// D3D11_BUFFER_DESC，与 LiquidGlass.hlsl 中的常量缓冲按 float4 对齐。
			int* desc = stackalloc int[6] { ConstantCount * sizeof(float), 0, BindConstantBuffer, 0, 0, 0 };
			nint buffer;
			Check(((delegate* unmanaged[Stdcall]<nint, int*, void*, nint*, int>)Slot(_device, 3))(_device, desc, null, &buffer));
			_constants = buffer;
			// 双线性采样，屏幕边缘镜像延拓。
			var samplerDesc = new SamplerDesc { Filter = 0x15, U = 2, V = 2, W = 2, Anisotropy = 1, Comparison = 1, MaxLod = float.MaxValue };
			nint sampler;
			Check(((delegate* unmanaged[Stdcall]<nint, SamplerDesc*, nint*, int>)Slot(_device, 23))(_device, &samplerDesc, &sampler));
			_sampler = sampler;
		}
		catch
		{
			Dispose();
			throw;
		}
		finally
		{
			Release(ref adapter);
			Release(ref dxgi);
		}
	}

	nint Shader(string resource, int slot)
	{
		using var stream = typeof(GlassDevice).Assembly.GetManifestResourceStream(resource) ?? throw new InvalidDataException(resource);
		var bytes = new byte[checked((int)stream.Length)];
		stream.ReadExactly(bytes);
		nint result;
		fixed (byte* code = bytes)
		{
			Check(((delegate* unmanaged[Stdcall]<nint, byte*, nuint, nint, nint*, int>)Slot(_device, slot))(_device, code, (nuint)bytes.Length, 0, &result));
		}
		return result;
	}

	nint Texture(GlassImage image)
	{
		if (ReferenceEquals(image, _live))
		{
			return _liveView;
		}
		if (_textures.TryGetValue(image, out var cached))
		{
			return cached;
		}
		if (image.Width <= 0 || image.Height <= 0 || image.Pixels.Length != checked(image.Width * image.Height * 4))
		{
			throw new InvalidDataException("液态玻璃背景的像素尺寸不匹配");
		}
		var desc = new TextureDesc { Width = image.Width, Height = image.Height, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Usage = 1, Bind = BindShaderResource };
		nint texture = 0;
		try
		{
			fixed (byte* pixels = image.Pixels)
			{
				var data = new InitialData { Data = pixels, Pitch = image.Width * 4 };
				Check(((delegate* unmanaged[Stdcall]<nint, TextureDesc*, InitialData*, nint*, int>)Slot(_device, 5))(_device, &desc, &data, &texture));
			}
			nint view = CreateView(texture, 7);
			_textures.Add(image, view);
			return view;
		}
		finally
		{
			Release(ref texture);
		}
	}

	nint CreateView(nint resource, int slot)
	{
		nint view;
		Check(((delegate* unmanaged[Stdcall]<nint, nint, void*, nint*, int>)Slot(_device, slot))(_device, resource, null, &view));
		return view;
	}

	public void RetainTextures(HashSet<GlassImage> used)
	{
		foreach (var (image, view) in _textures)
		{
			if (!used.Contains(image))
			{
				_textures.Remove(image);
				Marshal.Release(view);
			}
		}
	}

	void Bind(int slot, nint obj, int index = 0)
	{
		((delegate* unmanaged[Stdcall]<nint, int, int, nint*, void>)Slot(_context, slot))(_context, index, 1, &obj);
	}

	void SetTarget(nint target)
	{
		((delegate* unmanaged[Stdcall]<nint, int, nint*, nint, void>)Slot(_context, 33))(_context, 1, &target, 0);
	}

	void Draw(nint target, GlassFrame frame, Stack? stack = null)
	{
		_stack = stack is { Ready: true } ? stack : null;
		SetTarget(target);
		try
		{
			float* clear = stackalloc float[4] { 0, 0, 0, 0 };
			((delegate* unmanaged[Stdcall]<nint, nint, float*, void>)Slot(_context, 50))(_context, target, clear);
			((delegate* unmanaged[Stdcall]<nint, int, void>)Slot(_context, 24))(_context, TriangleList);
			((delegate* unmanaged[Stdcall]<nint, nint, nint, int, void>)Slot(_context, 11))(_context, _vertex, 0, 0);
			if (frame.FrostScale > 0 && _frost == 0)
			{
				_frost = Shader("Frosted.ps", 15);
			}
			var pixel = frame.FrostScale > 0 ? _frost : _pixel;
			((delegate* unmanaged[Stdcall]<nint, nint, nint, int, void>)Slot(_context, 9))(_context, pixel, 0, 0);
			Bind(10, _sampler);
			Bind(16, _constants);
			// 大多数窗口只涉及一屏，保持原有的单纹理快速路径。
			if (frame.Panels is { Length: 1 } one && _displays.TryGetValue(one[0].Image, out var binding))
			{
				UseLive(one[0].Image, binding.View, binding.Hdr, true);
			}
			// 整窗处于取景范围时只画可见块。避开先画整窗静态效果再覆盖的重复工作。
			if (!frame.SuppressLive && frame.LiveAreas != null && _live is { } display
					&& frame.Left >= display.Left && frame.Top >= display.Top && frame.Left + frame.Width <= display.Left + display.Width
					&& frame.Top + frame.Height <= display.Top + display.Height)
			{
				DrawVisible(frame, display, frame.LiveAreas);
				return;
			}
			// 跨屏窗口可能只有一侧有静态壁纸，先为未覆盖区域画透明反光。单一纹理覆盖全窗时跳过这遍。
			bool covered = false;
			foreach (var screen in frame.Screens)
			{
				if (screen.Left <= frame.Left && screen.Top <= frame.Top && screen.Left + screen.Width >= frame.Left + frame.Width
						&& screen.Top + screen.Height >= frame.Top + frame.Height)
				{
					covered = true;
					break;
				}
			}
			if (!covered)
			{
				DrawBase(frame, null, 0, 0, frame.Width, frame.Height);
			}
			// 静态底图只补足缺少实时纹理的区域。
			for (int index = 0; index <= frame.Screens.Length; index++)
			{
				var image = index < frame.Screens.Length ? frame.Screens[index] : frame.SuppressLive ? null : _live;
				if (image == null)
				{
					break;
				}
				if (ReferenceEquals(image, _live) && frame.LiveAreas != null)
				{
					DrawVisible(frame, image, frame.LiveAreas);
					continue;
				}
				int x = image.Left - frame.Left, y = image.Top - frame.Top;
				int left = Math.Max(0, x), top = Math.Max(0, y);
				int width = Math.Min(frame.Width, x + image.Width) - left;
				int height = Math.Min(frame.Height, y + image.Height) - top;
				// 只有外投影跨入取景屏时保持静态底色，避免在空采样区间读到旁边窗口。
				if (ReferenceEquals(image, _live) && _monitorSource
						&& (left >= frame.Width - frame.Margin || top >= frame.Height - frame.Margin || left + width <= frame.Margin || top + height <= frame.Margin))
				{
					continue;
				}
				if (width > 0 && height > 0)
				{
					DrawBase(frame, image, left, top, width, height);
				}
			}
			if (!frame.SuppressLive && frame.Panels is { Length: > 1 } panels)
			{
				foreach (var panel in panels)
				{
					if (_displays.TryGetValue(panel.Image, out var texture))
					{
						UseLive(panel.Image, texture.View, texture.Hdr, true);
						DrawVisible(frame, panel.Image, panel.Areas);
					}
				}
			}
		}
		finally
		{
			if (frame.Panels != null)
			{
				UseLive(null, 0, false);
			}
			_stack = null;
			Bind(8, 0);
			Bind(8, 0, 1);
			SetTarget(0);
		}
	}

	// 跨屏时只在取景范围之外补静态底图，不能在被挡区域先跑一遍完整的玻璃着色器。
	void DrawBase(GlassFrame frame, GlassImage? image, int x, int y, int width, int height, int start = 0)
	{
		// 逐屏减去已接管的物理矩形。横排、竖排和不规则排列都不依赖主屏原点。
		int right = x + width, bottom = y + height;
		if (!frame.SuppressLive)
		{
			int count = frame.Panels?.Length ?? (frame.LiveAreas != null && _live != null ? 1 : 0);
			for (int i = start; i < count; i++)
			{
				var display = frame.Panels == null ? _live! : frame.Panels[i].Image;
				if (frame.Panels != null && !_displays.ContainsKey(display))
				{
					continue;
				}
				int top = Math.Max(y, display.Top - frame.Top);
				int end = Math.Min(bottom, display.Top + display.Height - frame.Top);
				int left = Math.Max(x, display.Left - frame.Left);
				int last = Math.Min(right, display.Left + display.Width - frame.Left);
				if (left >= last || top >= end)
				{
					continue;
				}
				if (top > y)
				{
					DrawBase(frame, image, x, y, width, top - y, i + 1);
				}
				if (end < bottom)
				{
					DrawBase(frame, image, x, end, width, bottom - end, i + 1);
				}
				if (left > x)
				{
					DrawBase(frame, image, x, top, left - x, end - top, i + 1);
				}
				if (last < right)
				{
					DrawBase(frame, image, last, top, right - last, end - top, i + 1);
				}
				return;
			}
		}
		DrawRegion(frame, image, x, y, width, height);
	}

	void DrawVisible(GlassFrame frame, GlassImage image, RECT[] areas)
	{
		// 只有贴着分区外缘的可见块才能带上外投影，切口不产生新的圆角或阴影。
		int margin = (int)frame.Margin;
		foreach (var area in areas)
		{
			var local = area.Offset(-frame.Left, -frame.Top);
			int x = local.Left == margin ? Math.Max(0, image.Left - frame.Left) : local.Left;
			int y = local.Top == margin ? Math.Max(0, image.Top - frame.Top) : local.Top;
			int right = local.Right == frame.Width - margin ? Math.Min(frame.Width, image.Left + image.Width - frame.Left) : local.Right;
			int bottom = local.Bottom == frame.Height - margin ? Math.Min(frame.Height, image.Top + image.Height - frame.Top) : local.Bottom;
			DrawRegion(frame, image, x, y, right - x, bottom - y, area.Offset(-image.Left, -image.Top));
		}
	}

	void DrawRegion(GlassFrame frame, GlassImage? image, int x, int y, int width, int height, RECT clip = default)
	{
		float sx = Scaled(frame.Width, frame.Ratio) / (float)frame.Width;
		float sy = Scaled(frame.Height, frame.Ratio) / (float)frame.Height;
		float x0 = MathF.Round(x * sx), y0 = MathF.Round(y * sy);
		float x1 = MathF.Round((x + width) * sx), y1 = MathF.Round((y + height) * sy);
		if (x1 <= x0 || y1 <= y0)
		{
			return;
		}
		float* viewport = stackalloc float[6] { x0, y0, x1 - x0, y1 - y0, 0, 1 };
		((delegate* unmanaged[Stdcall]<nint, int, float*, void>)Slot(_context, 44))(_context, 1, viewport);
		var m = frame.Style ?? GlassStyle.Standard;
		var f = frame.Motion;
		var q = frame.Quality ?? GlassQuality.Standard;
		float* values = stackalloc float[ConstantCount];
		var waves = new Span<Vector4>(values + BaseConstantCount, 2 * GlassRipples.Capacity);
		var lamps = new Span<Vector4>(values + BaseConstantCount + 4 * waves.Length, 2 * GlassFlights.Capacity);
		waves.Clear();
		lamps.Clear();
		int waveCount = f.Clicks.Sample(f.ClickTime, m, q.Motion, waves);
		waveCount += f.Landings.Sample(f.ClickTime, m, q.Motion, waves[waveCount..]);
		int lampCount = f.Flights.Sample(frame, f.ClickTime, m, q.Motion, lamps);
		Vector4 layer = default;
		if (_stack != null && _monitorSource && ReferenceEquals(image, _live) && image != null && clip.Width > 0)
		{
			var area = _stack.Area;
			layer = new Vector4(image.Width / area.Z, image.Height / area.W, (image.Left - area.X) / area.Z, (image.Top - area.Y) / area.W);
			Bind(8, _stack.View, 1);
		}
		ReadOnlySpan<float> settings = stackalloc float[BaseConstantCount]
		{
			frame.Width, frame.Height, frame.Left - (image?.Left ?? 0), frame.Top - (image?.Top ?? 0),
			1f / (image?.Width ?? 1), 1f / (image?.Height ?? 1), frame.Radius, frame.Scale,
			frame.Strength, frame.Softness, frame.Dispersion, frame.Shine,
			frame.PointerX, frame.PointerY, frame.Hover, image == null ? 0 : 1,
			1 / sx, 1 / sy, frame.Margin, frame.Style == null ? 0 : 1,
			q.Samples, q.Antialias, q.Lighting, _liveHdr && image == _live ? 1 : 0,
			f.Travel.X, f.Travel.Y, f.Travel.Z, f.Travel.W,
			f.Landing.X, f.Landing.Y, f.Landing.Z, f.Landing.W,
			f.State.X, f.State.Y, f.State.Z, f.State.W,
			f.Title.X, f.Title.Y, f.Title.Z, f.Title.W,
			f.Scroll.X, f.Scroll.Y, f.Scroll.Z, f.Scroll.W,
			f.Icon.X, f.Icon.Y, f.Icon.Z, f.Icon.W,
			f.Glow.X, f.Glow.Y, f.Glow.Z, f.Glow.W,
			f.Link.X, f.Link.Y, f.Link.Z, f.Link.W,
			f.Elastic.X, f.Elastic.Y, f.Elastic.Z, f.Elastic.W,
			f.Capsule.X, f.Capsule.Y, f.Capsule.Z, f.Capsule.W,
			f.Near.X, f.Near.Y, f.Near.Z, f.Near.W,
			m.Width, m.Thickness, m.Curve, m.Magnify,
			m.Compress, m.Double, m.Caustics, m.Continuity,
			m.EdgeBlur, m.Grain, m.Ice, m.IceScale,
			m.Saturation, m.Brightness, m.Contrast, m.Tint,
			m.TintHue, m.Iridescence, m.ShineWidth, m.Angle,
			m.LightHue, m.LightColor, m.Fill, m.Fresnel,
			m.Reflection, m.Clarity, m.InnerLight, m.Ambient,
			m.Bloom, m.InnerShadow, m.Shadow, m.Elevation,
			m.ShadowSoftness, m.Occlusion, m.Pointer, m.Lift,
			m.Readability, (_monitorSource || clip.Width > 0) && image == _live && image != null ? 1 : 0, m.CenterZoom, m.FillAngle,
			m.FillHue, m.FillColor, waveCount, lampCount,
			clip.Left, clip.Top, clip.Right, clip.Bottom,
			layer.X, layer.Y, layer.Z, layer.W,
		};
		settings.CopyTo(new Span<float>(values, BaseConstantCount));
		var update = (delegate* unmanaged[Stdcall]<nint, nint, int, void*, float*, int, int, void>)Slot(_context, 48);
		update(_context, _constants, 0, null, values, 0, 0);
		Bind(8, image == null ? 0 : Texture(image));
		((delegate* unmanaged[Stdcall]<nint, int, int, void>)Slot(_context, 13))(_context, 3, 0);
	}

	static int Scaled(int length, float ratio) => Math.Clamp((int)MathF.Round(length * ratio), 1, 16384);

	void Commit() => Check(((delegate* unmanaged[Stdcall]<nint, int>)Slot(_composition, 3))(_composition));

	/// <summary>
	/// 每个可见原生背景一个合成目标，交换链只占分区大小。先提交第一帧，再挂入视觉树。
	/// </summary>
	internal sealed class Surface : IDisposable
	{
		readonly GlassDevice _owner;
		nint _chain;
		nint _target;
		nint _visual;
		nint _view;
		nint _shown;
		Stack? _stack;
		int _width, _height;
		int _logicalWidth, _logicalHeight;

		// 每次呈现各不相同，供上层判断下层是否重画过。
		public long Version { get; private set; }
		public long PresentedAt { get; private set; }
		internal long StackBytes => _stack?.Bytes ?? 0;

		public Surface(GlassDevice owner, nint hwnd, GlassFrame frame, ReadOnlySpan<GlassLower> lowers = default)
		{
			_owner = owner;
			try
			{
				var desc = new SwapDesc
				{
					Width = Scaled(frame.Width, frame.Ratio), Height = Scaled(frame.Height, frame.Ratio), Format = Bgra8, Samples = 1,
					// 渲染目标兼着色器输入，双缓冲、顺序翻转、预乘透明度。
					Usage = 0x30, Buffers = 2, Effect = 3, Alpha = 1,
				};
				nint chain;
				var create = (delegate* unmanaged[Stdcall]<nint, nint, SwapDesc*, nint, nint*, int>)Slot(owner._factory, 24);
				Check(create(owner._factory, owner._device, &desc, 0, &chain));
				_chain = chain;
				_width = desc.Width;
				_height = desc.Height;
				Present(frame, lowers);

				nint dc = owner._composition;
				nint target, visual;
				Check(((delegate* unmanaged[Stdcall]<nint, nint, int, nint*, int>)Slot(dc, 6))(dc, hwnd, 1, &target));
				_target = target;
				Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(dc, 7))(dc, &visual));
				_visual = visual;
				// IDCompositionVisual.SetContent 和 IDCompositionTarget.SetRoot。
				Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(visual, 15))(visual, chain));
				Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(target, 3))(target, visual));
				owner.Commit();
			}
			catch
			{
				Dispose();
				throw;
			}
		}

		// 顺序翻转的交换链会保留刚呈现的画面，从 1 号缓冲只读访问。引用随翻转自动指向最近一帧，
		// 上层直接取用，不为下层另存画面，也不必为了取图重画下层。
		public nint Shown
		{
			get
			{
				if (_shown == 0)
				{
					_shown = View(1, 7);
				}
				return _shown;
			}
		}

		nint View(int index, int slot)
		{
			Guid textureId = new("6f15aaf2-d208-4e89-9ab4-489535d34f9c");
			nint buffer;
			Check(((delegate* unmanaged[Stdcall]<nint, int, Guid*, nint*, int>)Slot(_chain, 9))(_chain, index, &textureId, &buffer));
			try
			{
				return _owner.CreateView(buffer, slot);
			}
			finally
			{
				Release(ref buffer);
			}
		}

		public void Present(GlassFrame frame, ReadOnlySpan<GlassLower> lowers = default)
		{
			int width = Scaled(frame.Width, frame.Ratio), height = Scaled(frame.Height, frame.Ratio);
			if (_width != width || _height != height)
			{
				Release(ref _view);
				Release(ref _shown);
				var resize = (delegate* unmanaged[Stdcall]<nint, int, int, int, int, int, int>)Slot(_chain, 13);
				Check(resize(_chain, 0, width, height, 0, 0));
				_width = width;
				_height = height;
				_logicalWidth = 0;
			}
			if (_logicalWidth != frame.Width || _logicalHeight != frame.Height)
			{
				// IDXGISwapChain2.SetMatrixTransform。只缩放玻璃内容，不改变窗口的物理尺寸或输入范围。
				Guid iid = new("a8be2ac4-199f-4946-b331-79599fb98de7");
				Check(Marshal.QueryInterface(_chain, in iid, out var chain2));
				try
				{
					float* matrix = stackalloc float[6] { frame.Width / (float)width, 0, 0, frame.Height / (float)height, 0, 0 };
					Check(((delegate* unmanaged[Stdcall]<nint, float*, int>)Slot(chain2, 34))(chain2, matrix));
				}
				finally
				{
					Release(ref chain2);
				}
				_logicalWidth = frame.Width;
				_logicalHeight = frame.Height;
			}
			if (_view == 0)
			{
				_view = View(0, 9);
			}
			if (lowers.IsEmpty && frame.Overlay == null)
			{
				_stack?.Dispose();
				_stack = null;
			}
			else
			{
				(_stack ??= new Stack(_owner)).Compose(frame, lowers);
			}
			_owner.Draw(_view, frame, _stack);
			Check(((delegate* unmanaged[Stdcall]<nint, int, int, int>)Slot(_chain, 8))(_chain, 0, 0));
			Version = ++_owner._version;
			PresentedAt = Stopwatch.GetTimestamp();
		}

		public void Dispose()
		{
			Release(ref _target);
			Release(ref _visual);
			Release(ref _view);
			Release(ref _shown);
			_stack?.Dispose();
			_stack = null;
			Release(ref _chain);
		}
	}

	// ID3D11Device.GetDeviceRemovedReason。检查和复用都只在设备的原渲染线程进行。
	internal bool IsAvailable => _device != 0 && ((delegate* unmanaged[Stdcall]<nint, int>)Slot(_device, 39))(_device) == 0;

	internal bool PrepareForPreviewReuse()
	{
		if (!IsAvailable || _live != null || _liveView != 0 || _displays.Count != 0)
		{
			return false;
		}
		// 帧池和交换链已经销毁。解除管线绑定并提交延迟释放，空闲时不保留上一窗口的纹理。
		((delegate* unmanaged[Stdcall]<nint, void>)Slot(_context, 110))(_context);
		RetainTextures([]);
		((delegate* unmanaged[Stdcall]<nint, void>)Slot(_context, 111))(_context);
		return true;
	}

	public void Dispose()
	{
		if (_context != 0)
		{
			((delegate* unmanaged[Stdcall]<nint, void>)Slot(_context, 110))(_context);
		}
		RetainTextures([]);
		Release(ref _sampler);
		Release(ref _constants);
		Release(ref _pixel);
		Release(ref _frost);
		Release(ref _layer);
		Release(ref _blend);
		Release(ref _vertex);
		Release(ref _composition);
		Release(ref _factory);
		Release(ref _context);
		Release(ref _device);
	}
}
