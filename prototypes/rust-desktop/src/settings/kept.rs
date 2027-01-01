//! 一层设置里这个版本不认识的内容：另一版加的字段和选项值都原样留着，保存时写回去。
//! 哪些层、怎么留，照两版的共同约定，见 `docs/dev/requirements/20270101-rust-release/contract.md` 第 7 节。

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

use super::glass::GlassStyle;
use super::{
	AppSettings, BackgroundEffect, FenceLockMethod, FenceView, HideTarget, LanguagePreference, OverlayMode, PrivacyReveal, RollEdge, SortField, StartupVisibility,
	TabAlignment,
};

/// 不认识的字段。内容相同的只存一份，存下的不再释放，所以可以随手复制的小结构也能带着它。
/// 比较时总是相等：带着另一版参数的材质、画质照样认得出是哪个预设，重新记录的位置也不因为它算作变了。
#[derive(Clone, Copy, Default)]
pub struct Kept(Option<&'static Map<String, Value>>);

impl Kept {
	pub const NONE: Self = Self(None);

	pub fn new(fields: Map<String, Value>) -> Self {
		static ALL: Mutex<BTreeMap<String, &'static Map<String, Value>>> = Mutex::new(BTreeMap::new());
		if fields.is_empty() {
			return Self::NONE;
		}
		let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
		Self(Some(*all.entry(Value::Object(fields.clone()).to_string()).or_insert_with(|| Box::leak(Box::new(fields)))))
	}

	pub fn fields(self) -> impl Iterator<Item = (&'static String, &'static Value)> {
		self.0.into_iter().flatten()
	}

	fn has(self, name: &str) -> bool {
		self.0.is_some_and(|fields| fields.contains_key(name))
	}
}

impl PartialEq for Kept {
	fn eq(&self, _: &Self) -> bool {
		true
	}
}

impl Eq for Kept {}

impl fmt::Debug for Kept {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.debug_map().entries(self.fields()).finish()
	}
}

impl Serialize for Kept {
	fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		serializer.collect_map(self.fields())
	}
}

impl<'de> Deserialize<'de> for Kept {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		Map::deserialize(deserializer).map(Self::new)
	}
}

/// 认识的选项、不认识的值，在所在的那一层里记在这个名称下面：`[原来的值, 当时改用的值]`。
/// 只在程序里和两个进程之间用，写进文件之前换回原来的样子。
const ODD: &str = "*Odd";

/// 一层里的一个选项能写什么。
#[derive(Clone, Copy)]
enum Choice {
	/// 名称按编号排，和 WPF 版的枚举一致。后一项是能不能空着。
	Named(&'static [&'static str], bool),
	/// 空格预览用的工具：编号不连续，还有旧版的自动选择，不认识的当作没有选。
	Preview,
	Number(i64, i64),
}

const ICON_SIZES: &[&str] = &["Small", "Medium", "Large", "ExtraLarge"];

const GLOBAL: &[(&str, Choice)] = &[
	("Language", Choice::Named(LanguagePreference::NAMES, false)),
	("DoubleClickTarget", Choice::Named(HideTarget::NAMES, false)),
	("StartupVisibility", Choice::Named(StartupVisibility::NAMES, false)),
	("StartupHideTarget", Choice::Named(HideTarget::NAMES, false)),
	("LastHidden", Choice::Named(HideTarget::NAMES, true)),
	("TabAlignment", Choice::Named(TabAlignment::NAMES, false)),
	("PrivacyReveal", Choice::Named(PrivacyReveal::NAMES, false)),
	("FenceLockMethod", Choice::Named(FenceLockMethod::NAMES, false)),
	("PreviewBackground", Choice::Named(BackgroundEffect::NAMES, true)),
	("SettingsBackground", Choice::Named(BackgroundEffect::NAMES, true)),
	(PREVIEW_TOOL, Choice::Preview),
	("OverlayMode", Choice::Named(OverlayMode::NAMES, false)),
	(DEFAULT_ICON_SIZE, Choice::Named(ICON_SIZES, false)),
	(DEFAULT_BACKGROUND, Choice::Named(BackgroundEffect::NAMES, false)),
];

const ZONE: &[(&str, Choice)] = &[
	("RollDirection", Choice::Named(RollEdge::NAMES, true)),
	("RollEdge", Choice::Named(RollEdge::NAMES, false)),
	(BACKGROUND, Choice::Named(BackgroundEffect::NAMES, true)),
	(ICON_SIZE, Choice::Named(ICON_SIZES, true)),
	("View", Choice::Named(FenceView::NAMES, false)),
	("SortBy", Choice::Named(SortField::NAMES, false)),
];

const LAYOUT: &[(&str, Choice)] = &[("RollEdge", Choice::Named(RollEdge::NAMES, false))];

pub(super) const PREVIEW_TOOL: &str = "PreviewTool";
pub(super) const DEFAULT_ICON_SIZE: &str = "DefaultIconSize";
pub(super) const DEFAULT_BACKGROUND: &str = "DefaultBackground";
pub(super) const BACKGROUND: &str = "Background";
pub(super) const ICON_SIZE: &str = "IconSize";

impl Choice {
	/// 认识的写成规范的样子，不认识的为空。和 WPF 版一样不区分大小写，也认编号。
	fn known(&self, value: &Value) -> Option<Value> {
		let number = match value {
			Value::Number(number) => number.as_i64(),
			Value::String(text) => text.trim().parse().ok(),
			_ => None,
		};
		match self {
			Self::Number(min, max) => value.as_i64().filter(|n| (min..=max).contains(&n)).map(|_| value.clone()),
			Self::Named(_, true) if value.is_null() => Some(Value::Null),
			Self::Named(names, _) => {
				let named = value.as_str().and_then(|text| names.iter().find(|n| n.eq_ignore_ascii_case(text.trim())));
				named.or_else(|| names.get(usize::try_from(number?).ok()?)).map(|name| json!(name))
			}
			Self::Preview => {
				const NAMES: [&str; 8] = ["None", "BuiltIn", "QuickLook", "PowerToysPeek", "Seer", "Custom", "Pulse", "BuiltIn"];
				let name = value.as_str().map(|text| if text.trim().eq_ignore_ascii_case("Auto") { "BuiltIn" } else { text.trim() });
				let named = name.and_then(|name| NAMES.into_iter().find(|n| n.eq_ignore_ascii_case(name)));
				named.or_else(|| NAMES.get(usize::try_from(number?).ok()?).copied()).map(|name| json!(name))
			}
		}
	}
}

/// 材质的参数不是选项，超出范围时一样处理。
static GLASS: LazyLock<Vec<(&str, Choice)>> = LazyLock::new(|| GlassStyle::PARAMETERS.iter().map(|p| (p.name, Choice::Number(p.min.into(), p.max.into()))).collect());

/// 依次走过有选项的每一层。
fn layers(root: &mut Value, visit: &mut impl FnMut(&mut Map<String, Value>, &[(&'static str, Choice)])) {
	let Some(all) = root.as_object_mut() else {
		return;
	};
	visit(all, GLOBAL);
	all.get_mut("GlassMaterial").and_then(Value::as_object_mut).into_iter().for_each(|m| visit(m, &GLASS));
	let library = all.get_mut("GlassLibrary").and_then(Value::as_object_mut);
	library.into_iter().flat_map(|l| l.values_mut()).filter_map(Value::as_object_mut).for_each(|m| visit(m, &GLASS));
	let fences = all.get_mut("Fences").and_then(Value::as_array_mut);
	for fence in fences.into_iter().flatten().filter_map(Value::as_object_mut) {
		visit(fence, ZONE);
		fence.get_mut("GlassMaterial").and_then(Value::as_object_mut).into_iter().for_each(|m| visit(m, &GLASS));
		let layouts = fence.get_mut("LayoutByDisplay").and_then(Value::as_object_mut);
		layouts.into_iter().flat_map(|l| l.values_mut()).filter_map(Value::as_object_mut).for_each(|l| visit(l, LAYOUT));
	}
}

/// 读出来以后先做：不认识的选项值拿到一边，那一项就成了没有写，用默认值。返回有没有这样的。
/// 不拿走的话，整份配置都会被当成损坏。
pub(super) fn set_aside(root: &mut Value) -> bool {
	let mut any = false;
	layers(root, &mut |layer, choices| {
		layer.remove(ODD);
		let mut odd = Map::new();
		for &(name, choice) in choices {
			let Some(value) = layer.get_mut(name) else {
				continue;
			};
			match choice.known(value) {
				Some(known) => *value = known,
				None => {
					let raw = value.take();
					odd.insert(name.to_owned(), json!([raw, null]));
					if matches!(choice, Choice::Preview) {
						*value = json!("None");
					} else {
						layer.remove(name);
					}
				}
			}
		}
		if !odd.is_empty() {
			any = true;
			layer.insert(ODD.to_owned(), Value::Object(odd));
		}
	});
	any
}

/// 整理好以后，记下各项当时改用的是什么，以后不一样就是用户改过了。
pub(super) fn note(settings: &AppSettings) -> serde_json::Result<AppSettings> {
	rewrite(settings, |layer, odd| {
		for (name, entry) in odd.iter_mut() {
			entry[1] = layer.get(name).cloned().unwrap_or_default();
		}
	})
}

/// 用户改过的那几项，原来的值不再留。
pub(super) fn forget_changed(settings: &AppSettings) -> serde_json::Result<AppSettings> {
	rewrite(settings, |layer, odd| odd.retain(|name, entry| layer.get(name).unwrap_or(&Value::Null) == &entry[1]))
}

fn rewrite(settings: &AppSettings, change: impl Fn(&Map<String, Value>, &mut Map<String, Value>)) -> serde_json::Result<AppSettings> {
	let mut root = serde_json::to_value(settings)?;
	layers(&mut root, &mut |layer, _| {
		if let Some(Value::Object(mut odd)) = layer.remove(ODD) {
			change(layer, &mut odd);
			if !odd.is_empty() {
				layer.insert(ODD.to_owned(), Value::Object(odd));
			}
		}
	});
	serde_json::from_value(root)
}

/// 写进文件之前做：没改过的选项写回原来不认识的值。
pub(super) fn put_back(root: &mut Value) {
	layers(root, &mut |layer, _| {
		if let Some(Value::Object(odd)) = layer.remove(ODD) {
			for (name, mut entry) in odd {
				if layer.get(&name).unwrap_or(&Value::Null) == &entry[1] {
					layer.insert(name, entry[0].take());
				}
			}
		}
	});
}

/// 有没有留着不认识的选项值。
pub(super) fn any(settings: &AppSettings) -> bool {
	let glass = |style: &GlassStyle| style.extra.has(ODD);
	settings.extra.contains_key(ODD)
		|| glass(&settings.glass_material)
		|| settings.glass_library.0.iter().any(|(_, style)| glass(style))
		|| settings.fences.iter().any(|f| f.extra.contains_key(ODD) || f.glass_material.as_ref().is_some_and(glass) || f.layout_by_display.0.iter().any(|(_, l)| l.extra.has(ODD)))
}

/// 这一层的选项 `name` 现在是不认识的值。
pub(super) fn is_odd(extra: &Map<String, Value>, name: &str) -> bool {
	extra.get(ODD).is_some_and(|odd| odd.get(name).is_some())
}

/// 用户选了这一项。选的是两个字段合起来表示的那几种时，单看这个字段不一定变了。
pub(super) fn chose(extra: &mut Map<String, Value>, name: &str) {
	if let Some(odd) = extra.get_mut(ODD).and_then(Value::as_object_mut) {
		odd.remove(name);
		if odd.is_empty() {
			extra.remove(ODD);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::{FenceSettings, IconSizeMode, PreviewProvider};

	const LATER: &str = "以后才有的选项";

	fn written(settings: &AppSettings) -> Value {
		serde_json::from_str(&settings.to_json().unwrap()).unwrap()
	}

	fn full() -> Value {
		serde_json::from_str(include_str!("../../fixtures/settings-full.json")).unwrap()
	}

	#[test]
	fn same_contents_are_stored_once() {
		let fields = |n: i32| json!({ "A": n }).as_object().unwrap().clone();
		let (a, b) = (Kept::new(fields(1)), Kept::new(fields(1)));
		assert!(std::ptr::eq(a.0.unwrap(), b.0.unwrap()));
		// 比较时不看里面是什么。
		assert_eq!((a, Kept::new(Map::new()).0.is_none()), (Kept::new(fields(2)), true));
	}

	/// 表里的名称和枚举对得上，编号和 WPF 版一样。
	#[test]
	fn tables_match_the_enums() {
		for name in ICON_SIZES {
			assert!(serde_json::from_value::<IconSizeMode>(json!(name)).is_ok());
		}
		assert_eq!(ICON_SIZES.len(), IconSizeMode::NAMES.len());
		assert_eq!(Choice::Named(ICON_SIZES, false).known(&json!(1)), Some(json!("Medium")));
		assert_eq!(Choice::Named(SortField::NAMES, false).known(&json!(" size ")), Some(json!("Size")));
		assert_eq!(Choice::Named(SortField::NAMES, false).known(&json!("2")), Some(json!("Size")));
		assert_eq!(Choice::Named(SortField::NAMES, false).known(&json!(5)), None);
		assert_eq!(Choice::Named(SortField::NAMES, false).known(&Value::Null), None);
		assert_eq!(Choice::Named(SortField::NAMES, true).known(&Value::Null), Some(Value::Null));
		for name in PreviewProvider::NAMES {
			assert_eq!(Choice::Preview.known(&json!(name)), Some(json!(name)));
		}
		assert_eq!([json!("auto"), json!(1), json!(7)].map(|v| Choice::Preview.known(&v)), [(); 3].map(|()| Some(json!("BuiltIn"))));
		// 样本里的每一项选项都要在表里，不然不认识的值会连累整份配置。
		let mut all = full();
		layers(&mut all, &mut |layer, choices| {
			for &(name, choice) in choices {
				if let Some(value) = layer.get(name) {
					assert_eq!(choice.known(value).as_ref(), Some(value), "{name}");
				}
			}
		});
	}

	#[test]
	fn odd_options_use_the_default_and_come_back() {
		let mut source = full();
		let mut count = 0;
		layers(&mut source, &mut |layer, choices| {
			for &(name, _) in choices {
				if layer.contains_key(name) {
					layer.insert(name.to_owned(), json!(LATER));
					count += 1;
				}
			}
		});
		assert!(count > 60);
		let settings = AppSettings::parse(&source.to_string()).unwrap();
		assert_eq!((settings.default_background, settings.fences[0].background, settings.fences[0].sort_by), (BackgroundEffect::Blur, None, SortField::Name));
		assert_eq!(settings.glass_material, GlassStyle::STANDARD);
		let again = written(&settings);
		layers(&mut source, &mut |layer, choices| assert!(choices.iter().all(|(name, _)| layer.get(*name).is_none_or(|v| v == LATER))));
		assert_eq!(again["DefaultBackground"], LATER);
		assert_eq!(again["Fences"][0]["GlassMaterial"]["Width"], LATER);
		assert!(!again.to_string().contains(ODD));
		// 交给子进程的那份也带着。
		let passed: AppSettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
		assert_eq!(written(&passed), again);
	}

	#[test]
	fn a_choice_replaces_the_odd_value_for_good() {
		let text = json!({
			"DefaultBackground": LATER, "DefaultIconSize": 99, "PreviewTool": [], "TabAlignment": LATER, "PrivacyReveal": null,
			"Fences": [{ "Background": LATER, "IconSize": LATER, "SortBy": LATER, "View": 77 }]
		});
		let mut settings = AppSettings::parse(&text.to_string()).unwrap();
		assert_eq!((settings.preview(), settings.tab_alignment, settings.fences[0].icon_options().size), (PreviewProvider::None, TabAlignment::Left, None));
		// 液态玻璃存成毛玻璃加一个标记，和不认识时改用的毛玻璃一样，也要算改过。
		settings.set_effect(BackgroundEffect::LiquidGlass);
		settings.set_preview(PreviewProvider::BuiltIn);
		settings.tab_alignment = TabAlignment::Right;
		settings.fences[0].set_effect(Some(BackgroundEffect::LiquidGlass));
		settings.fences[0].sort_by = SortField::Size;
		let now = written(&settings);
		assert_eq!((&now["DefaultBackground"], &now["DefaultGlass"], &now["PreviewTool"], &now["TabAlignment"]), (&json!("Blur"), &json!(true), &json!("None"), &json!("Right")));
		assert_eq!((&now["Fences"][0]["Background"], &now["Fences"][0]["SortBy"]), (&json!("Blur"), &json!("Size")));
		assert_eq!((&now["DefaultIconSize"], &now["PrivacyReveal"], &now["Fences"][0]["IconSize"], &now["Fences"][0]["View"]), (&json!(99), &Value::Null, &json!(LATER), &json!(77)));
		// 存过以后再改回来，也不会变成原来不认识的值。
		settings.forget_changed();
		settings.tab_alignment = TabAlignment::Left;
		settings.fences[0].sort_by = SortField::Name;
		let now = written(&settings);
		assert_eq!((&now["TabAlignment"], &now["Fences"][0]["SortBy"], &now["DefaultIconSize"]), (&json!("Left"), &json!("Name"), &json!(99)));
		settings.set_icon_layout(settings.icon_layout());
		settings.fences[0].set_icon_options(Default::default());
		settings.forget_changed();
		let now = written(&settings);
		assert_eq!((&now["DefaultIconSize"], &now["Fences"][0]["IconSize"]), (&json!("Medium"), &Value::Null));
	}

	#[test]
	fn every_layer_keeps_later_fields() {
		const FIELD: &str = "另一版加的设置";
		let mut source = full();
		let mut add = |path: &str| source.pointer_mut(path).unwrap_or_else(|| panic!("样本里没有 {path}"))[FIELD] = json!({ "数字": [1, 2.5, null] });
		for path in ["", "/PrivacyAreas", "/PrivacyAreas/DesktopIcons", "/PrivacyAreas/SmartFences", "/CustomOverlayHandlers/0", "/GlassMaterial", "/GlassQuality", "/Groups/0", "/Rules/0", "/Fences/0"] {
			add(path);
		}
		for path in ["Smart", "GlassMaterial", "FreeCells/0"] {
			add(&format!("/Fences/0/{path}"));
		}
		let first = |source: &mut Value, path: &str| {
			let layer = source.pointer_mut(path).and_then(Value::as_object_mut).and_then(|m| m.values_mut().next()).unwrap_or_else(|| panic!("样本里没有 {path}"));
			layer[FIELD] = json!("\"引号\"\n");
		};
		for path in ["/GlassLibrary", "/Fences/0/BoundsByDpi", "/Fences/0/LayoutByDisplay"] {
			first(&mut source, path);
		}
		let count = |value: &Value| value.to_string().matches(FIELD).count();
		assert_eq!(count(&source), 16);
		let settings = AppSettings::parse(&source.to_string()).unwrap();
		assert_eq!(count(&written(&settings)), 16);
		let passed: AppSettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
		assert_eq!(written(&passed), written(&settings));
		// 新建的分区没有这些，删掉分区就一起去掉。
		assert!(FenceSettings::default().extra.is_empty());
	}
}
