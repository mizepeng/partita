//! Direct3D 11 设备、液态玻璃着色器和 DirectComposition。
//!
//! 着色器用 WPF 版的源码，玻璃按 5.0 重新编译，见 `shaders/Build-Shaders.py`。
//! 常量布局与 `src/MyDesktop/Native/GlassDevice.cs` 的 `DrawRegion` 逐项对应。

use windows::Win32::Foundation::{HMODULE, POINT, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface, IDCompositionVirtualSurface};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
	DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIDevice,
};
use windows::core::{Interface, Result};

use crate::model::{Metrics, Rect};
use crate::motion::{Look, WAVES};

const VERTEX: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/LiquidGlass.vs");
const GLASS: &[u8] = include_bytes!("../shaders/LiquidGlass.ps");
const FULL_GLASS: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/LiquidGlass.ps");
const LAYER: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/GlassLayer.ps");

/// 着色器里 `Glass` 常量缓冲的浮点数个数：120 个参数、24 道波纹、8 个飞行光源。
const GLASS_FLOATS: usize = 120 + 24 * 4 + 16 * 4;

/// 建设备时的可选项，用来比较显卡驱动的固定开销。
#[derive(Clone, Debug, Default)]
pub struct DeviceOptions {
	/// 允许驱动自己开线程。默认不允许，本程序画得很少，关掉能省几 MB。
	pub driver_threads: bool,
	/// 改用系统自带的软件渲染，不加载显卡驱动。
	pub warp: bool,
	/// 用 WPF 版原样的完整玻璃着色器，用来核对画面和内存。
	pub full_glass: bool,
	/// 换成这个文件里编译好的玻璃着色器，用来试哪种效果占多少内存。
	pub glass_file: Option<std::path::PathBuf>,
}

/// 能画进去、也能给着色器取样的纹理。
pub struct Layer {
	pub texture: ID3D11Texture2D,
	pub target: ID3D11RenderTargetView,
	pub view: ID3D11ShaderResourceView,
	pub width: i32,
	pub height: i32,
}

/// 一张壁纸，左上角对应屏幕上的 `left`、`top`。大小是屏幕上的，纹理本身可以小一些。
#[derive(Clone)]
pub struct Wallpaper {
	pub view: ID3D11ShaderResourceView,
	pub left: i32,
	pub top: i32,
	pub width: i32,
	pub height: i32,
}

/// 叠好的下层画面，`area` 是整张纹理对应的屏幕范围。
pub struct Stack<'a> {
	pub view: &'a ID3D11ShaderResourceView,
	pub area: Rect,
}

pub struct Gpu {
	pub device: ID3D11Device,
	pub context: ID3D11DeviceContext,
	adapter: IDXGIAdapter3,
	pub composition: IDCompositionDesktopDevice,
	vertex: ID3D11VertexShader,
	glass: ID3D11PixelShader,
	layer: ID3D11PixelShader,
	glass_constants: ID3D11Buffer,
	layer_constants: ID3D11Buffer,
	sampler: ID3D11SamplerState,
	blend: ID3D11BlendState,
}

/// 只建 Direct3D 设备。单独拆出来是为了量它自己占多少内存。
pub fn create_device(options: &DeviceOptions) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
	let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
	if !options.driver_threads {
		flags |= D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
	}
	let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
	let mut device = None;
	let mut context = None;
	let kind = if options.warp { D3D_DRIVER_TYPE_WARP } else { D3D_DRIVER_TYPE_HARDWARE };
	unsafe {
		D3D11CreateDevice(None, kind, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
	}
	Ok((device.expect("系统报告成功却没有返回设备"), context.expect("系统报告成功却没有返回上下文")))
}

impl Gpu {
	pub fn new(device: ID3D11Device, context: ID3D11DeviceContext, options: &DeviceOptions) -> Result<Self> {
		unsafe {
			let dxgi: IDXGIDevice = device.cast()?;
			let adapter = dxgi.GetAdapter()?.cast()?;
			let composition: IDCompositionDesktopDevice = DCompositionCreateDevice2(&dxgi)?;
			let (mut vertex, mut glass, mut layer) = (None, None, None);
			device.CreateVertexShader(VERTEX, None, Some(&mut vertex))?;
			let other = options.glass_file.as_ref().map(|path| std::fs::read(path).expect("读不到着色器文件"));
			let code = other.as_deref().unwrap_or(if options.full_glass { FULL_GLASS } else { GLASS });
			device.CreatePixelShader(code, None, Some(&mut glass))?;
			device.CreatePixelShader(LAYER, None, Some(&mut layer))?;
			let sampler_desc = D3D11_SAMPLER_DESC {
				Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
				AddressU: D3D11_TEXTURE_ADDRESS_MIRROR,
				AddressV: D3D11_TEXTURE_ADDRESS_MIRROR,
				AddressW: D3D11_TEXTURE_ADDRESS_MIRROR,
				MaxAnisotropy: 1,
				ComparisonFunc: D3D11_COMPARISON_NEVER,
				MaxLOD: f32::MAX,
				..Default::default()
			};
			let mut sampler = None;
			device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
			let mut blend_desc = D3D11_BLEND_DESC::default();
			blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
				BlendEnable: true.into(),
				SrcBlend: D3D11_BLEND_ONE,
				DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
				BlendOp: D3D11_BLEND_OP_ADD,
				SrcBlendAlpha: D3D11_BLEND_ONE,
				DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
				BlendOpAlpha: D3D11_BLEND_OP_ADD,
				RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
			};
			let mut blend = None;
			device.CreateBlendState(&blend_desc, Some(&mut blend))?;
			let gpu = Self {
				glass_constants: constant_buffer(&device, GLASS_FLOATS)?,
				layer_constants: constant_buffer(&device, 8)?,
				adapter,
				composition,
				vertex: vertex.unwrap(),
				glass: glass.unwrap(),
				layer: layer.unwrap(),
				sampler: sampler.unwrap(),
				blend: blend.unwrap(),
				device,
				context,
			};
			Ok(gpu)
		}
	}

	/// 本进程占用的专用显存和共享显存，单位字节。
	pub fn video_memory(&self) -> (u64, u64) {
		let query = |group| {
			let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
			let _ = unsafe { self.adapter.QueryVideoMemoryInfo(0, group, &mut info) };
			info.CurrentUsage
		};
		(query(DXGI_MEMORY_SEGMENT_GROUP_LOCAL), query(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL))
	}

	pub fn create_layer(&self, width: i32, height: i32) -> Result<Layer> {
		self.create_layer_with(width, height, 0)
	}

	/// 临时用的纹理。驱动把普通小纹理合放在一个池里，释放后池子不会缩小；带共享标志的单独分配，释放时整块归还。
	pub fn create_temporary_layer(&self, width: i32, height: i32) -> Result<Layer> {
		self.create_layer_with(width, height, D3D11_RESOURCE_MISC_SHARED.0 as u32)
	}

	fn create_layer_with(&self, width: i32, height: i32, misc: u32) -> Result<Layer> {
		let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
		let texture = self.create_formatted(DXGI_FORMAT_B8G8R8A8_UNORM, width, height, bind, D3D11_USAGE_DEFAULT, 0, misc)?;
		let mut target = None;
		unsafe { self.device.CreateRenderTargetView(&texture, None, Some(&mut target))? };
		Ok(Layer { view: self.view(&texture)?, target: target.unwrap(), texture, width, height })
	}

	pub fn create_texture(&self, width: i32, height: i32, bind: u32, usage: D3D11_USAGE, access: u32) -> Result<ID3D11Texture2D> {
		self.create_formatted(DXGI_FORMAT_B8G8R8A8_UNORM, width, height, bind, usage, access, 0)
	}

	#[allow(clippy::too_many_arguments)]
	pub fn create_formatted(&self, format: DXGI_FORMAT, width: i32, height: i32, bind: u32, usage: D3D11_USAGE, access: u32, misc: u32) -> Result<ID3D11Texture2D> {
		let desc = D3D11_TEXTURE2D_DESC {
			Width: width as u32,
			Height: height as u32,
			MipLevels: 1,
			ArraySize: 1,
			Format: format,
			SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
			Usage: usage,
			BindFlags: bind,
			CPUAccessFlags: access,
			MiscFlags: misc,
		};
		let mut texture = None;
		unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture))? };
		Ok(texture.unwrap())
	}

	pub fn view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
		let mut view = None;
		unsafe { self.device.CreateShaderResourceView(texture, None, Some(&mut view))? };
		Ok(view.unwrap())
	}

	pub fn create_surface(&self, width: i32, height: i32) -> Result<IDCompositionSurface> {
		unsafe { self.composition.CreateSurface(width as u32, height as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED) }
	}

	/// 只有画过的地方才占显存的合成表面。
	pub fn create_virtual_surface(&self, width: i32, height: i32) -> Result<IDCompositionVirtualSurface> {
		unsafe { self.composition.CreateVirtualSurface(width as u32, height as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED) }
	}

	/// 把画好的纹理左上角 `width`×`height` 的部分复制进合成表面，随下一次提交生效。
	pub fn upload(&self, surface: &IDCompositionSurface, layer: &Layer, width: i32, height: i32) -> Result<()> {
		let area = RECT { left: 0, top: 0, right: width, bottom: height };
		let mut origin = POINT::default();
		unsafe {
			// 小表面可能和别的内容合住一张大纹理，要按返回的偏移写。
			let atlas: ID3D11Texture2D = surface.BeginDraw(Some(&area), &mut origin)?;
			let source = D3D11_BOX { left: 0, top: 0, front: 0, right: area.right as u32, bottom: area.bottom as u32, back: 1 };
			self.context.CopySubresourceRegion(&atlas, 0, origin.x as u32, origin.y as u32, 0, &layer.texture, 0, Some(&source));
			surface.EndDraw()
		}
	}

	fn prepare(&self, target: &ID3D11RenderTargetView, shader: &ID3D11PixelShader, constants: &ID3D11Buffer, blend: bool) {
		unsafe {
			let c = &self.context;
			c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
			c.OMSetBlendState(blend.then_some(&self.blend), None, u32::MAX);
			c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
			c.VSSetShader(&self.vertex, None);
			c.PSSetShader(shader, None);
			c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
			c.PSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
		}
	}

	fn draw(&self, viewport: Rect, textures: [Option<&ID3D11ShaderResourceView>; 2]) {
		let viewport = D3D11_VIEWPORT {
			TopLeftX: viewport.left as f32,
			TopLeftY: viewport.top as f32,
			Width: viewport.width() as f32,
			Height: viewport.height() as f32,
			MinDepth: 0.0,
			MaxDepth: 1.0,
		};
		unsafe {
			self.context.RSSetViewports(Some(&[viewport]));
			self.context.PSSetShaderResources(0, Some(&textures.map(|t| t.cloned())));
			self.context.Draw(3, 0);
		}
	}

	/// 解除绑定。画完的纹理接着要当输入用，不能同时还是输出。
	fn unbind(&self) {
		unsafe {
			self.context.PSSetShaderResources(0, Some(&[None, None]));
			self.context.OMSetRenderTargets(None, None);
		}
	}

	pub fn clear(&self, layer: &Layer) {
		unsafe { self.context.ClearRenderTargetView(&layer.target, &[0.0; 4]) };
	}

	/// 画一个分区的玻璃。`bounds` 是分区当前的屏幕范围，画面比它四周各多出 `metrics.margin`。
	pub fn draw_glass(&self, layer: &Layer, bounds: Rect, metrics: &Metrics, wallpaper: &Wallpaper, stack: Option<&Stack>, look: &Look) {
		let values = glass_constants(bounds, metrics, wallpaper, stack.map(|s| s.area), look);
		self.clear(layer);
		unsafe { self.context.UpdateSubresource(&self.glass_constants, 0, None, values.as_ptr().cast(), 0, 0) };
		self.prepare(&layer.target, &self.glass, &self.glass_constants, false);
		let outer = bounds.inflate(metrics.margin);
		self.draw(Rect::new(0, 0, outer.width(), outer.height()), [Some(&wallpaper.view), stack.map(|s| s.view)]);
		self.unbind();
	}

	/// 按预乘透明度把 `source` 叠进 `target`。`at` 是来源左上角在目标里的位置，只画 `clip` 以内。
	pub fn draw_layer(&self, target: &Layer, source: &ID3D11ShaderResourceView, size: (i32, i32), at: (i32, i32), clip: Rect) {
		let whole = Rect::new(at.0, at.1, size.0, size.1);
		let Some(area) = whole.intersect(clip).and_then(|r| r.intersect(Rect::new(0, 0, target.width, target.height))) else {
			return;
		};
		let (width, height) = (size.0 as f32, size.1 as f32);
		let values: [f32; 8] = [1.0 / width, 1.0 / height, -at.0 as f32 / width, -at.1 as f32 / height, 1.0, 0.0, 0.0, 0.0];
		unsafe { self.context.UpdateSubresource(&self.layer_constants, 0, None, values.as_ptr().cast(), 0, 0) };
		self.prepare(&target.target, &self.layer, &self.layer_constants, true);
		self.draw(area, [Some(source), None]);
		self.unbind();
	}

	/// 缩成边长四分之一的一张，停止取景以后先顶着用。
	pub fn shrink(&self, paper: &Wallpaper) -> Result<Wallpaper> {
		let small = self.create_temporary_layer(paper.width / 4, paper.height / 4)?;
		let size = (small.width, small.height);
		self.draw_layer(&small, &paper.view, size, (0, 0), Rect::new(0, 0, size.0, size.1));
		Ok(Wallpaper { view: small.view, ..paper.clone() })
	}

	/// 让驱动真正收回刚释放的纹理。只释放引用时，要等之后又有绘制才会处理，静止时就一直占着。
	pub fn reclaim(&self, scratch: &Layer) -> Result<()> {
		for _ in 0..8 {
			self.clear(scratch);
			self.finish()?;
		}
		Ok(())
	}

	/// 等显卡做完已经提交的全部工作。
	pub fn finish(&self) -> Result<()> {
		let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
		let mut query = None;
		unsafe {
			self.device.CreateQuery(&desc, Some(&mut query))?;
			let query = query.unwrap();
			self.context.End(&query);
			let mut done = windows::core::BOOL::default();
			// 没做完时返回 S_FALSE，不改写结果，继续轮询。
			while !done.as_bool() {
				self.context.GetData(&query, Some((&raw mut done).cast()), size_of_val(&done) as u32, 0)?;
				std::hint::spin_loop();
			}
		}
		Ok(())
	}
}

fn constant_buffer(device: &ID3D11Device, floats: usize) -> Result<ID3D11Buffer> {
	let desc = D3D11_BUFFER_DESC {
		ByteWidth: (floats * size_of::<f32>()) as u32,
		Usage: D3D11_USAGE_DEFAULT,
		BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
		..Default::default()
	};
	let mut buffer = None;
	unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer))? };
	Ok(buffer.unwrap())
}

/// 玻璃着色器的全部参数。材质取 `GlassStyle.Standard`，画质取 `GlassQuality.Standard`，动效取 `look`。
fn glass_constants(bounds: Rect, metrics: &Metrics, wallpaper: &Wallpaper, stack: Option<Rect>, look: &Look) -> [f32; GLASS_FLOATS] {
	let outer = bounds.inflate(metrics.margin);
	let margin = metrics.margin as f32;
	let (width, height) = (outer.width() as f32, outer.height() as f32);
	let (screen_width, screen_height) = (wallpaper.width as f32, wallpaper.height as f32);
	let title_right = margin + (bounds.width() - metrics.title) as f32;
	let layer = stack.map_or([0.0; 4], |area| {
		let (w, h) = (area.width() as f32, area.height() as f32);
		[screen_width / w, screen_height / h, (wallpaper.left - area.left) as f32 / w, (wallpaper.top - area.top) as f32 / h]
	});
	let rows: [[f32; 4]; 30] = [
		// size、offset
		[width, height, (outer.left - wallpaper.left) as f32, (outer.top - wallpaper.top) as f32],
		// pixel、radius、scale
		[1.0 / screen_width, 1.0 / screen_height, metrics.radius, metrics.scale],
		// strength、softness、dispersion、shine
		[0.85, 2.0, 0.08, 1.0],
		// pointer、hover、hasImage
		[look.pointer[0], look.pointer[1], look.hover, 1.0],
		// inverseRatio、margin、advanced
		[1.0, 1.0, margin, 1.0],
		// samples、aa、lighting、hdr
		[2.0, 1.0, 2.0, 0.0],
		look.travel,
		look.landing,
		// mState：拖放目标、标签胶囊、全屏、可读性
		[if look.target { 1.0 } else { 0.0 }, 0.8, 0.0, 0.38],
		// mTitle
		[margin, margin, title_right, margin + metrics.title as f32],
		look.scroll,
		look.icon,
		// mGlow，最后一项是浅色文字
		[look.tint[0], look.tint[1], look.tint[2], 1.0],
		// mLink，两个分区之间的液桥，没有做
		[0.0; 4],
		look.elastic,
		look.capsule,
		look.near,
		// Width、Thickness、Curve、Magnify
		[18.0, 100.0, 100.0, 0.0],
		// Compress、Double、Caustics、Continuity
		[20.0, 6.0, 32.0, 30.0],
		// EdgeBlur、Grain、Ice、IceScale
		[0.0, 0.0, 0.0, 28.0],
		// Saturation、Brightness、Contrast、Tint
		[112.0, 100.0, 100.0, 0.0],
		// TintHue、Iridescence、ShineWidth、Angle
		[205.0, 6.0, 24.0, 230.0],
		// LightHue、LightColor、Fill、Fresnel
		[34.0, 12.0, 55.0, 68.0],
		// Reflection、Clarity、InnerLight、Ambient
		[45.0, 80.0, 42.0, 28.0],
		// Bloom、InnerShadow、Shadow、Elevation
		[22.0, 35.0, 32.0, 6.0],
		// ShadowSoftness、Occlusion、Pointer、Lift
		[12.0, 30.0, 80.0, 55.0],
		// Readability、liveDisplay、CenterZoom、FillAngle
		[38.0, 0.0, 0.0, 50.0],
		// FillHue、FillColor、rippleCount、lampCount
		[202.0, 18.0, look.wave_count as f32, 0.0],
		// liveClip
		[0.0; 4],
		layer,
	];
	let mut values = [0.0; GLASS_FLOATS];
	values[..120].copy_from_slice(rows.as_flattened());
	values[120..120 + 4 * WAVES].copy_from_slice(look.waves.as_flattened());
	values
}
