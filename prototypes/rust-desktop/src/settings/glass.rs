//! 液态玻璃的材质参数和画质档位，与 WPF 版 `Models/GlassStyle.cs` 的取值范围、默认值和保存格式一致。

use serde::de::Error;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use super::Kept;

/// 一个参数：保存用的名称、范围、步长和默认值。
pub struct Parameter {
	pub name: &'static str,
	pub min: i16,
	pub max: i16,
	pub step: i16,
	pub get: fn(&GlassStyle) -> i16,
	pub set: fn(&mut GlassStyle, i16),
}

macro_rules! parameters {
	($($field:ident $name:literal $min:literal $max:literal $step:literal $standard:literal;)*) => {
		#[derive(Clone, Copy, Debug, PartialEq, Eq)]
		pub struct GlassStyle {
			$(pub $field: i16,)*
			/// 另一版加的参数。
			pub extra: Kept,
		}

		impl GlassStyle {
			pub const STANDARD: Self = Self { $($field: $standard,)* extra: Kept::NONE };

			/// 顺序同时是保存和编辑器里的先后。
			pub const PARAMETERS: &'static [Parameter] = &[
				$(Parameter {
					name: $name,
					min: $min,
					max: $max,
					step: $step,
					get: |style| style.$field,
					set: |style, value| style.$field = value,
				},)*
			];
		}
	};
}

parameters! {
	refraction "Refraction" -150 150 5 85;
	width "Width" 2 48 1 18;
	thickness "Thickness" 5 200 5 100;
	curve "Curve" 20 200 5 100;
	magnify "Magnify" -60 100 5 0;
	center_zoom "CenterZoom" -60 100 5 0;
	compress "Compress" 0 100 5 20;
	double "Double" 0 70 1 6;
	caustics "Caustics" 0 150 2 32;
	dispersion "Dispersion" 0 35 1 8;
	radius "Radius" -1 64 1 -1;
	continuity "Continuity" 0 100 1 30;
	softness "Softness" 0 16 1 2;
	edge_blur "EdgeBlur" 0 16 1 0;
	grain "Grain" 0 80 1 0;
	ice "Ice" 0 100 1 0;
	ice_scale "IceScale" 4 120 2 28;
	saturation "Saturation" 0 200 2 112;
	brightness "Brightness" 30 160 2 100;
	contrast "Contrast" 30 170 2 100;
	tint "Tint" 0 90 1 0;
	tint_hue "TintHue" 0 360 1 205;
	iridescence "Iridescence" 0 100 2 6;
	shine "Shine" 0 200 5 100;
	shine_width "ShineWidth" 1 100 1 24;
	angle "Angle" 0 360 1 230;
	light_hue "LightHue" 0 360 1 34;
	light_color "LightColor" 0 100 1 12;
	fill "Fill" 0 100 5 55;
	fill_angle "FillAngle" 0 360 1 50;
	fill_hue "FillHue" 0 360 1 202;
	fill_color "FillColor" 0 100 1 18;
	fresnel "Fresnel" 0 150 2 68;
	reflection "Reflection" 0 100 1 45;
	clarity "Clarity" 0 100 1 80;
	inner_light "InnerLight" 0 150 2 42;
	ambient "Ambient" 0 100 1 28;
	bloom "Bloom" 0 120 2 22;
	inner_shadow "InnerShadow" 0 100 1 35;
	shadow "Shadow" 0 100 1 32;
	elevation "Elevation" 0 20 1 6;
	shadow_softness "ShadowSoftness" 1 30 1 12;
	occlusion "Occlusion" 0 100 1 30;
	speed "Speed" 30 200 5 100;
	elasticity "Elasticity" 0 100 1 55;
	damping "Damping" 5 100 5 60;
	inertia "Inertia" 0 100 1 45;
	deform "Deform" 0 100 1 35;
	decay "Decay" 10 100 5 60;
	pointer "Pointer" 0 150 5 80;
	proximity "Proximity" 0 100 5 65;
	lift "Lift" 0 100 5 55;
	hover_sweep "HoverSweep" 0 100 5 0;
	ripple "Ripple" 0 100 2 64;
	landing "Landing" 0 100 5 75;
	flight_light "FlightLight" 0 100 5 70;
	impact_shape "ImpactShape" 0 100 5 60;
	velocity_response "VelocityResponse" 0 100 5 75;
	fusion "Fusion" 0 100 5 80;
	tab "Tab" 0 100 5 80;
	scroll "Scroll" 0 100 5 50;
	glow "Glow" 0 100 5 55;
	accent "Accent" 0 100 5 75;
	readability "Readability" 0 100 1 38;
}

const S: GlassStyle = GlassStyle::STANDARD;

/// 自定义材质在预设里的位置，它本身没有固定参数。
pub const CUSTOM: usize = 8;

/// 内置材质，依次是标准、通透、磨砂、水晶、凝胶、虹彩、黑晶、光学、自定义、染色、冰晶。
#[rustfmt::skip]
pub const PRESETS: [GlassStyle; 11] = [
	S,
	GlassStyle {
		softness: 0, width: 6, thickness: 50, refraction: 45, double: 0, caustics: 0, dispersion: 0, radius: 5,
		saturation: 100, brightness: 88, iridescence: 0, ambient: 8, reflection: 10, clarity: 100, shine: 65, shadow: 18, inner_light: 10, ..S
	},
	GlassStyle {
		softness: 16, edge_blur: 4, grain: 24, width: 20, radius: 20, refraction: 30, double: 0, caustics: 0, dispersion: 0,
		saturation: 48, brightness: 114, contrast: 48, shine: 60, shine_width: 88, fresnel: 14, reflection: 6, clarity: 4, readability: 90, ..S
	},
	GlassStyle {
		width: 42, thickness: 180, curve: 70, refraction: 115, compress: 50, double: 44, caustics: 108, dispersion: 23, radius: 12,
		softness: 1, saturation: 80, brightness: 84, contrast: 108, tint: 24, tint_hue: 28, shine: 140, shine_width: 12, light_color: 46,
		inner_light: 124, inner_shadow: 72, shadow: 58, fresnel: 90, reflection: 36, clarity: 96, fill_hue: 40, fill_color: 48, readability: 66, ..S
	},
	GlassStyle {
		width: 32, thickness: 130, curve: 40, magnify: 25, center_zoom: 90, radius: 32, continuity: 4, dispersion: 1,
		softness: 4, edge_blur: 4, saturation: 84, contrast: 86, tint: 26, tint_hue: 336, shine: 125, shine_width: 86, fill: 70,
		inner_light: 10, inner_shadow: 56, shadow_softness: 18, elevation: 10, elasticity: 96, deform: 85, damping: 30, inertia: 88, ripple: 90, ..S
	},
	GlassStyle {
		width: 36, curve: 45, center_zoom: -35, radius: 32, continuity: 80, softness: 3, saturation: 110, brightness: 60, contrast: 112,
		tint: 24, tint_hue: 266, iridescence: 96, shine: 160, shine_width: 78, light_hue: 288, light_color: 76, fill: 90, fill_hue: 172, fill_color: 88,
		inner_light: 100, bloom: 100, pointer: 135, shadow: 44, reflection: 20, fresnel: 24, ..S
	},
	GlassStyle {
		brightness: 32, contrast: 130, saturation: 32, softness: 6, width: 16, radius: 10, dispersion: 0, iridescence: 0,
		shine: 130, shine_width: 6, light_color: 0, fill_color: 0, inner_light: 118, inner_shadow: 72, ambient: 8, shadow: 68, ..S
	},
	GlassStyle {
		width: 29, thickness: 105, curve: 60, refraction: 75, center_zoom: 60, compress: 25, double: 0,
		caustics: 88, dispersion: 2, radius: 30, continuity: 16, softness: 0, edge_blur: 1, saturation: 100, brightness: 74, contrast: 108,
		shine: 160, shine_width: 62, angle: 232, light_hue: 188, light_color: 36, fill: 90, fill_angle: 60, fill_hue: 38, fill_color: 44,
		fresnel: 48, reflection: 26, clarity: 96, inner_light: 86, ambient: 18, bloom: 36, inner_shadow: 72, shadow: 56, elevation: 9,
		readability: 82, deform: 68, ripple: 80, pointer: 110, proximity: 85, lift: 75, tab: 95, ..S
	},
	S,
	GlassStyle {
		tint: 44, tint_hue: 186, saturation: 80, brightness: 62, contrast: 112, softness: 3, width: 24, radius: 16,
		shine: 95, light_hue: 174, light_color: 62, fill_hue: 198, fill_color: 42, shadow: 44, readability: 80, ..S
	},
	GlassStyle {
		ice: 76, ice_scale: 6, grain: 8, softness: 3, edge_blur: 4, width: 20, thickness: 95, dispersion: 3, double: 0,
		saturation: 46, contrast: 78, brightness: 86, shine: 120, shine_width: 74, light_hue: 192, light_color: 60, radius: 18,
		fill_hue: 196, fill: 80, fill_color: 64, readability: 86, ..S
	},
];

/// 旧版的材质参数，只用来认出旧配置。
#[rustfmt::skip]
const LEGACY: [GlassStyle; 11] = [
	S,
	GlassStyle { softness: 0, width: 10, thickness: 62, refraction: 55, dispersion: 2, ambient: 10, shine: 75, shadow: 16, ..S },
	GlassStyle { softness: 11, edge_blur: 3, grain: 24, reflection: 18, clarity: 25, width: 22, readability: 70, shine_width: 70, ..S },
	GlassStyle { width: 31, thickness: 165, double: 36, caustics: 90, dispersion: 18, inner_light: 100, fresnel: 95, radius: 24, shine: 145, ..S },
	GlassStyle {
		width: 35, curve: 78, magnify: 18, center_zoom: 15, radius: 31, continuity: 86, elasticity: 96, deform: 85, damping: 32, inertia: 88, ripple: 90, ..S
	},
	GlassStyle {
		iridescence: 88, bloom: 82, saturation: 150, light_hue: 270, light_color: 52, fill_hue: 175, fill_color: 62, shine: 138, pointer: 135, radius: 20, ..S
	},
	GlassStyle { brightness: 44, contrast: 114, saturation: 70, softness: 4, shine: 165, shine_width: 10, inner_light: 108, shadow: 63, radius: 14, ..S },
	GlassStyle {
		width: 27, thickness: 122, double: 26, caustics: 74, reflection: 67, fresnel: 90, shine: 130, dispersion: 14, radius: 24, deform: 68, ..S
	},
	S,
	GlassStyle { tint: 48, tint_hue: 197, saturation: 140, width: 22, shadow: 28, ..S },
	GlassStyle { ice: 68, ice_scale: 30, grain: 18, softness: 3, edge_blur: 8, shine_width: 65, radius: 18, ..S },
];

impl GlassStyle {
	/// 是第几个预设，都不是就算自定义。
	pub fn preset(&self) -> usize {
		let find = |styles: &[Self]| styles.iter().position(|s| s == self);
		find(&PRESETS).or_else(|| find(&LEGACY)).unwrap_or(CUSTOM)
	}

	/// 还在用旧版参数的预设，编辑器里提示可以换成新版。
	pub fn is_legacy(&self) -> bool {
		let preset = self.preset();
		preset != CUSTOM && PRESETS[preset] != *self
	}

	/// 初版冰晶带蓝绿底色，后来去掉了。
	pub fn without_old_ice(self) -> Self {
		let ice = LEGACY[10];
		if self == (GlassStyle { tint: 24, tint_hue: 205, ..ice }) { Self { extra: self.extra, ..ice } } else { self }
	}

	/// 只在两种材质之间过渡，圆角立即到位，角度走短的一边。
	pub fn blend_from(&self, from: &Self, progress: f32) -> Self {
		if progress >= 1.0 || from == self {
			return *self;
		}
		let amount = progress * progress * (3.0 - 2.0 * progress);
		let mut result = *self;
		for p in Self::PARAMETERS.iter().filter(|p| p.name != "Radius") {
			let start = i32::from((p.get)(from));
			let mut delta = i32::from((p.get)(self)) - start;
			let turns = matches!(p.name, "Angle" | "FillAngle" | "TintHue" | "LightHue" | "FillHue");
			if turns && delta.abs() > 180 {
				delta -= 360 * delta.signum();
			}
			let value = start + (delta as f32 * amount).round() as i32;
			(p.set)(&mut result, if turns && delta != 0 { value.rem_euclid(360) } else { value } as i16);
		}
		result
	}

	/// 读保存的材质，不认识的参数留着。`strict` 用于导入预设文件：有不认识的或超出范围的参数就整份拒绝。
	pub fn parse(value: &Value, strict: bool) -> Option<Self> {
		let fallback = (!strict).then_some(S);
		let Some(object) = value.as_object().filter(|o| o.get("Version").and_then(Value::as_i64) == Some(1)) else {
			return fallback;
		};
		let mut style = S;
		let mut count = 0;
		for p in Self::PARAMETERS {
			// 初版把扫光写成 `Sweep`，默认 45，后来默认关掉了。
			let old_sweep = p.name == "HoverSweep" && !object.contains_key(p.name);
			let Some(value) = object.get(if old_sweep { "Sweep" } else { p.name }) else {
				continue;
			};
			match value.as_i64().and_then(|n| i16::try_from(n).ok()).filter(|n| (p.min..=p.max).contains(n)) {
				Some(number) => {
					(p.set)(&mut style, if old_sweep && number == 45 { 0 } else { number });
					count += 1;
				}
				None if strict => return None,
				None => {}
			}
		}
		if strict {
			return (count > 0 && object.len() == count + 1).then_some(style);
		}
		let known = |name: &str| matches!(name, "Version" | "Sweep") || Self::PARAMETERS.iter().any(|p| p.name == name);
		style.extra = Kept::new(object.iter().filter(|(name, _)| !known(name)).map(|(name, value)| (name.clone(), value.clone())).collect::<Map<_, _>>());
		Some(style)
	}
}

impl Default for GlassStyle {
	fn default() -> Self {
		S
	}
}

impl Serialize for GlassStyle {
	fn serialize<T: Serializer>(&self, serializer: T) -> Result<T::Ok, T::Error> {
		let mut map = serializer.serialize_map(Some(Self::PARAMETERS.len() + 1))?;
		map.serialize_entry("Version", &1)?;
		for p in Self::PARAMETERS {
			map.serialize_entry(p.name, &(p.get)(self))?;
		}
		for (name, value) in self.extra.fields() {
			map.serialize_entry(name, value)?;
		}
		map.end()
	}
}

impl<'de> Deserialize<'de> for GlassStyle {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		Self::parse(&Value::deserialize(deserializer)?, false).ok_or_else(|| D::Error::custom("材质格式不对"))
	}
}

/// 画质档位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct GlassQuality {
	pub percent: i32,
	pub fps: i32,
	pub samples: i32,
	pub antialias: i32,
	pub lighting: i32,
	pub motion: i32,
	pub fullscreen: i32,
	pub saver: i32,
	pub follow_transparency: bool,
	#[serde(flatten)]
	pub extra: Kept,
}

impl GlassQuality {
	pub const STANDARD: Self =
		Self { percent: 100, fps: 60, samples: 2, antialias: 1, lighting: 2, motion: 2, fullscreen: 1, saver: 1, follow_transparency: true, extra: Kept::NONE };
	pub const SIZES: [i32; 6] = [50, 75, 100, 125, 150, 200];
	pub const RATES: [i32; 8] = [0, 30, 60, 90, 120, 144, 165, 240];
	pub const LEVELS: [Self; 4] = [
		Self { percent: 75, samples: 0, antialias: 0, motion: 1, lighting: 1, ..Self::STANDARD },
		Self::STANDARD,
		Self { percent: 125, fps: 120, antialias: 2, ..Self::STANDARD },
		Self { percent: 150, fps: 0, antialias: 3, ..Self::STANDARD },
	];

	pub fn validated(self) -> Self {
		Self {
			percent: if Self::SIZES.contains(&self.percent) { self.percent } else { 100 },
			fps: if Self::RATES.contains(&self.fps) { self.fps } else { 60 },
			samples: self.samples.clamp(0, 2),
			antialias: self.antialias.clamp(0, 3),
			lighting: self.lighting.clamp(0, 2),
			motion: self.motion.clamp(0, 2),
			fullscreen: self.fullscreen.clamp(0, 2),
			saver: self.saver.clamp(0, 2),
			..self
		}
	}
}

impl Default for GlassQuality {
	fn default() -> Self {
		Self::STANDARD
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn defaults_and_presets_stay_in_range() {
		assert_eq!(GlassStyle::PARAMETERS.len(), 64);
		for style in PRESETS.iter().chain(&LEGACY) {
			assert!(GlassStyle::PARAMETERS.iter().all(|p| ((p.min)..=(p.max)).contains(&(p.get)(style))));
		}
	}

	#[test]
	fn styles_survive_saving() {
		for style in PRESETS {
			let text = serde_json::to_string(&style).unwrap();
			assert_eq!(serde_json::from_str::<GlassStyle>(&text).unwrap(), style);
			assert_eq!(GlassStyle::parse(&serde_json::from_str(&text).unwrap(), true), Some(style));
		}
	}

	#[test]
	fn bad_values_fall_back_unless_strict() {
		let value = json!({ "Version": 1, "Width": 999, "Shine": 50 });
		assert_eq!(GlassStyle::parse(&value, false), Some(GlassStyle { shine: 50, ..S }));
		assert_eq!(GlassStyle::parse(&value, true), None);
		assert_eq!(GlassStyle::parse(&json!({ "Version": 2, "Shine": 50 }), false), Some(S));
		assert_eq!(GlassStyle::parse(&json!({ "Version": 1, "Shine": 50, "Other": 1 }), true), None);
	}

	#[test]
	fn old_default_sweep_is_turned_off() {
		assert_eq!(GlassStyle::parse(&json!({ "Version": 1, "Sweep": 45 }), false).unwrap().hover_sweep, 0);
		assert_eq!(GlassStyle::parse(&json!({ "Version": 1, "Sweep": 60 }), false).unwrap().hover_sweep, 60);
	}

	#[test]
	fn blending_takes_the_short_way_round() {
		let (from, to) = (GlassStyle { angle: 350, radius: 4, ..S }, GlassStyle { angle: 10, radius: 20, ..S });
		let half = to.blend_from(&from, 0.5);
		assert_eq!((half.angle, half.radius), (0, 20));
		assert_eq!(to.blend_from(&from, 1.0), to);
	}

	#[test]
	fn legacy_presets_are_recognized() {
		assert_eq!((LEGACY[3].preset(), LEGACY[3].is_legacy()), (3, true));
		assert_eq!((PRESETS[3].preset(), PRESETS[3].is_legacy()), (3, false));
		assert_eq!(GlassStyle { width: 33, ..S }.preset(), CUSTOM);
	}

	#[test]
	fn quality_is_clamped() {
		let quality = GlassQuality { percent: 60, fps: 59, samples: 9, ..Default::default() }.validated();
		assert_eq!((quality.percent, quality.fps, quality.samples), (100, 60, 2));
	}
}
