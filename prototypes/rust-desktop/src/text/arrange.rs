//! 对齐、吸附和批量排列分区的文字，措辞与 WPF 版的 `L.Alignment.cs` 一致。

use super::choose;
use crate::align::{Arrange, Refusal};

texts! {
	menu: "对齐与分布", "Align and distribute zones";
	guides_label: "吸附时对齐其他分区，并显示辅助线", "Align with other zones and show guides";
	guides_hint: "还会吸到边缘、中心和等间距的位置。蓝线表示对齐，金线表示间距。框选后右键点击分区可批量排列", "Also snaps to edges, centers and equal gaps. Blue shows alignment, gold shows gaps. Right-click a selected zone to arrange the group.";
	margin_label: "吸附时屏幕边缘留白", "Screen margin when snapping";
	margin_hint: "从每块屏幕的工作区边缘算起，调整留白不会移动现有分区", "Measured from each display’s work area. Existing zones stay in place.";
}

pub fn name(how: Arrange) -> &'static str {
	match how {
		Arrange::Left => choose("左对齐", "Align left"),
		Arrange::CenterX => choose("水平居中", "Center horizontally"),
		Arrange::Right => choose("右对齐", "Align right"),
		Arrange::Top => choose("顶端对齐", "Align top"),
		Arrange::CenterY => choose("垂直居中", "Center vertically"),
		Arrange::Bottom => choose("底端对齐", "Align bottom"),
		Arrange::SpreadX => choose("水平等间距分布", "Space evenly horizontally"),
		Arrange::SpreadY => choose("垂直等间距分布", "Space evenly vertically"),
	}
}

pub fn refusal(why: Refusal) -> &'static str {
	match why {
		Refusal::Selection => choose("选区已改变或仍在移动，请重新框选分区。", "The selection changed or is still moving. Select the zones again."),
		Refusal::WorkArea => choose("请把所选分区完整放在同一屏幕的工作区内。", "Place all selected zones fully inside the same display’s work area."),
		Refusal::Locked => choose("这次排列需要移动锁定的分区。请先解锁，或调整选区。", "This would move a locked zone. Unlock it or change the selection."),
		Refusal::NoSpace => choose("可用空间不足，请拉开分区后重试。", "There isn’t enough room. Move the zones farther apart and try again."),
		Refusal::Overlap => choose("这样排列会让分区重叠。请先留出空间，或更换排列方向。", "Zones would overlap. Make room or choose another direction."),
	}
}
