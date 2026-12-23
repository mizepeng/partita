using System.Numerics;

namespace MyDesktop.Native;

/// <summary>
/// 上层玻璃下面的一块下层可见区域。View 是下层最近一次呈现的画面，Opacity 是下层背板窗口的整体透明度，Slice 是名单里的序号。
/// </summary>
internal readonly record struct GlassLower(nint View, GlassFrame Frame, RECT Area, float Opacity, int Slice = 0)
{
	// 与 GlassDevice.DrawVisible 相同，只有贴着分区外缘的可见块才带上外投影。
	public RECT Within(RECT upper)
	{
		var b = Frame.Bounds;
		int margin = (int)Frame.Margin;
		return new(Math.Max(upper.Left, Area.Left == b.Left ? b.Left - margin : Area.Left),
				Math.Max(upper.Top, Area.Top == b.Top ? b.Top - margin : Area.Top),
				Math.Min(upper.Right, Area.Right == b.Right ? b.Right + margin : Area.Right),
				Math.Min(upper.Bottom, Area.Bottom == b.Bottom ? b.Bottom + margin : Area.Bottom));
	}
}

internal sealed unsafe partial class GlassDevice
{
	const int InverseSourceAlpha = 6;
	nint _layer;
	nint _blend;
	// 只在绘制上层玻璃期间有效。
	Stack? _stack;
	long _version;

	void PrepareStack()
	{
		if (_blend != 0)
		{
			return;
		}
		if (_layer == 0)
		{
			_layer = Shader("GlassLayer.ps", 15);
		}
		// D3D11_BLEND_DESC。颜色和透明度均为 ONE、INV_SRC_ALPHA，写入全部通道。
		int* desc = stackalloc int[2 + 8 * 8];
		new Span<int>(desc, 2 + 8 * 8).Clear();
		desc[2] = 1;
		desc[3] = desc[6] = 2;
		desc[4] = desc[7] = InverseSourceAlpha;
		desc[5] = desc[8] = 1;
		desc[9] = 15;
		nint blend;
		Check(((delegate* unmanaged[Stdcall]<nint, int*, nint*, int>)Slot(_device, 20))(_device, desc, &blend));
		_blend = blend;
	}

	void SetBlend(nint blend)
	{
		((delegate* unmanaged[Stdcall]<nint, nint, float*, uint, void>)Slot(_context, 35))(_context, blend, null, 0xffffffff);
	}

	/// <summary>
	/// 每个压在其他玻璃上面的分区持有一张，只覆盖交集。没有重叠时不存在。
	/// 坐标锚定屏幕物理像素，上层着色器沿用原来的前景采样，折射、柔化和色散对下层玻璃与前景同样生效。
	/// </summary>
	internal sealed class Stack(GlassDevice owner) : IDisposable
	{
		// 单张约 16 MB。更大的交集按比例缩小，不随屏幕分辨率无界增长。
		internal const int Limit = 4 << 20;
		const int Step = 64;
		nint _target;
		int _width, _height;
		public nint View { get; private set; }
		// 整张纹理对应的屏幕范围，依次为左、上、宽、高。
		public Vector4 Area { get; private set; }
		public bool Ready { get; private set; }
		public long Bytes => 4L * _width * _height;

		// 尺寸取整到固定步长，拖动和展开时不必每帧重建。明显过大时收回。
		void Reserve(int width, int height)
		{
			int w = (width + Step - 1) / Step * Step, h = (height + Step - 1) / Step * Step;
			if (_target != 0 && _width >= width && _height >= height && (long)_width * _height <= 4L * w * h)
			{
				return;
			}
			Dispose();
			var desc = new TextureDesc { Width = w, Height = h, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Bind = BindShaderResource | 32 };
			nint texture;
			Check(((delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(owner._device, 5))(owner._device, &desc, null, &texture));
			try
			{
				View = owner.CreateView(texture, 7);
				_target = owner.CreateView(texture, 9);
			}
			finally
			{
				Release(ref texture);
			}
			_width = w;
			_height = h;
		}

		public void Compose(in GlassFrame frame, ReadOnlySpan<GlassLower> lowers)
		{
			Ready = false;
			var upper = frame.Bounds;
			var overlay = frame.Overlay;
			ReadOnlySpan<GlassPatch> labels = overlay?.Patches;
			RECT region = default;
			foreach (var lower in lowers)
			{
				Extend(lower.Within(upper));
			}
			foreach (var label in labels)
			{
				Extend(label.Area.Intersect(upper));
			}
			if (region.Width <= 0 || region.Height <= 0)
			{
				return;
			}
			float scale = MathF.Min(1, MathF.Sqrt(Limit / ((float)region.Width * region.Height)));
			owner.PrepareStack();
			Reserve((int)MathF.Ceiling(region.Width * scale), (int)MathF.Ceiling(region.Height * scale));
			Area = new(region.Left, region.Top, _width / scale, _height / scale);
			nint context = owner._context;
			owner.SetTarget(_target);
			try
			{
				float* clear = stackalloc float[4] { 0, 0, 0, 0 };
				((delegate* unmanaged[Stdcall]<nint, nint, float*, void>)Slot(context, 50))(context, _target, clear);
				((delegate* unmanaged[Stdcall]<nint, int, void>)Slot(context, 24))(context, TriangleList);
				((delegate* unmanaged[Stdcall]<nint, nint, nint, int, void>)Slot(context, 11))(context, owner._vertex, 0, 0);
				((delegate* unmanaged[Stdcall]<nint, nint, nint, int, void>)Slot(context, 9))(context, owner._layer, 0, 0);
				owner.Bind(10, owner._sampler);
				owner.Bind(16, owner._constants);
				owner.SetBlend(owner._blend);
				// 与真实叠放相同，从下到上依次画每一层的玻璃和图标。中间的玻璃已经折射过更下层的图标，画上去正好把它们盖住。
				nint text = overlay == null ? 0 : owner.Texture(overlay.Image);
				int next = 0;
				foreach (var lower in lowers)
				{
					while (next < labels.Length && labels[next].Slice < lower.Slice)
					{
						Label(labels[next++]);
					}
					var f = lower.Frame;
					Add(lower.View, lower.Within(upper), new RECT(f.Left, f.Top, f.Left + f.Width, f.Top + f.Height), lower.Opacity);
				}
				while (next < labels.Length)
				{
					Label(labels[next++]);
				}
				Ready = true;

				void Label(in GlassPatch label) => Add(text, label.Area.Intersect(region), overlay!.Area.Offset(label.X, label.Y), 1);
			}
			finally
			{
				owner.SetBlend(0);
				owner.Bind(8, 0);
				owner.SetTarget(0);
			}

			void Extend(RECT part)
			{
				if (part.Width > 0 && part.Height > 0)
				{
					region = region.Width == 0 ? part : new(Math.Min(region.Left, part.Left), Math.Min(region.Top, part.Top),
							Math.Max(region.Right, part.Right), Math.Max(region.Bottom, part.Bottom));
				}
			}

			void Add(nint view, RECT part, RECT whole, float opacity)
			{
				if (part.Width <= 0 || part.Height <= 0)
				{
					return;
				}
				float* viewport = stackalloc float[6] { (part.Left - region.Left) * scale, (part.Top - region.Top) * scale, part.Width * scale, part.Height * scale, 0, 1 };
				((delegate* unmanaged[Stdcall]<nint, int, float*, void>)Slot(context, 44))(context, 1, viewport);
				float* values = stackalloc float[ConstantCount];
				new Span<float>(values, ConstantCount).Clear();
				values[0] = 1 / (scale * whole.Width);
				values[1] = 1 / (scale * whole.Height);
				values[2] = (float)(region.Left - whole.Left) / whole.Width;
				values[3] = (float)(region.Top - whole.Top) / whole.Height;
				values[4] = opacity;
				((delegate* unmanaged[Stdcall]<nint, nint, int, void*, float*, int, int, void>)Slot(context, 48))(context, owner._constants, 0, null, values, 0, 0);
				owner.Bind(8, view);
				((delegate* unmanaged[Stdcall]<nint, int, int, void>)Slot(context, 13))(context, 3, 0);
			}
		}

		public void Dispose()
		{
			Ready = false;
			nint view = View;
			View = 0;
			Release(ref view);
			Release(ref _target);
			_width = _height = 0;
		}
	}
}
