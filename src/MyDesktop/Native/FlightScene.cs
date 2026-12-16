using System.Numerics;
using System.Runtime.InteropServices;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Native;

internal sealed unsafe partial class GlassDevice
{
	/// <summary>
	/// 一批图标共用一个独立的合成设备。界面线程上传一次预乘 BGRA，帧时钟只更新变换和透明度。
	/// 调用方用 FlyingIcon 的帧锁串行化设备操作，不占用取景线程的立即上下文。
	/// </summary>
	internal sealed class FlightScene : IDisposable
	{
		nint _graphics, _context, _device;
		readonly List<Screen> _screens = [];
		bool _dirty;

		internal sealed class Screen(RECT bounds)
		{
			public readonly RECT Bounds = bounds;
			public nint Target, Root;
		}

		public FlightScene()
		{
			nint dxgi = 0;
			try
			{
				Check(D3D11CreateDevice(0, 1, 0, 0x20, 0, 0, 7, out _graphics, out int level, out _context));
				if (level < 0xa000)
				{
					throw new NotSupportedException("动画层需要 Direct3D 功能级别 10.0");
				}
				Guid id = new("54ec77fa-1377-44e6-8c32-88fd5f44c84c");
				Check(Marshal.QueryInterface(_graphics, in id, out dxgi));
				Check(DCompositionCreateDevice(dxgi, new Guid("c37ea93a-e7aa-450d-b16f-9746cb0407f3"), out _device));
			}
			catch
			{
				Dispose();
				throw;
			}
			finally
			{
				Release(ref dxgi);
			}
		}

		nint Create(int slot)
		{
			nint result;
			Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(_device, slot))(_device, &result));
			return result;
		}

		public void Attach(nint hwnd, RECT bounds)
		{
			var screen = new Screen(bounds);
			_screens.Add(screen);
			nint target;
			Check(((delegate* unmanaged[Stdcall]<nint, nint, int, nint*, int>)Slot(_device, 6))(_device, hwnd, 1, &target));
			screen.Target = target;
			screen.Root = Create(7);
			Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(target, 3))(target, screen.Root));
			_dirty = true;
		}

		// 合成器可以把小图放进更大的纹理，必须遵守 BeginDraw 给出的实际偏移。
		nint Upload(int size, int[] pixels)
		{
			if (size <= 0 || pixels.Length != checked(size * size))
			{
				throw new ArgumentException("图标尺寸与像素数量不符");
			}
			nint surface;
			Check(((delegate* unmanaged[Stdcall]<nint, int, int, int, int, nint*, int>)Slot(_device, 8))(_device, size, size, Bgra8, 1, &surface));
			try
			{
				Guid dxgiSurface = new("cafcb56c-6ac3-4889-bf47-9e23bbd260ec");
				POINT offset;
				nint update;
				Check(((delegate* unmanaged[Stdcall]<nint, nint, Guid*, nint*, POINT*, int>)Slot(surface, 3))(surface, 0, &dxgiSurface, &update, &offset));
				nint texture = 0;
				try
				{
					Guid textureId = new("6f15aaf2-d208-4e89-9ab4-489535d34f9c");
					Check(Marshal.QueryInterface(update, in textureId, out texture));
					int* box = stackalloc int[6] { offset.X, offset.Y, 0, offset.X + size, offset.Y + size, 1 };
					fixed (int* data = pixels)
					{
						((delegate* unmanaged[Stdcall]<nint, nint, int, int*, int*, int, int, void>)Slot(_context, 48))(_context, texture, 0, box, data, size * 4, 0);
					}
				}
				finally
				{
					Release(ref texture);
					Release(ref update);
					Check(((delegate* unmanaged[Stdcall]<nint, int>)Slot(surface, 4))(surface));
				}
				return surface;
			}
			catch
			{
				Release(ref surface);
				throw;
			}
		}

		/// <summary>
		/// 各屏共享同一张图标纹理。变换用物理像素计算，窗口边界自动裁掉跨屏部分。
		/// </summary>
		internal sealed class Sprite : IDisposable
		{
			readonly FlightScene _scene;
			readonly int _size;
			readonly nint[] _visuals;
			nint _opacity;
			float _lastOpacity = 1;

			public Sprite(FlightScene scene, int size, int[] pixels)
			{
				_scene = scene;
				_size = size;
				_visuals = new nint[scene._screens.Count];
				var content = scene.Upload(size, pixels);
				try
				{
					_opacity = scene.Create(23);
					for (int i = 0; i < _visuals.Length; i++)
					{
						var root = scene._screens[i].Root;
						nint visual = _visuals[i] = scene.Create(7);
						Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(visual, 15))(visual, content));
						Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(visual, 10))(visual, _opacity));
						Check(((delegate* unmanaged[Stdcall]<nint, nint, int, nint, int>)Slot(root, 16))(root, visual, 1, 0));
					}
					scene._dirty = true;
				}
				catch
				{
					Dispose();
					throw;
				}
				finally
				{
					Release(ref content);
				}
			}

			public void Place(int x, int y, int width, int height, float alpha)
			{
				for (int i = 0; i < _visuals.Length; i++)
				{
					var screen = _scene._screens[i].Bounds;
					var matrix = new Matrix3x2((float)width / _size, 0, 0, (float)height / _size, x - screen.Left, y - screen.Top);
					var v = _visuals[i];
					// IDCompositionVisual.SetTransform 的矩阵重载。
					Check(((delegate* unmanaged[Stdcall]<nint, Matrix3x2*, int>)Slot(v, 8))(v, &matrix));
				}
				if (_lastOpacity != alpha)
				{
					Check(((delegate* unmanaged[Stdcall]<nint, float, int>)Slot(_opacity, 4))(_opacity, alpha));
					_lastOpacity = alpha;
				}
				_scene._dirty = true;
			}

			public void Dispose()
			{
				for (int i = 0; i < _visuals.Length; i++)
				{
					if (_visuals[i] != 0)
					{
						var root = _scene._screens[i].Root;
						((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(root, 17))(root, _visuals[i]);
						Release(ref _visuals[i]);
						_scene._dirty = true;
					}
				}
				Release(ref _opacity);
			}
		}

		public bool Dirty => _dirty;

		public void Present()
		{
			if (_dirty)
			{
				Check(((delegate* unmanaged[Stdcall]<nint, int>)Slot(_device, 3))(_device));
				_dirty = false;
			}
		}

		public void Dispose()
		{
			foreach (var screen in _screens)
			{
				Release(ref screen.Root);
				Release(ref screen.Target);
			}
			_screens.Clear();
			Release(ref _device);
			Release(ref _context);
			Release(ref _graphics);
		}
	}
}
