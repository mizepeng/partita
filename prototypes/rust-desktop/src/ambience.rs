//! 系统里影响外观的设置：高对比度、透明效果、动画、文本大小、界面字体和窗口颜色。只读不写。

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
	NONCLIENTMETRICSW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::registry::{self, KeyWatch};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const ACCESSIBILITY: PCWSTR = w!(r"Software\Microsoft\Accessibility");
const DESKTOP: PCWSTR = w!(r"Control Panel\Desktop");
const COLORS: PCWSTR = w!(r"Control Panel\Colors");

#[derive(Clone, Debug, PartialEq)]
pub struct Ambience {
	/// 开着高对比度。
	pub contrast: bool,
	/// 开着透明效果。
	pub transparency: bool,
	/// 开着动画效果。
	pub animations: bool,
	/// 文本大小，1 到 2.25，和显示缩放是两回事。
	pub text_scale: f32,
	/// 界面字体。
	pub font: String,
	pub window: [f32; 3],
	pub window_text: [f32; 3],
}

impl Ambience {
	pub fn read() -> Self {
		let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
		let mut animations = BOOL::from(true);
		let mut metrics = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
		let ask = |what: SYSTEM_PARAMETERS_INFO_ACTION, size: u32, into: *mut core::ffi::c_void| unsafe { SystemParametersInfoW(what, size, Some(into), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok();
		let contrasted = ask(SPI_GETHIGHCONTRAST, contrast.cbSize, (&raw mut contrast).cast()) && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
		ask(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animations).cast());
		let named = ask(SPI_GETNONCLIENTMETRICS, metrics.cbSize, (&raw mut metrics).cast());
		let font = String::from_utf16_lossy(&metrics.lfMessageFont.lfFaceName);
		let font = font.split('\0').next().filter(|f| named && !f.is_empty()).unwrap_or("Segoe UI").to_owned();
		let color = |index: SYS_COLOR_INDEX| {
			let value = unsafe { GetSysColor(index) };
			[0, 8, 16].map(|shift| (value >> shift & 0xFF) as f32 / 255.0)
		};
		Self {
			contrast: contrasted,
			transparency: registry::number(HKEY_CURRENT_USER, PERSONALIZE, w!("EnableTransparency")) != Some(0),
			animations: animations.as_bool(),
			text_scale: registry::number(HKEY_CURRENT_USER, ACCESSIBILITY, w!("TextScaleFactor")).map_or(1.0, |p| p.clamp(100, 225) as f32 / 100.0),
			font,
			window: color(COLOR_WINDOW),
			window_text: color(COLOR_WINDOWTEXT),
		}
	}
}

/// 盯着上面这些设置和壁纸设置所在的注册表键。有的改动系统不发通知。
pub struct Watch {
	looks: Vec<KeyWatch>,
	papers: Vec<KeyWatch>,
}

impl Watch {
	pub fn new() -> Self {
		let open = |paths: [PCWSTR; 2]| paths.into_iter().filter_map(|path| KeyWatch::open(HKEY_CURRENT_USER, path, false).ok()).collect();
		Self { looks: open([PERSONALIZE, ACCESSIBILITY]), papers: open([DESKTOP, COLORS]) }
	}

	pub fn ready(&self) -> impl Iterator<Item = HANDLE> {
		self.looks.iter().chain(&self.papers).map(|k| k.ready)
	}

	/// 外观的设置、壁纸的设置有没有变过。
	pub fn changed(&self) -> (bool, bool) {
		// 每个都要问一遍，问过才会接着盯。
		let any = |keys: &[KeyWatch]| keys.iter().filter(|k| k.changed()).count() > 0;
		(any(&self.looks), any(&self.papers))
	}
}
