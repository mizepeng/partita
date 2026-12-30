//! Direct3D 11 设备、液态玻璃着色器和 DirectComposition。
//!
//! 玻璃着色器用 WPF 版的源码按 5.0 重新编译，分区背景的是自己写的，见 `shaders/Build-Shaders.py`。
//! 常量布局与 `src/MyDesktop/Native/GlassDevice.cs` 的 `DrawRegion` 逐项对应。

use std::cell::{Cell, OnceCell, RefCell};

use windows::Win32::Foundation::{CloseHandle, D2DERR_RECREATE_TARGET, HANDLE, HMODULE, POINT, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface, IDCompositionVirtualSurface};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
	CreateDXGIFactory1, DXGI_ADAPTER_DESC, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DRIVER_INTERNAL_ERROR, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIDevice, IDXGIFactory1, IDXGISurface,
};
use windows::Win32::System::Threading::CreateEventW;
use windows::core::{Error, Interface, Result};

use crate::metrics::now;
use crate::model::{Metrics, Point, Rect};
use crate::motion::{LAMPS, Look, WAVES};
use crate::settings::glass::GlassStyle;
use crate::settings::glass::GlassQuality;
use crate::skin::Skin;

const VERTEX: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/LiquidGlass.vs");
const GLASS: &[u8] = include_bytes!("../shaders/LiquidGlass.ps");
/// 换了画质或者高光强度时用的，里面没有固定这些。
const FLEXIBLE_GLASS: &[u8] = include_bytes!("../shaders/LiquidGlassFull.ps");
/// 透出屏幕画面时用的：只读分区范围以内的像素，也认得浮点格式的画面。
const SCREEN_GLASS: &[u8] = include_bytes!("../shaders/LiquidGlassScreen.ps");
const FULL_GLASS: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/LiquidGlass.ps");
/// 毛玻璃，边长缩小以后模糊。
const FROST: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/Frosted.ps");
const PLATE: &[u8] = include_bytes!("../shaders/Plate.ps");
const GLOW: &[u8] = include_bytes!("../shaders/Glow.ps");
/// 比较前后两帧，用到才建。
const CHANGED: &[u8] = include_bytes!("../shaders/Changed.ps");
const ECHO: &[u8] = include_bytes!("../shaders/Echo.ps");
/// 把横竖对调存放的壁纸照原样画出来，检查画面时才加载。
const TURNED: &[u8] = include_bytes!("../shaders/Turned.ps");
const LAYER: &[u8] = include_bytes!("../../../src/MyDesktop/Assets/Shaders/GlassLayer.ps");

/// 着色器里 `Glass` 常量缓冲的浮点数个数：120 个参数、24 道波纹、8 个飞行光源。
const GLASS_ROWS: usize = 30;
/// 固定的几行后面是水波和图标带来的光。
const GLASS_FLOATS: usize = 4 * (GLASS_ROWS + 2 * WAVES + 2 * LAMPS);

/// `Plate` 常量缓冲的浮点数个数。
const PLATE_FLOATS: usize = 32;
/// `Glow` 常量缓冲的浮点数个数。
const GLOW_FLOATS: usize = 20;

/// 建设备时的可选项，用来比较显卡驱动的固定开销。
#[derive(Clone, Debug, Default)]
pub struct DeviceOptions {
	/// 允许驱动自己开线程。默认不允许，本程序画得很少，关掉能省几 MB。
	pub driver_threads: bool,
	/// 改用系统自带的软件渲染，不加载显卡驱动。
	pub warp: bool,
	/// 要用来解码视频。
	pub video: bool,
	/// 用 WPF 版原样的完整玻璃着色器，用来核对画面和内存。
	pub full_glass: bool,
	/// 演示内容的玻璃按百分之几的大小画，接管桌面时用配置里的。
	pub glass_size: Option<i32>,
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
	/// 纹理里横竖对调着存，只有 [`Gpu::draw_glass`] 和 [`Gpu::draw_paper`] 能画。
	pub turned: bool,
	/// 是整块屏幕的画面，不只有壁纸。玻璃只读自己范围以内的，边上不带进旁边的窗口。
	pub screen: bool,
	/// 浮点格式、没有经过亮度换算的画面，HDR 显示器用。只有 [`Gpu::draw_glass`] 和 [`Gpu::draw_frost`] 会换算。
	pub hdr: bool,
}

impl Wallpaper {
	/// 铺满 `place` 的一张普通壁纸。
	pub const fn new(view: ID3D11ShaderResourceView, place: Rect) -> Self {
		Self { view, left: place.left, top: place.top, width: place.width(), height: place.height(), turned: false, screen: false, hdr: false }
	}
}

/// 叠好的下层画面，`area` 是整张纹理对应的屏幕范围。
pub struct Stack<'a> {
	pub view: &'a ID3D11ShaderResourceView,
	pub area: Rect,
}

/// 要画背景的一个分区。
pub struct Panel<'a> {
	/// 现在的屏幕范围，画面比它四周各多出 `metrics.margin`。
	pub bounds: Rect,
	pub metrics: Metrics,
	pub skin: &'a Skin,
}

/// 垫在背景颜色下面的模糊壁纸。
#[derive(Clone, Copy)]
pub struct Backing<'a> {
	pub paper: &'a Wallpaper,
	/// 刚换过壁纸时，原来的那张和新的淡入了多少。
	pub before: Option<(&'a Wallpaper, f32)>,
}

/// 选中的图标背后的一片光。
#[derive(Clone, Copy, Debug)]
pub struct Halo {
	/// 照亮的圆角底色。
	pub area: Rect,
	pub corner: f32,
	/// 图标的中心和光能照到多远。
	pub center: [f32; 2],
	pub radius: f32,
	/// 颜色，和最亮的地方有多不透明。
	pub color: ([f32; 3], f32),
	/// 冰晶有多明显、晶面多大，图标多大。
	pub ice: (f32, f32, f32),
}

pub struct Gpu {
	pub device: ID3D11Device,
	pub context: ID3D11DeviceContext,
	adapter: IDXGIAdapter3,
	pub composition: IDCompositionDesktopDevice,
	vertex: ID3D11VertexShader,
	glass: ID3D11PixelShader,
	/// 第一次用到才建。
	flexible: OnceCell<ID3D11PixelShader>,
	beyond: OnceCell<ID3D11PixelShader>,
	frost: OnceCell<ID3D11PixelShader>,
	/// 光晕的着色器和它的参数，也是用到才建。
	glow: OnceCell<(ID3D11PixelShader, ID3D11Buffer)>,
	plate: ID3D11PixelShader,
	layer: ID3D11PixelShader,
	glass_constants: ID3D11Buffer,
	plate_constants: ID3D11Buffer,
	layer_constants: ID3D11Buffer,
	/// 玻璃不按原尺寸画时的中间画面。
	resized: RefCell<Option<Layer>>,
	/// 上次收拾以来，中间画面用到过多大。
	reached: Cell<(i32, i32)>,
	pub quality: GlassQuality,
	/// 玻璃的着色器读得了横竖对调存放的壁纸。
	pub turns: bool,
	turned: OnceCell<ID3D11PixelShader>,
	changed: OnceCell<ID3D11PixelShader>,
	echo: OnceCell<ID3D11PixelShader>,
	sampler: ID3D11SamplerState,
	blend: ID3D11BlendState,
}

/// 只建 Direct3D 设备。单独拆出来是为了量它自己占多少内存。
pub fn create_device(options: &DeviceOptions) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
	let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
	if !options.driver_threads {
		flags |= D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
	}
	if options.video {
		flags |= D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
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

/// 这个错误是不是说设备已经丢了。驱动更新、重置或者拔掉显卡以后，在旧设备上建的东西全都不能再用。
pub fn is_lost(error: &Error) -> bool {
	matches!(error.code(), DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG | DXGI_ERROR_DRIVER_INTERNAL_ERROR | D2DERR_RECREATE_TARGET)
}

/// 盯着一个设备，丢了就把事件点亮。没有在画的时候，不这样就不会知道。
pub struct Removal {
	device: ID3D11Device4,
	cookie: u32,
	pub event: HANDLE,
}

impl Removal {
	/// 太旧的系统没有这个功能，要等到下次画的时候才发现。
	pub fn watch(device: &ID3D11Device) -> Option<Self> {
		unsafe {
			let device: ID3D11Device4 = device.cast().ok()?;
			let event = CreateEventW(None, true, false, None).ok()?;
			match device.RegisterDeviceRemovedEvent(event) {
				Ok(cookie) => Some(Self { device, cookie, event }),
				Err(_) => {
					let _ = CloseHandle(event);
					None
				}
			}
		}
	}
}

impl Drop for Removal {
	fn drop(&mut self) {
		unsafe {
			self.device.UnregisterDeviceRemoved(self.cookie);
			let _ = CloseHandle(self.event);
		}
	}
}

impl Gpu {
	/// 设备已经丢了的话是为什么。
	pub fn removed(&self) -> Option<Error> {
		unsafe { self.device.GetDeviceRemovedReason() }.err()
	}

	/// 系统现在默认用的不是建设备时的那块显卡了。
	pub fn outdated(&self) -> bool {
		let luid = |found: Result<DXGI_ADAPTER_DESC>| found.map(|d| (d.AdapterLuid.HighPart, d.AdapterLuid.LowPart));
		// 工厂要新建，旧的看不到后来的变化。
		let first = unsafe { CreateDXGIFactory1::<IDXGIFactory1>().and_then(|f| f.EnumAdapters(0)).and_then(|a| a.GetDesc()) };
		match (luid(first), luid(unsafe { self.adapter.GetDesc() })) {
			(Ok(first), Ok(own)) => first != own,
			_ => false,
		}
	}

	pub fn new(device: ID3D11Device, context: ID3D11DeviceContext, options: &DeviceOptions) -> Result<Self> {
		unsafe {
			let dxgi: IDXGIDevice = device.cast()?;
			let adapter = dxgi.GetAdapter()?.cast()?;
			let composition: IDCompositionDesktopDevice = DCompositionCreateDevice2(&dxgi)?;
			let (mut vertex, mut glass, mut plate, mut layer) = (None, None, None, None);
			device.CreateVertexShader(VERTEX, None, Some(&mut vertex))?;
			let other = options.glass_file.as_ref().map(|path| std::fs::read(path).expect("读不到着色器文件"));
			let code = other.as_deref().unwrap_or(if options.full_glass { FULL_GLASS } else { GLASS });
			device.CreatePixelShader(code, None, Some(&mut glass))?;
			device.CreatePixelShader(PLATE, None, Some(&mut plate))?;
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
				plate_constants: constant_buffer(&device, PLATE_FLOATS)?,
				layer_constants: constant_buffer(&device, 8)?,
				resized: RefCell::new(None),
				reached: Cell::default(),
				quality: GlassQuality { percent: options.glass_size.unwrap_or(GlassQuality::STANDARD.percent), ..GlassQuality::STANDARD },
				turns: !options.full_glass && options.glass_file.is_none(),
				turned: OnceCell::new(),
				changed: OnceCell::new(),
				echo: OnceCell::new(),
				adapter,
				composition,
				vertex: vertex.unwrap(),
				glass: glass.unwrap(),
				flexible: OnceCell::new(),
				beyond: OnceCell::new(),
				frost: OnceCell::new(),
				glow: OnceCell::new(),
				plate: plate.unwrap(),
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
		self.create_layer_with(DXGI_FORMAT_B8G8R8A8_UNORM, width, height, 0)
	}

	/// 临时用的纹理。驱动把普通小纹理合放在一个池里，释放后池子不会缩小；带共享标志的单独分配，释放时整块归还。
	pub fn create_temporary_layer(&self, width: i32, height: i32) -> Result<Layer> {
		self.create_layer_with(DXGI_FORMAT_B8G8R8A8_UNORM, width, height, D3D11_RESOURCE_MISC_SHARED.0 as u32)
	}

	fn create_layer_with(&self, format: DXGI_FORMAT, width: i32, height: i32, misc: u32) -> Result<Layer> {
		let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
		let texture = self.create_formatted(format, width, height, bind, D3D11_USAGE_DEFAULT, 0, misc)?;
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
		self.fill(layer, [0.0; 4]);
	}

	/// 涂满一种颜色，预乘透明度。
	pub fn fill(&self, layer: &Layer, color: [f32; 4]) {
		unsafe { self.context.ClearRenderTargetView(&layer.target, &color) };
	}

	/// 画一个分区的玻璃。
	pub fn draw_glass(&self, layer: &Layer, panel: &Panel, wallpaper: &Wallpaper, stack: Option<&Stack>, look: &Look) -> Result<()> {
		let q = &self.quality;
		let standard = GlassQuality::STANDARD;
		// 刚换到材质不同的标签时，从原来的材质过渡过来。
		let material = look.mix.map_or(panel.skin.material, |(from, t)| panel.skin.material.blend_from(&from, t));
		let plain = (q.percent, q.samples, q.antialias, q.lighting, material.shine) == (standard.percent, standard.samples, standard.antialias, standard.lighting, 100);
		let shader = match () {
			// 核对画面时用的完整着色器什么都认得。
			() if (wallpaper.screen || wallpaper.hdr) && self.turns => shader(&self.device, &self.beyond, SCREEN_GLASS)?,
			() if plain => &self.glass,
			() => self.flexible()?,
		};
		let outer = panel.bounds.inflate(panel.metrics.margin);
		let (width, height) = (outer.width(), outer.height());
		self.clear(layer);
		let paint = |target: &Layer, (w, h): (i32, i32)| {
			let ratio = [width as f32 / w as f32, height as f32 / h as f32];
			let values = glass_constants(panel, &material, q, ratio, wallpaper, stack.map(|s| s.area), look);
			unsafe { self.context.UpdateSubresource(&self.glass_constants, 0, None, values.as_ptr().cast(), 0, 0) };
			self.prepare(&target.target, shader, &self.glass_constants, false);
			self.draw(Rect::new(0, 0, w, h), [Some(&wallpaper.view), stack.map(|s| s.view)]);
			self.unbind();
		};
		if q.percent == 100 {
			paint(layer, (width, height));
			return Ok(());
		}
		// 先按画质的比例画，再缩放到原来的大小。
		self.draw_resized(layer, (width, height), |v| v * q.percent / 100, paint)
	}

	/// 画一块毛玻璃，模糊的是 `paper` 在它后面的部分。`scale` 是缩小到几成再模糊。
	pub fn draw_frost(&self, layer: &Layer, panel: &Panel, paper: &Wallpaper, scale: f64) -> Result<()> {
		let shader = shader(&self.device, &self.frost, FROST)?;
		let (width, height) = (panel.bounds.width(), panel.bounds.height());
		self.clear(layer);
		self.draw_resized(layer, (width, height), |v| (f64::from(v) * scale).round() as i32, |target, (w, h)| {
			let ratio = [width as f32 / w as f32, height as f32 / h as f32];
			let values = glass_constants(panel, &panel.skin.material, &self.quality, ratio, paper, None, &Look::default());
			unsafe { self.context.UpdateSubresource(&self.glass_constants, 0, None, values.as_ptr().cast(), 0, 0) };
			self.prepare(&target.target, shader, &self.glass_constants, false);
			self.draw(Rect::new(0, 0, w, h), [Some(&paper.view), None]);
			self.unbind();
		})
	}

	/// 先画小一些的一张，再放大到 `layer` 里原来的大小。
	fn draw_resized(&self, layer: &Layer, (width, height): (i32, i32), scaled: impl Fn(i32) -> i32, paint: impl Fn(&Layer, (i32, i32))) -> Result<()> {
		let small = (scaled(width).max(1), scaled(height).max(1));
		let reached = self.reached.get();
		self.reached.set((reached.0.max(small.0), reached.1.max(small.1)));
		let mut resized = self.resized.borrow_mut();
		if resized.as_ref().is_none_or(|r| r.width < small.0 || r.height < small.1) {
			// 不够大时一次换成放得下整张 `layer` 的，展开分区时不会每次刷新都重建。
			let room = resized.take().map_or((0, 0), |r| (scaled(layer.width).max(r.width), scaled(layer.height).max(r.height)));
			// 普通的纹理放在驱动的池子里，换几次就撑大一截，放掉也不还。
			*resized = Some(self.create_temporary_layer(small.0.max(room.0), small.1.max(room.1))?);
		}
		let resized = resized.as_ref().expect("刚建好");
		self.clear(resized);
		paint(resized, small);
		let whole = |v: i32, part: i32, all: i32| (i64::from(v) * i64::from(all) / i64::from(part)) as i32;
		self.draw_layer(layer, &resized.view, (whole(resized.width, small.0, width), whole(resized.height, small.1, height)), (0, 0), Rect::new(0, 0, width, height));
		Ok(())
	}

	/// 还在不停地画时也收拾一次：上次收拾以来只用到不到一半大，就放掉，下次按用得着的大小重建。
	pub fn tidy_resized(&self) {
		let (width, height) = self.reached.take();
		self.resized.borrow_mut().take_if(|r| 2 * width * height < r.width * r.height);
	}

	/// 放掉缩放用的中间画面。返回原来有没有。
	pub fn release_resized(&self) -> bool {
		self.resized.take().is_some()
	}

	/// 收下后台建好的 [`screen_glass`]。
	pub fn prime(&self, shader: ID3D11PixelShader) {
		let _ = self.beyond.set(shader);
	}

	/// 透出屏幕画面用的着色器已经建好了。
	pub fn is_primed(&self) -> bool {
		self.beyond.get().is_some()
	}

	fn flexible(&self) -> Result<&ID3D11PixelShader> {
		shader(&self.device, &self.flexible, FLEXIBLE_GLASS)
	}

	/// 在已有的画面上叠一个分区的背景颜色、边框和标题栏的压暗，有 `backing` 时先垫上模糊的壁纸。
	///
	/// 位置和 [`Self::draw_glass`] 一样，`title` 是标题栏在画面里的范围。
	pub fn draw_plate(&self, layer: &Layer, panel: &Panel, title: [f32; 4], backing: Option<Backing>) {
		let Panel { bounds, metrics, skin } = panel;
		if backing.is_none() && (skin.surface[3], skin.edge[3], skin.shade) == (0.0, 0.0, 0.0) {
			return;
		}
		let outer = bounds.inflate(metrics.margin);
		let margin = metrics.margin as f32;
		// 屏幕上的一点在壁纸里的位置。
		let map = |paper: &Wallpaper| {
			let (w, h) = (paper.width as f32, paper.height as f32);
			[1.0 / w, 1.0 / h, (outer.left - paper.left) as f32 / w, (outer.top - paper.top) as f32 / h]
		};
		let before = backing.and_then(|b| b.before);
		let rows: [[f32; 4]; 8] = [
			[margin, margin, margin + bounds.width() as f32, margin + bounds.height() as f32],
			title,
			skin.surface,
			skin.edge,
			[metrics.radius, metrics.border as f32, skin.shade, if backing.is_some() { 1.0 } else { 0.0 }],
			backing.map_or([0.0; 4], |b| map(b.paper)),
			before.map_or([0.0; 4], |b| map(b.0)),
			[before.map_or(1.0, |b| b.1), 0.0, 0.0, 0.0],
		];
		unsafe { self.context.UpdateSubresource(&self.plate_constants, 0, None, rows.as_ptr().cast(), 0, 0) };
		self.prepare(&layer.target, &self.plate, &self.plate_constants, true);
		self.draw(Rect::new(0, 0, outer.width(), outer.height()), [backing.map(|b| &b.paper.view), before.map(|b| &b.0.view)]);
		self.unbind();
	}

	/// 在表面上叠几片光晕。`shift` 是分区左上角在表面里的位置，`origin` 是分区的中心，只画 `clip` 以内。后两个和光晕都相对分区左上角。
	pub fn draw_halos(&self, surface: &IDXGISurface, shift: (i32, i32), origin: [f32; 2], clip: Rect, halos: &[Halo]) -> Result<()> {
		let mut target = None;
		unsafe { self.device.CreateRenderTargetView(&surface.cast::<ID3D11Texture2D>()?, None, Some(&mut target))? };
		let target = target.unwrap();
		if self.glow.get().is_none() {
			let mut shader = None;
			unsafe { self.device.CreatePixelShader(GLOW, None, Some(&mut shader))? };
			let _ = self.glow.set((shader.unwrap(), constant_buffer(&self.device, GLOW_FLOATS)?));
		}
		let (shader, constants) = self.glow.get().expect("刚建好");
		self.prepare(&target, shader, constants, true);
		let to = |[x, y]: [f32; 2]| [x + shift.0 as f32, y + shift.1 as f32];
		for halo in halos {
			let Some(shown) = halo.area.intersect(clip) else {
				continue;
			};
			let area = halo.area.offset(shift.0, shift.1);
			let ([r, g, b], strength) = halo.color;
			let ([x, y], [middle_x, middle_y], (ice, cell, size)) = (to(halo.center), to(origin), halo.ice);
			let rows: [[f32; 4]; GLOW_FLOATS / 4] = [
				[area.left as f32, area.top as f32, area.right as f32, area.bottom as f32],
				[r, g, b, strength],
				[x, y, halo.radius, halo.corner],
				[middle_x, middle_y, cell, ice],
				[1.8 * cell / size, 0.0, 0.0, 0.0],
			];
			unsafe { self.context.UpdateSubresource(constants, 0, None, rows.as_ptr().cast(), 0, 0) };
			self.draw(shown.offset(shift.0, shift.1), [None, None]);
		}
		self.unbind();
		Ok(())
	}

	/// 按预乘透明度把 `source` 叠进 `target`。`at` 是来源左上角在目标里的位置，只画 `clip` 以内。
	pub fn draw_layer(&self, target: &Layer, source: &ID3D11ShaderResourceView, size: (i32, i32), at: (i32, i32), clip: Rect) {
		self.draw_layer_with(&self.layer, target, source, size, at, clip);
	}

	fn draw_layer_with(&self, shader: &ID3D11PixelShader, target: &Layer, source: &ID3D11ShaderResourceView, size: (i32, i32), at: (i32, i32), clip: Rect) {
		let whole = Rect::new(at.0, at.1, size.0, size.1);
		let Some(area) = whole.intersect(clip).and_then(|r| r.intersect(Rect::new(0, 0, target.width, target.height))) else {
			return;
		};
		let (width, height) = (size.0 as f32, size.1 as f32);
		let values: [f32; 8] = [1.0 / width, 1.0 / height, -at.0 as f32 / width, -at.1 as f32 / height, 1.0, 0.0, 0.0, 0.0];
		unsafe { self.context.UpdateSubresource(&self.layer_constants, 0, None, values.as_ptr().cast(), 0, 0) };
		self.prepare(&target.target, shader, &self.layer_constants, true);
		self.draw(area, [Some(source), None]);
		self.unbind();
	}

	/// 把清晰的壁纸画到 `target` 里，`area` 是 `target` 对应的屏幕范围。
	pub fn draw_paper(&self, target: &Layer, paper: &Wallpaper, area: Rect) -> Result<()> {
		let layer = if paper.turned { shader(&self.device, &self.turned, TURNED)? } else { &self.layer };
		self.draw_layer_with(layer, target, &paper.view, (paper.width, paper.height), (paper.left - area.left, paper.top - area.top), Rect::new(0, 0, area.width(), area.height()));
		Ok(())
	}

	/// 缩成边长四分之一的一张，停止取景以后先顶着用。
	pub fn shrink(&self, paper: &Wallpaper) -> Result<Wallpaper> {
		let format = if paper.hdr { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM };
		let small = self.create_layer_with(format, paper.width / 4, paper.height / 4, D3D11_RESOURCE_MISC_SHARED.0 as u32)?;
		let size = (small.width, small.height);
		self.draw_layer(&small, &paper.view, size, (0, 0), Rect::new(0, 0, size.0, size.1));
		Ok(Wallpaper { view: small.view, ..paper.clone() })
	}

	/// 让驱动真正收回刚释放的纹理。只释放引用时，要等之后又有绘制才会处理，静止时就一直占着。
	pub fn reclaim(&self) -> Result<()> {
		let dot = self.create_temporary_layer(1, 1)?;
		for _ in 0..8 {
			self.clear(&dot);
			self.finish()?;
		}
		Ok(())
	}

	/// 用 `shader` 比这两张纹理，`area` 里有多少像素留了下来。要等显卡做完。
	fn count(&self, shader: &ID3D11PixelShader, area: Rect, textures: [&ID3D11ShaderResourceView; 2]) -> Result<u64> {
		let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_OCCLUSION, MiscFlags: 0 };
		let mut query = None;
		unsafe {
			self.device.CreateQuery(&desc, Some(&mut query))?;
			let (query, c) = (query.unwrap(), &self.context);
			c.OMSetRenderTargets(None, None);
			c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
			c.VSSetShader(&self.vertex, None);
			c.PSSetShader(shader, None);
			c.Begin(&query);
			self.draw(area, textures.map(Some));
			c.End(&query);
			self.unbind();
			self.finish()?;
			let mut count = 0u64;
			c.GetData(&query, Some((&raw mut count).cast()), size_of_val(&count) as u32, 0)?;
			Ok(count)
		}
	}

	/// 屏幕画面 `paper` 里有没有窗口自己。`face` 是自己画的，左上角在屏幕上的 `at`，没画的地方是透明的。看不出来时是空的。
	///
	/// 只看不透明的字和图案在不在原处。后面的窗口碰巧是同一种颜色时，挪开几个像素再比也一样，据此分得开。
	pub fn echoes(&self, paper: &Wallpaper, face: &Layer, at: Point) -> Result<Option<bool>> {
		/// 自己画的东西太少就看不出来。
		const ENOUGH: u64 = 400;
		if paper.hdr {
			return Ok(None);
		}
		let whole = Rect::new(at.x, at.y, face.width, face.height);
		let place = Rect::new(paper.left, paper.top, paper.width, paper.height);
		// 伸到显示器外面的不比。
		let Some(inside) = whole.intersect(place).map(|r| r.offset(-at.x, -at.y)) else {
			return Ok(None);
		};
		let shader = shader(&self.device, &self.echo, ECHO)?;
		let own = self.count(shader, inside, [&face.view, &face.view])?;
		if own < ENOUGH {
			return Ok(None);
		}
		let part = self.create_temporary_layer(face.width, face.height)?;
		let matching = |dx: i32, dy: i32| {
			self.clear(&part);
			let Some(from) = whole.offset(dx, dy).intersect(place) else {
				return Ok(0);
			};
			let (x, y) = (from.left - whole.left - dx, from.top - whole.top - dy);
			let from = from.offset(-place.left, -place.top);
			let area = D3D11_BOX { left: from.left as u32, top: from.top as u32, front: 0, right: from.right as u32, bottom: from.bottom as u32, back: 1 };
			unsafe { self.context.CopySubresourceRegion(&part.texture, 0, x as u32, y as u32, 0, &paper.view.GetResource()?, 0, Some(&area)) };
			self.count(shader, inside, [&part.view, &face.view])
		};
		let there = matching(0, 0)?;
		if there * 2 < own {
			return Ok(Some(false));
		}
		let beside = matching(5, 3)?.min(matching(-7, 6)?);
		Ok((beside * 4 < there * 3).then_some(true))
	}

	/// 两张一样大的纹理在 `areas` 里有没有不一样的像素。显卡忙得一直没有结果时也算有。
	pub fn differs(&self, before: &ID3D11ShaderResourceView, after: &ID3D11ShaderResourceView, areas: &[Rect]) -> Result<bool> {
		/// 结果通常不到一毫秒就有，最多等这么久，秒。
		const PATIENCE: f64 = 0.003;
		let shader = shader(&self.device, &self.changed, CHANGED)?;
		let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_OCCLUSION_PREDICATE, MiscFlags: 0 };
		let mut query = None;
		unsafe {
			self.device.CreateQuery(&desc, Some(&mut query))?;
			let (query, c) = (query.unwrap(), &self.context);
			c.OMSetRenderTargets(None, None);
			c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
			c.VSSetShader(&self.vertex, None);
			c.PSSetShader(shader, None);
			c.Begin(&query);
			areas.iter().for_each(|&area| self.draw(area, [Some(before), Some(after)]));
			c.End(&query);
			self.unbind();
			c.Flush();
			let start = now();
			loop {
				// 没做完时返回 S_FALSE，不改写结果。
				let mut answer = windows::core::BOOL(-1);
				c.GetData(&query, Some((&raw mut answer).cast()), size_of_val(&answer) as u32, 0)?;
				if answer.0 != -1 {
					return Ok(answer.as_bool());
				}
				if now() - start > PATIENCE {
					return Ok(true);
				}
				std::hint::spin_loop();
			}
		}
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

/// 用到才建的着色器。
fn shader<'a>(device: &ID3D11Device, slot: &'a OnceCell<ID3D11PixelShader>, code: &[u8]) -> Result<&'a ID3D11PixelShader> {
	if let Some(shader) = slot.get() {
		return Ok(shader);
	}
	let made = pixel_shader(device, code)?;
	Ok(slot.get_or_init(|| made))
}

fn pixel_shader(device: &ID3D11Device, code: &[u8]) -> Result<ID3D11PixelShader> {
	let mut made = None;
	unsafe { device.CreatePixelShader(code, None, Some(&mut made))? };
	Ok(made.unwrap())
}

/// 建透出屏幕画面用的着色器。驱动第一次见到它要编译将近 0.2 秒，所以能在后台先建好，再交给 [`Gpu::prime`]。
pub fn screen_glass(device: &ID3D11Device) -> Result<ID3D11PixelShader> {
	pixel_shader(device, SCREEN_GLASS)
}

/// 玻璃着色器的全部参数。`ratio` 是屏幕上的像素比画面里的大多少倍。
fn glass_constants(panel: &Panel, m: &GlassStyle, quality: &GlassQuality, ratio: [f32; 2], wallpaper: &Wallpaper, stack: Option<Rect>, look: &Look) -> [f32; GLASS_FLOATS] {
	let Panel { bounds, metrics, skin } = panel;
	let row = |values: [i16; 4]| values.map(f32::from);
	let part = |value: i16| f32::from(value) * 0.01;
	let outer = bounds.inflate(metrics.margin);
	let margin = metrics.margin as f32;
	let (width, height) = (outer.width() as f32, outer.height() as f32);
	let (screen_width, screen_height) = (wallpaper.width as f32, wallpaper.height as f32);
	let layer = stack.map_or([0.0; 4], |area| {
		let (w, h) = (area.width() as f32, area.height() as f32);
		[screen_width / w, screen_height / h, (wallpaper.left - area.left) as f32 / w, (wallpaper.top - area.top) as f32 / h]
	});
	let rows: [[f32; 4]; GLASS_ROWS] = [
		// size、offset
		[width, height, (outer.left - wallpaper.left) as f32, (outer.top - wallpaper.top) as f32],
		// pixel、radius、scale
		[1.0 / screen_width, 1.0 / screen_height, metrics.radius, metrics.scale],
		// strength、softness、dispersion、shine
		[part(m.refraction), f32::from(m.softness), part(m.dispersion), part(m.shine)],
		// pointer、hover、hasImage
		[look.pointer[0], look.pointer[1], look.hover, 1.0],
		// inverseRatio、margin、advanced
		[ratio[0], ratio[1], margin, 1.0],
		// samples、aa、lighting、hdr
		[quality.samples as f32, quality.antialias as f32, quality.lighting as f32, if wallpaper.hdr { 1.0 } else { 0.0 }],
		look.travel,
		look.landing,
		// mState：拖放目标、标签胶囊、壁纸横竖对调（正式版这里是全屏，着色器没有用到）、可读性
		[if look.target { 1.0 } else { 0.0 }, part(m.tab), if wallpaper.turned { 1.0 } else { 0.0 }, part(m.readability)],
		look.title,
		look.scroll,
		look.icon,
		// mGlow，最后一项小于 0 时是深色文字
		[look.tint[0], look.tint[1], look.tint[2], if skin.light { -1.0 } else { 1.0 }],
		look.link,
		look.elastic,
		look.capsule,
		look.near,
		// Width、Thickness、Curve、Magnify
		row([m.width, m.thickness, m.curve, m.magnify]),
		// Compress、Double、Caustics、Continuity
		row([m.compress, m.double, m.caustics, m.continuity]),
		// EdgeBlur、Grain、Ice、IceScale
		row([m.edge_blur, m.grain, m.ice, m.ice_scale]),
		// Saturation、Brightness、Contrast、Tint
		row([m.saturation, m.brightness, m.contrast, m.tint]),
		// TintHue、Iridescence、ShineWidth、Angle
		row([m.tint_hue, m.iridescence, m.shine_width, m.angle]),
		// LightHue、LightColor、Fill、Fresnel
		row([m.light_hue, m.light_color, m.fill, m.fresnel]),
		// Reflection、Clarity、InnerLight、Ambient
		row([m.reflection, m.clarity, m.inner_light, m.ambient]),
		// Bloom、InnerShadow、Shadow、Elevation
		row([m.bloom, m.inner_shadow, m.shadow, m.elevation]),
		// ShadowSoftness、Occlusion、Pointer、Lift
		row([m.shadow_softness, m.occlusion, m.pointer, m.lift]),
		// Readability、liveDisplay、CenterZoom、FillAngle
		row([m.readability, i16::from(wallpaper.screen), m.center_zoom, m.fill_angle]),
		// FillHue、FillColor、rippleCount、lampCount
		[f32::from(m.fill_hue), f32::from(m.fill_color), look.wave_count as f32, look.lamp_count as f32],
		// liveClip
		[0.0; 4],
		layer,
	];
	let mut values = [0.0; GLASS_FLOATS];
	for (to, from) in values.iter_mut().zip(rows.iter().chain(&look.waves).chain(&look.lamps).flatten()) {
		*to = *from;
	}
	values
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_window_finds_itself_on_the_screen() {
		let options = DeviceOptions::default();
		let (device, context) = create_device(&options).unwrap();
		let gpu = Gpu::new(device, context, &options).unwrap();
		let (screen, own, at) = ((640usize, 480usize), (300usize, 200usize), Point { x: 1100, y: 80 });
		// 窗口自己画的：几行两像素宽的竖笔画，别处透明。
		let stroke = |x: usize, y: usize| x % 9 < 2 && y % 20 < 12;
		let white = [250u8, 250, 250, 255];
		let make = |(width, height): (usize, usize), color: &dyn Fn(usize, usize) -> [u8; 4]| {
			let pixels: Vec<[u8; 4]> = (0..width * height).map(|i| color(i % width, i / width)).collect();
			let layer = gpu.create_layer(width as i32, height as i32).unwrap();
			unsafe { gpu.context.UpdateSubresource(&layer.texture, 0, None, pixels.as_ptr().cast(), width as u32 * 4, 0) };
			layer
		};
		let face = make(own, &|x, y| if stroke(x, y) { white } else { [0; 4] });
		let place = Rect::new(1000, 0, screen.0 as i32, screen.1 as i32);
		let echoes = |color: &dyn Fn(usize, usize) -> [u8; 4], at: Point| gpu.echoes(&Wallpaper::new(make(screen, color).view, place), &face, at).unwrap();
		let inside = |x: usize, y: usize| (100..100 + own.0).contains(&x) && (80..80 + own.1).contains(&y);
		// 屏幕上有它自己，颜色差一点点也认得。
		let with = |x: usize, y: usize| if inside(x, y) && stroke(x - 100, y - 80) { [248, 249, 250, 255] } else { [40, 30, 20, 255] };
		assert_eq!(echoes(&with, at), Some(true));
		// 后面是别的东西。
		assert_eq!(echoes(&|x, y| [x as u8, y as u8, 90, 255], at), Some(false));
		// 后面是一片和字同样颜色的白，说不准，但不能当成是自己。
		assert_eq!(echoes(&|_, _| white, at), None);
		// 有一半伸到显示器外面也认得出来。
		let edge = |x: usize, y: usize| if x < 150 && (80..280).contains(&y) && stroke(x + 100, y - 80) { white } else { [40, 30, 20, 255] };
		assert_eq!(echoes(&edge, Point { x: 900, y: 80 }), Some(true));
		// 自己什么也没有画。
		let empty = make(own, &|_, _| [0; 4]);
		assert_eq!(gpu.echoes(&Wallpaper::new(make(screen, &with).view, place), &empty, at).unwrap(), None);
	}

	#[test]
	fn the_resized_picture_grows_once_and_shrinks_while_drawing_goes_on() {
		let options = DeviceOptions::default();
		let (device, context) = create_device(&options).unwrap();
		let gpu = Gpu::new(device, context, &options).unwrap();
		let layer = gpu.create_layer(400, 300).unwrap();
		let size = || gpu.resized.borrow().as_ref().map(|r| (r.width, r.height));
		let draw = |width, height| {
			gpu.draw_resized(&layer, (width, height), |v| v * 150 / 100, |target, small| assert!(target.width >= small.0 && target.height >= small.1)).unwrap();
			size()
		};
		// 展开时只重建一次，直接放得下整张。
		assert_eq!([draw(400, 40), draw(400, 44), draw(400, 48), draw(200, 300)], [Some((600, 60)), Some((600, 450)), Some((600, 450)), Some((600, 450))]);
		// 还用得着这么大时留着，只剩标题栏了就换小的，一直不用就放掉。
		gpu.tidy_resized();
		assert_eq!([size(), draw(400, 40)], [Some((600, 450)); 2]);
		gpu.tidy_resized();
		assert_eq!([size(), draw(400, 40)], [None, Some((600, 60))]);
		gpu.tidy_resized();
		assert_eq!(size(), Some((600, 60)));
		gpu.tidy_resized();
		assert_eq!(size(), None);
	}
}
