//! 窗口底下的一层：模糊的壁纸、模糊的后面，或者会动的液态玻璃。
//!
//! 画在自己的画面里，挂在界面的下面，换一帧、鼠标动一下都不用重画界面。
//! 后面的画面能取就取，取不到用静态壁纸，再没有就让窗口垫系统的亚克力。

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{IDCompositionDesktopDevice, IDCompositionVisual2};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_SWAP_CHAIN_FLAG, IDXGISwapChain1};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{InSendMessage, PostMessageW};
use windows::core::Result;

use super::window::{MIRRORED, area_of, swap_chain};
use crate::desktop::host::on_real_desktop;
use crate::film::stripes;
use crate::gpu::{DeviceOptions, Gpu, Layer, Panel, Wallpaper};
use crate::metrics::{log, now};
use crate::mirror::{Mirror, covering};
use crate::model::{Metrics, Point, Rect};
use crate::motion::{Look, Manner, Motion, Pace, Scene};
use crate::settings::glass::{GlassQuality, GlassStyle};
use crate::skin::Skin;
use crate::wallpaper;

/// 窗口底下垫什么。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Fill {
	/// 没画到的地方直接透出后面。
	#[default]
	Bare,
	/// 系统的亚克力。
	Acrylic,
	/// 模糊的静态壁纸，后一项是多模糊。读不出壁纸就什么也不垫。
	Paper(f64),
	/// 模糊窗口后面的画面，取不到就垫系统的亚克力。后一项是按浮点格式取，HDR 显示器用。
	Frost(f64, bool),
	Glass(Glass),
}

/// 液态玻璃的一块。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glass {
	pub style: GlassStyle,
	pub quality: GlassQuality,
	/// 上面放的是深色文字。
	pub light: bool,
	/// 可以取屏幕上的画面。
	pub live: bool,
	/// 按浮点格式取，HDR 显示器用。
	pub hdr: bool,
	/// 不能取的时候折射静态壁纸，不然垫系统的亚克力。
	pub backup: bool,
	/// 系统开着动画效果。
	pub animated: bool,
}

impl Fill {
	/// 从哪里来的画面。只改材质时不用重新取。
	fn origin(&self) -> Origin {
		match *self {
			Self::Bare | Self::Acrylic => Origin::Nothing,
			Self::Paper(radius) => Origin::Soft(radius),
			Self::Frost(_, hdr) => Origin::Screen(hdr),
			Self::Glass(glass) if glass.live => Origin::Screen(glass.hdr),
			Self::Glass(glass) if glass.backup => Origin::Sharp,
			Self::Glass(_) => Origin::Nothing,
		}
	}

	/// 取不到屏幕上的画面，还能用什么。
	fn spare(&self) -> Origin {
		match self {
			Self::Glass(glass) if glass.backup => Origin::Sharp,
			_ => Origin::Nothing,
		}
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Origin {
	Nothing,
	/// 屏幕上在窗口后面的画面，是不是按浮点格式取。
	Screen(bool),
	/// 静态壁纸。
	Sharp,
	/// 模糊过的静态壁纸。
	Soft(f64),
}

/// 现在垫着的是什么。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
	/// 没有画面，透过去的是系统的亚克力，或者什么也没有。
	#[default]
	Nothing,
	/// 要垫的东西画不出来。
	Failed,
	Still,
	/// 屏幕上的画面。
	Live,
}

pub struct Backdrop {
	gpu: Gpu,
	chain: IDXGISwapChain1,
	pub visual: IDCompositionVisual2,
	layer: Layer,
	/// 玻璃的下拉列表用：画好的界面、它和底下合起来的样子，还有列表的玻璃。
	whole: Option<(Layer, Layer)>,
	list: Option<Layer>,
	fill: Fill,
	/// 圆角，DIP。
	corner: f32,
	/// 上面多高的一条是标题栏，DIP。
	pub caption: f32,
	origin: Origin,
	mirror: Option<Mirror>,
	paper: Option<Wallpaper>,
	/// 从哪块显示器取的，0 是还没有取。
	monitor: isize,
	/// 窗口动过，要对一下是不是还在那块显示器上、上面盖着哪些窗口。
	late: bool,
	motion: Motion,
	/// 鼠标在窗口里的位置，像素。
	pointer: Option<[f32; 2]>,
	/// 正在拖窗口。
	pub moving: bool,
	/// 要重画。
	pub dirty: bool,
	/// 上次画的时候。
	drawn: f64,
	/// 不是用户的桌面时不取景，也不读壁纸。
	real: bool,
	asleep: bool,
}

/// 窗口所在的显示器和它的范围。
fn monitor_of(window: HWND) -> (HMONITOR, Rect) {
	unsafe {
		let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
		let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
		let _ = GetMonitorInfoW(monitor, &mut info);
		let area = info.rcMonitor;
		(monitor, Rect { left: area.left, top: area.top, right: area.right, bottom: area.bottom })
	}
}

/// 让窗口过一会儿来叫 [`Backdrop::arrived`]。
fn call(window: HWND) {
	let _ = unsafe { PostMessageW(Some(window), MIRRORED, WPARAM(0), LPARAM(0)) };
}

impl Backdrop {
	pub fn new(device: &ID3D11Device, composition: &IDCompositionDesktopDevice, size: (u32, u32)) -> Result<Self> {
		unsafe {
			let gpu = Gpu::new(device.clone(), device.GetImmediateContext()?, &DeviceOptions::default())?;
			let chain = swap_chain(device, size)?;
			let visual = composition.CreateVisual()?;
			visual.SetContent(&chain)?;
			Ok(Self {
				layer: gpu.create_layer(size.0 as i32, size.1 as i32)?,
				gpu,
				chain,
				visual,
				whole: None,
				list: None,
				fill: Fill::Bare,
				corner: 0.0,
				caption: 0.0,
				origin: Origin::Nothing,
				mirror: None,
				paper: None,
				monitor: 0,
				late: false,
				motion: Motion::default(),
				pointer: None,
				moving: false,
				dirty: true,
				drawn: 0.0,
				real: on_real_desktop(),
				asleep: false,
			})
		}
	}

	/// 换一种垫法。
	pub fn wear(&mut self, fill: Fill, corner: f32, window: HWND) {
		if (self.fill, self.corner) == (fill, corner) {
			return;
		}
		let same = self.fill.origin() == fill.origin();
		(self.fill, self.corner, self.dirty) = (fill, corner, true);
		if !same {
			self.fetch(window);
		} else if let Some(mirror) = &self.mirror {
			mirror.pace(self.interval());
		}
	}

	pub fn resize(&mut self, size: (u32, u32)) -> Result<()> {
		if (self.layer.width, self.layer.height) != (size.0 as i32, size.1 as i32) {
			unsafe { self.chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))? };
			self.layer = self.gpu.create_layer(size.0 as i32, size.1 as i32)?;
			self.whole = None;
		}
		self.dirty = true;
		Ok(())
	}

	pub fn shown(&self) -> Shown {
		match (&self.paper, &self.mirror) {
			(None, _) => Shown::Nothing,
			(Some(_), Some(_)) => Shown::Live,
			(Some(_), None) if matches!(self.origin, Origin::Screen(_)) => Shown::Live,
			(Some(_), None) => Shown::Still,
		}
	}

	/// 窗口看不见时不取景，也不动。
	pub fn sleep(&mut self, asleep: bool, window: HWND) {
		if self.asleep == asleep {
			return;
		}
		self.asleep = asleep;
		if asleep {
			self.mirror = None;
			(self.motion, self.pointer, self.moving) = (Motion::default(), None, false);
		} else {
			self.fetch(window);
		}
	}

	/// 窗口动了，或者别的窗口盖了上来。这条消息常常是别的程序等着处理完的，这时调用取景会被系统拒绝（RPC_E_CANTCALLOUT_ININPUTSYNCCALL），所以过一会儿再对。
	pub fn moved(&mut self, window: HWND) {
		self.dirty = true;
		if !self.late && !self.asleep && self.origin != Origin::Nothing {
			self.late = true;
			call(window);
		}
	}

	fn catch_up(&mut self, window: HWND) {
		self.late = false;
		if self.asleep || self.origin == Origin::Nothing {
			return;
		}
		if monitor_of(window).0.0 as isize != self.monitor {
			self.fetch(window);
			return;
		}
		if let Some(mirror) = &mut self.mirror
			&& let Err(error) = mirror.exclude(covering(window, area_of(window)))
		{
			log(format_args!("不再取屏幕画面：{error}"));
			self.fall_back(window);
		}
	}

	fn interval(&self) -> std::time::Duration {
		let quality = if let Fill::Glass(glass) = &self.fill { glass.quality } else { GlassQuality::STANDARD };
		std::time::Duration::from_secs_f64(Pace::new(&quality, true, false, false).interval)
	}

	/// 按现在的垫法重新取画面。
	fn fetch(&mut self, window: HWND) {
		self.origin = self.fill.origin();
		(self.mirror, self.paper, self.dirty) = (None, None, true);
		if self.real && matches!(self.origin, Origin::Screen(_)) && unsafe { InSendMessage() }.as_bool() {
			// 别的程序正等着，现在打不开取景。
			(self.monitor, self.late) = (0, true);
			call(window);
			return;
		}
		let (monitor, place) = monitor_of(window);
		self.monitor = monitor.0 as isize;
		if let (Origin::Screen(hdr), true) = (self.origin, self.real) {
			match Mirror::open(&self.gpu.device, (monitor, place, hdr), covering(window, area_of(window)), window, MIRRORED) {
				Ok(mirror) => {
					mirror.pace(self.interval());
					self.mirror = Some(mirror);
				}
				Err(error) => {
					log(format_args!("不能取窗口后面的画面：{error}"));
					self.origin = self.fill.spare();
				}
			}
		}
		self.still(place);
	}

	/// 取景中断了。
	fn fall_back(&mut self, window: HWND) {
		(self.mirror, self.paper, self.origin, self.dirty) = (None, None, self.fill.spare(), true);
		self.still(monitor_of(window).1);
	}

	/// 静态的画面现在就读。
	fn still(&mut self, place: Rect) {
		let read = |blur: Option<f64>| unsafe {
			let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
			match blur {
				Some(radius) => wallpaper::blurred(&self.gpu, &wic, place, radius),
				None => wallpaper::sharp(&self.gpu, &wic, place),
			}
		};
		let made = match self.origin {
			Origin::Nothing => return,
			// 等第一帧。
			Origin::Screen(_) if self.real => return,
			// 自动检查时不读壁纸，也不取屏幕。
			origin if !self.real => stripes(&self.gpu, place, origin == Origin::Screen(true)),
			Origin::Soft(radius) => read(Some(radius)),
			Origin::Sharp | Origin::Screen(_) => read(None),
		};
		self.paper = made.inspect_err(|error| log(format_args!("读不出窗口底下的壁纸：{error}"))).ok();
	}

	/// 屏幕上的画面送来了新的一帧，或者窗口动过。返回垫着的东西变了没有。
	pub fn arrived(&mut self, window: HWND) -> bool {
		let before = self.shown();
		// 变了的都在窗口范围以外时，换上新的一帧就行，不用重画。
		let elsewhere = self.paper.is_some() && self.mirror.as_mut().is_some_and(|m| matches!(m.look(&self.gpu, &[area_of(window)]), Ok(Some(false))));
		if self.late || !elsewhere {
			// 先看有没有窗口盖上来，不然这一帧里会有它。
			self.dirty = true;
			self.catch_up(window);
		}
		if let Some(mirror) = &mut self.mirror {
			match mirror.next(&self.gpu) {
				Ok(Some(paper)) => self.paper = Some(paper),
				Ok(None) => {}
				Err(error) => {
					log(format_args!("重新取窗口后面的画面：{error}"));
					self.fetch(window);
				}
			}
		}
		self.shown() != before
	}

	/// 该核对一下取来的画面里有没有窗口自己了。
	pub fn doubtful(&self) -> bool {
		self.paper.is_some() && self.mirror.as_ref().is_some_and(|m| m.trust.due(now()))
	}

	/// 核对取来的画面里有没有窗口自己，`paint` 把界面画到给它的一张透明的画面上。返回垫着的东西变了没有。
	pub fn check(&mut self, window: HWND, paint: impl FnOnce(&ID3D11Texture2D) -> Result<()>) -> bool {
		let before = self.shown();
		let (Some(paper), Some(mirror)) = (&self.paper, &mut self.mirror) else {
			return false;
		};
		let gpu = &self.gpu;
		let checked = gpu.create_temporary_layer(self.layer.width, self.layer.height).and_then(|face| {
			gpu.clear(&face);
			paint(&face.texture)?;
			let area = area_of(window);
			mirror.check(gpu, paper, &face, Point { x: area.left, y: area.top })
		});
		match checked {
			Ok(None | Some(true)) => {}
			// 等按新名单拍的。
			Ok(Some(false)) => (self.paper, self.dirty) = (None, true),
			Err(error) => {
				log(format_args!("不再取屏幕画面：{error}"));
				self.fall_back(window);
			}
		}
		self.shown() != before
	}

	pub fn point(&mut self, at: Option<(f32, f32)>) {
		let at = at.map(|(x, y)| [x, y]);
		if self.pointer != at && matches!(self.fill, Fill::Glass(_)) {
			(self.pointer, self.dirty) = (at, true);
		}
	}

	pub fn press(&mut self, (x, y): (f32, f32), scale: f32) {
		if matches!(self.fill, Fill::Glass(_)) {
			self.motion.press([x, y], now(), scale);
			self.dirty = true;
		}
	}

	/// 现在能不能画，限制了帧率时要等。空的是现在就能画，有数是再等几秒。
	pub fn wait(&self) -> Option<f64> {
		let left = self.drawn + self.interval().as_secs_f64() - 0.002 - now();
		(left > 0.0).then_some(left)
	}

	/// 重画，返回动效还在不在动。
	pub fn draw(&mut self, window: HWND, scale: f32) -> Result<bool> {
		self.dirty = false;
		self.drawn = now();
		let running = self.compose(area_of(window), scale)?;
		unsafe {
			let buffer: ID3D11Texture2D = self.chain.GetBuffer(0)?;
			self.gpu.context.CopyResource(&buffer, &self.layer.texture);
			// 不等刷新，等着的是上面的界面。
			self.chain.Present(0, DXGI_PRESENT(0)).ok()?;
		}
		Ok(running)
	}

	fn compose(&mut self, area: Rect, scale: f32) -> Result<bool> {
		let Some(paper) = self.paper.clone() else {
			self.gpu.clear(&self.layer);
			return Ok(false);
		};
		let (width, height) = (self.layer.width, self.layer.height);
		let bounds = Rect::new(area.left, area.top, width, height);
		let metrics = Metrics { margin: 0, radius: self.corner * scale, ..Metrics::new(scale) };
		match self.fill {
			Fill::Bare | Fill::Acrylic => self.gpu.clear(&self.layer),
			Fill::Paper(_) => {
				self.gpu.clear(&self.layer);
				let at = (paper.left - bounds.left, paper.top - bounds.top);
				self.gpu.draw_layer(&self.layer, &paper.view, (paper.width, paper.height), at, Rect::new(0, 0, width, height));
			}
			Fill::Frost(radius, _) => {
				self.gpu.quality = GlassQuality::STANDARD;
				self.gpu.draw_frost(&self.layer, &Panel { bounds, metrics, skin: &Skin::DEMO }, &paper, wallpaper::blur_scale(radius.clamp(1.0, 12.0)))?;
			}
			Fill::Glass(glass) => {
				let manner = Manner { style: glass.style, detail: Pace::new(&glass.quality, glass.animated, false, false).detail };
				let middle = [width as f32 / 2.0, height as f32 / 2.0];
				let scene = Scene {
					manner,
					scale,
					place: (bounds.left, bounds.top),
					outer: bounds,
					over: self.pointer.is_some(),
					pointer: Some(self.pointer.unwrap_or(middle)),
					target: self.moving && glass.animated && glass.quality.motion > 0,
					title: [0.0, 0.0, width as f32, self.caption * scale],
					..Default::default()
				};
				let (look, running) = self.motion.look(&scene, now());
				let skin = Skin { material: glass.style, light: glass.light, ..Skin::DEMO };
				self.gpu.quality = glass.quality;
				self.gpu.draw_glass(&self.layer, &Panel { bounds, metrics, skin: &skin }, &paper, None, &look)?;
				return Ok(running);
			}
		}
		Ok(false)
	}

	/// 盖在界面上的一块玻璃，折射的是窗口现在的样子。`face` 是画好的界面，`area` 是在窗口里的像素。
	pub fn lens(&mut self, face: &ID3D11Texture2D, area: Rect, corner: f32, scale: f32) -> Result<Option<ID3D11Texture2D>> {
		let Fill::Glass(glass) = self.fill else {
			return Ok(None);
		};
		if self.paper.is_none() {
			return Ok(None);
		}
		let (width, height) = (self.layer.width, self.layer.height);
		let (upper, whole) = match self.whole.take() {
			Some(kept) => kept,
			None => (self.gpu.create_temporary_layer(width, height)?, self.gpu.create_temporary_layer(width, height)?),
		};
		unsafe { self.gpu.context.CopyResource(&upper.texture, face) };
		let all = Rect::new(0, 0, width, height);
		self.gpu.clear(&whole);
		self.gpu.draw_layer(&whole, &self.layer.view, (width, height), (0, 0), all);
		self.gpu.draw_layer(&whole, &upper.view, (width, height), (0, 0), all);
		let list = match self.list.take().filter(|l| (l.width, l.height) == (area.width(), area.height())) {
			Some(list) => list,
			None => self.gpu.create_temporary_layer(area.width(), area.height())?,
		};
		let paper = Wallpaper::new(whole.view.clone(), all);
		let metrics = Metrics { margin: 0, radius: corner * scale, ..Metrics::new(scale) };
		let skin = Skin { material: glass.style, light: glass.light, ..Skin::DEMO };
		let inside = self.pointer.filter(|p| p[0] >= area.left as f32 && p[0] < area.right as f32 && p[1] >= area.top as f32 && p[1] < area.bottom as f32);
		let at = inside.map_or([area.width() as f32 / 2.0, area.height() as f32 / 2.0], |p| [p[0] - area.left as f32, p[1] - area.top as f32]);
		let look = Look { pointer: at, hover: if inside.is_some() { 1.0 } else { 0.0 }, ..Default::default() };
		self.gpu.quality = glass.quality;
		self.gpu.draw_glass(&list, &Panel { bounds: area, metrics, skin: &skin }, &paper, None, &look)?;
		let texture = list.texture.clone();
		(self.whole, self.list) = (Some((upper, whole)), Some(list));
		Ok(Some(texture))
	}

	/// 列表收起来了，用过的画面还回去。
	pub fn forget_list(&mut self) {
		(self.whole, self.list) = (None, None);
	}

	/// 现在这一层的画面，存图时合在一起。
	pub fn picture(&self) -> Result<Vec<u8>> {
		crate::snapshot::read(&self.gpu, &self.layer)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn glass(live: bool, backup: bool) -> Fill {
		Fill::Glass(Glass { style: GlassStyle::STANDARD, quality: GlassQuality::STANDARD, light: false, live, hdr: false, backup, animated: true })
	}

	#[test]
	fn the_screen_comes_before_the_wallpaper() {
		assert_eq!([glass(true, true).origin(), glass(false, true).origin(), glass(false, false).origin()], [Origin::Screen(false), Origin::Sharp, Origin::Nothing]);
		assert_eq!([glass(true, true).spare(), glass(true, false).spare(), Fill::Frost(6.0, false).spare()], [Origin::Sharp, Origin::Nothing, Origin::Nothing]);
		assert_eq!([Fill::Frost(6.0, true).origin(), Fill::Paper(4.0).origin(), Fill::Acrylic.origin()], [Origin::Screen(true), Origin::Soft(4.0), Origin::Nothing]);
	}
}
