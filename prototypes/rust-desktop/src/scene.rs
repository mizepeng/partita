//! 分区里的内容，以及演示用的分区。演示的名称都是虚构的，不读取真实桌面。

use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Default)]
pub struct Item {
	pub name: String,
	/// 文件是完整路径，此电脑等系统图标是 `::{CLSID}`。演示内容没有。
	pub path: Option<PathBuf>,
	/// 在图标大图里的序号，还没取到时为空。
	pub icon: Option<usize>,
	pub selected: bool,
	pub folder: bool,
	/// 真正的文件或文件夹，可以移动和复制。系统图标不是。
	pub file: bool,
	pub size: u64,
	pub modified: Option<SystemTime>,
}

/// 一个分区的内容。
#[derive(Default)]
pub struct Group {
	/// 在配置里的编号，演示和测试文件夹没有。
	pub id: String,
	pub title: String,
	/// 映射分区的文件夹。
	pub folder: Option<PathBuf>,
	/// 桌面分区，内容是桌面上的图标。
	pub desktop: bool,
	pub items: Vec<Item>,
}

/// 一个标签。不显示的标签只有这些，没有画面。
pub struct Tab {
	/// 是全部分区里的第几个，后台线程用这个编号。
	pub number: usize,
	pub group: Group,
	/// 内容向下滚了多少。
	pub scroll: i32,
}

/// 前几个演示分区。图标由调用方按顺序填。
pub fn demo(count: usize) -> Vec<Group> {
	let item = |name: &&str| Item { name: (*name).to_owned(), ..Default::default() };
	FENCES[..count].iter().map(|f| Group { title: f.title.to_owned(), items: f.items.iter().map(item).collect(), ..Default::default() }).collect()
}

/// 一个分区的标题和图标名称。
pub struct Sample {
	pub title: &'static str,
	pub items: &'static [&'static str],
}

/// 六个分区、共 60 个图标。
pub const FENCES: [Sample; 6] = [
	Sample {
		title: "工作文档",
		items: &["季度总结", "会议纪要", "预算表", "排期", "合同范本", "发布计划", "访谈记录", "流程图", "报价单", "周报", "培训材料", "归档说明"],
	},
	Sample { title: "图片素材", items: &["海岸", "城市夜景", "图标草稿", "封面备选", "纹理", "截图合集", "山谷", "配色参考", "插画线稿", "样张"] },
	Sample {
		title: "常用程序",
		items: &["记事本", "计算器", "浏览器", "音乐播放器", "压缩工具", "终端", "画图", "录屏", "词典", "日历", "邮件客户端", "图片查看器"],
	},
	Sample { title: "项目资料", items: &["需求说明", "接口文档", "原型图", "测试用例", "数据字典", "部署手册", "代码片段", "评审意见", "变更记录"] },
	Sample { title: "下载", items: &["安装包", "字体", "示例工程", "论文", "电子书", "地图", "驱动程序", "备份", "一个名字特别长的压缩文件"] },
	Sample { title: "临时", items: &["新建文本", "草稿一", "草稿二", "待整理", "对比图", "便签", "草稿三", "旧版本"] },
];

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn sixty_icons_fit_twelve_per_fence() {
		assert_eq!(FENCES.iter().map(|f| f.items.len()).sum::<usize>(), 60);
		assert!(FENCES.iter().all(|f| f.items.len() <= 12));
	}
}
