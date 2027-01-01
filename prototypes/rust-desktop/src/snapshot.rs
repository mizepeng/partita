//! 把画面读回来：拖动的预览图要用，检查画得对不对时存成 PNG。

use std::path::Path;

use windows::Win32::Foundation::{GENERIC_WRITE, HWND};
use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING};
use windows::Win32::Graphics::Gdi::{
	BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
	CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HSTRING, Result};

use crate::gpu::{Gpu, Layer};

pub fn save(gpu: &Gpu, layer: &Layer, path: &Path) -> Result<()> {
	encode(&read(gpu, layer)?, layer.width as u32, layer.height as u32, path)
}

/// 读回像素，每个四字节，从上往下排。
pub fn read(gpu: &Gpu, layer: &Layer) -> Result<Vec<u8>> {
	let (width, height) = (layer.width as usize, layer.height as usize);
	let staging = gpu.create_texture(layer.width, layer.height, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32)?;
	let mut pixels = vec![0u8; width * height * 4];
	unsafe {
		gpu.context.CopyResource(&staging, &layer.texture);
		let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
		gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
		for (y, row) in pixels.chunks_exact_mut(width * 4).enumerate() {
			let source = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
			std::ptr::copy_nonoverlapping(source, row.as_mut_ptr(), row.len());
		}
		gpu.context.Unmap(&staging, 0);
	}
	Ok(pixels)
}

/// 让系统把窗口合成后的画面画出来，核对合成表面和视觉对象的位置，不含壁纸。
pub fn capture(window: HWND, width: i32, height: i32, path: &Path) -> Result<()> {
	let mut pixels = grab(window, width, height)?;
	pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
	encode(&pixels, width as u32, height as u32, path)
}

/// 同 [`capture`]，只要像素：每个四字节，从上往下排，颜色预乘过透明度。
pub fn grab(window: HWND, width: i32, height: i32) -> Result<Vec<u8>> {
	let mut pixels = vec![0u8; (width * height * 4) as usize];
	unsafe {
		let screen = GetDC(None);
		let memory = CreateCompatibleDC(Some(screen));
		let bitmap = CreateCompatibleBitmap(screen, width, height);
		let old = SelectObject(memory, bitmap.into());
		// PW_RENDERFULLCONTENT：连同 DirectComposition 的内容一起画。
		let printed = PrintWindow(window, memory, PRINT_WINDOW_FLAGS(2)).ok();
		SelectObject(memory, old);
		let mut info = BITMAPINFO {
			bmiHeader: BITMAPINFOHEADER {
				biSize: size_of::<BITMAPINFOHEADER>() as u32,
				biWidth: width,
				// 负数表示从上往下排。
				biHeight: -height,
				biPlanes: 1,
				biBitCount: 32,
				..Default::default()
			},
			..Default::default()
		};
		GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
		let _ = DeleteObject(bitmap.into());
		let _ = DeleteDC(memory);
		ReleaseDC(None, screen);
		printed?;
	}
	Ok(pixels)
}

pub fn encode(pixels: &[u8], width: u32, height: u32, path: &Path) -> Result<()> {
	unsafe {
		let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
		let stream = wic.CreateStream()?;
		stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
		let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
		encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
		let mut frame = None;
		encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
		let frame = frame.expect("系统报告成功却没有返回画面");
		frame.Initialize(None)?;
		frame.SetSize(width, height)?;
		let mut format = GUID_WICPixelFormat32bppBGRA;
		frame.SetPixelFormat(&mut format)?;
		frame.WritePixels(height, width * 4, pixels)?;
		frame.Commit()?;
		encoder.Commit()
	}
}
