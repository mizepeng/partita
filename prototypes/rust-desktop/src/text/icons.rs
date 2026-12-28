//! 图标大小和间距的文字，措辞与 WPF 版的 `L.IconLayout.cs` 一致。

use super::{Language, choose, language};
use crate::settings::icons::IconLayout;

texts! {
	adjust: "调节图标大小和间距…", "Icon size and spacing…";
	menu_global: "图标大小和间距跟随全局", "Use global icon size and spacing";
	global_title: "默认图标大小和间距", "Default icon size and spacing";
	zone_title: "此分区的图标大小和间距", "Icon size and spacing for this zone";
	global_hint: "拖动滑块，在跟随全局设置的分区中预览。只影响分区的图标视图。", "Drag the sliders to preview changes in zones using global settings. Only the icon view is affected.";
	zone_hint: "拖动滑块可单独调整某一项，勾选「跟随全局」可恢复同步。", "Drag a slider to override that setting for this zone. Select “Use global” to follow the global setting.";
	spacing_hint: "100% 为原有间距。调到 0% 仍会保留图标边框和名称所需的空间。", "100% is the original spacing. At 0%, there is still room for icon borders and names.";
	horizontal: "水平间距", "Horizontal spacing";
	vertical: "垂直间距", "Vertical spacing";
}

pub fn custom_size(dip: i32) -> String {
	pick!("自定义（{dip} DIP）", "Custom ({dip} DIP)")
}

pub fn summary(layout: IconLayout) -> String {
	let (wide, tall) = (layout.wide, layout.tall);
	pick!("水平间距 {wide}%　垂直间距 {tall}%", "Horizontal {wide}% · Vertical {tall}%")
}
