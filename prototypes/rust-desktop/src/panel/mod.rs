//! 设置窗口和各个对话框，都开在单独的进程里，关掉以后占的内存全部还回去。
//!
//! 和主程序用标准输入输出说话，每行一条 JSON：主程序发 [`Sent`]，窗口发 [`Said`]。
//! 配置两边各有一份，窗口只把改过的几项交过去，主程序那边变了再整份发过来。

mod brand;
mod coat;
mod dialogs;
mod icons;
mod lock;
mod parts;
mod studio;
mod supporter;
mod sync;
mod window;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::bundled::Rebuild;
use crate::hello::Hello;
use crate::metrics::log;
use crate::settings::glass::{GlassQuality, GlassStyle};
use crate::settings::icons::{IconLayout, IconOptions};
use crate::settings::rules::SmartFilter;
use crate::settings::{AppSettings, FenceLockMethod, Pairs};
use crate::text::settings::Page;
use crate::text::{self, Language};
use crate::ui::window::{Poster, Probe, Restyle};
use crate::update::Bulletin;

pub use dialogs::{message, welcome};
pub use sync::apply;
pub use window::finder::searchable;

/// 开哪个窗口。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Which {
	Settings(Page),
	/// 调一个分区的不透明度，从现在的开始。
	Opacity(f64),
	/// 新建智能分区，或者改它的条件。`desktops` 是不能选的桌面文件夹。
	Smart { form: Conditions, new: bool, desktops: Vec<PathBuf> },
	/// 调液态玻璃的材质，从 `style` 开始。`local` 是只调一个分区的，`quiet` 是不进任务栏。
	Glass { style: GlassStyle, local: bool, quiet: bool },
	/// 调图标的大小和间距，没有单独设的跟随 `standard`。`local` 是只调一个分区的。
	Icons { options: IconOptions, standard: IconLayout, local: bool },
	/// 验证分区密码锁，或者换密码。`zone` 是分区的名称，取消密码锁时要说。
	Lock { errand: Errand, zone: String },
}

/// 为什么要验证分区密码锁，或者改什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Errand {
	/// 露出分区里的内容。
	Unlock,
	/// 取消一个分区的密码锁。
	Remove,
	/// 给分区上锁以前，看以后解得开解不开，还没有密码就先设一个。
	Prepare,
	/// 换一种解锁方式。
	Method(FenceLockMethod),
	/// 设置或者修改密码。
	Change,
	/// 清除密码。
	Clear,
	/// 允许速览搜索锁着的桌面分区。
	Search,
}

/// 液态玻璃编辑器里改好的。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
	pub style: GlassStyle,
	/// 画质没有改就不写。
	pub quality: Option<GlassQuality>,
	/// 用户自己的预设。
	pub library: Pairs<GlassStyle>,
}

/// 智能分区的名称、来源文件夹和筛选条件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conditions {
	pub title: String,
	pub folder: String,
	pub filter: SmartFilter,
}

/// 窗口要知道的、配置里没有的情况。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
	/// 配置放在哪个文件夹。
	pub folder: PathBuf,
	pub english: bool,
	/// 有动态壁纸。
	pub live: bool,
	/// 液态玻璃的取景在做什么。
	pub capture: String,
	/// 遇到过的、认不出来的系统角标，和第一次遇到它的文件。
	pub seen: Vec<(i32, String)>,
	/// 开机启动时要带上的参数。
	pub arguments: String,
	/// 启动时用着硬件加速。
	pub hardware: bool,
	/// 速览的快捷键被别的程序占用了。
	pub peek_taken: bool,
	/// 隐私模式的快捷键被别的程序占用了。
	pub privacy_taken: bool,
	/// 全局的液态玻璃编辑器开着，设置窗口里那几项先不能改。
	pub editing: bool,
	/// 调全局图标大小和间距的对话框开着，设置窗口里先不能改。
	pub sizing: bool,
	/// 开着隐私模式，或者正调着的分区锁着，不能在分区上预览玻璃。
	pub covered: bool,
	/// 窗口的玻璃可以折射屏幕上的画面。
	pub mirror: bool,
	/// 取景按浮点格式来，HDR 显示器用。
	pub hdr: bool,
	/// 编辑器正在分区上预览的全局材质和画质。
	pub draft: Option<(GlassStyle, GlassQuality)>,
	/// 自动检查：不动系统的设置，不打开别的程序，也不弹系统的对话框。
	pub sandbox: bool,
	/// 这次启动以后重建过内置搜索的索引没有。
	pub rebuild: Rebuild,
}

/// 主程序对窗口说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Sent {
	/// 第一条，说开哪个窗口。
	Start { which: Which, settings: Box<AppSettings>, state: State },
	/// 配置或者情况变了，`heard` 是已经收到窗口的第几次改动。
	State { settings: Box<AppSettings>, state: State, heard: u64 },
	/// 更新或者换版本的状态变了，只发给设置窗口。
	Update(Box<Bulletin>),
	/// 窗口已经开着，又要打开一次：到前面来，说了哪一页就换过去。
	Open(Option<Page>),
	/// 要改别的分区的材质，可是编辑器里还有没用上的改动。
	Unfinished,
	/// 自动检查：代替鼠标和键盘。
	Probe(Probe),
	/// 自动检查：下次弹系统的对话框时这样回答，空的是取消。
	Reply(Option<Reply>),
	Close,
}

/// 系统对话框的回答。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
	Color([u8; 3]),
	Path(PathBuf),
	/// Windows Hello 能不能用，或者验证的结果。
	Hello(Hello),
}

/// 窗口对主程序说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Said {
	/// 第几次改动，和改了的几项。空值是去掉这一项。
	Set(u64, Map<String, Value>),
	Do(Deed),
	/// 内置搜索的索引坏了，重建到了哪一步。
	Rebuild(Rebuild),
	/// 自动检查的结果。
	Probed(String),
	/// 自动检查：本来要打开的文件、网址或者程序，或者要改的开机启动。
	Opened(String),
}

/// 自动检查时不真的改开机启动，只用 [`Said::Opened`] 告诉主程序本来要改成什么。
pub fn startup_line(on: bool) -> String {
	format!("开机启动改成 {on}")
}

/// 要主程序做的事。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Deed {
	NewZone,
	NewFolderZone,
	TidyUp,
	/// 换成这份备份或者导出的配置，然后重启。用户已经答应了。
	Restore(PathBuf),
	/// 换成这份换版本前的备份，然后重启。用户已经答应了。
	RestoreSwitch(PathBuf),
	/// 打开全局的液态玻璃编辑器。
	EditGlass,
	/// 打开调全局图标大小和间距的对话框。
	EditIcons,
	/// 图标的大小和间距调成了这样，后一项是用户点了确定。
	Icons(IconOptions, bool),
	/// 清除各分区单独设置的外观。
	ResetAppearance,
	/// 打开或者停掉液态玻璃的取景。
	Capture(bool),
	/// 取景按不按浮点格式来，只管这次运行。
	Bright(bool),
	/// 分区的不透明度调到了多少，后一项是用户点了确定。
	Opacity(f64, bool),
	/// 先在分区上看看这种材质和画质，空的是不看了。
	TryGlass(Option<Box<(GlassStyle, GlassQuality)>>),
	/// 编辑器里有没有还没用上的改动。
	Drafting(bool),
	/// 开始或者结束录入快捷键。录的时候按原来的组合不能触发速览。
	Recording(bool),
	/// 用上编辑器里改好的材质。
	Glass(Box<Recipe>),
	/// 填好了智能分区的条件。
	Smart(Box<Conditions>),
	/// 打开验证分区密码锁的对话框。
	Lock(Errand),
	/// 验证通过了，或者密码设好了，后一种带着新密码的校验串。
	Passed(Option<String>),
	/// 激活了赞助版。
	Activated,
	CheckUpdate,
	/// 下载并安装显示着的新版本。
	InstallUpdate,
	SkipUpdate,
	/// 不下载了，更新和换版本都用它。
	CancelUpdate,
	/// 找能换回去的经典版。
	FindClassic,
	/// 用户看过换回经典版的说明，答应了没有。
	GoBack(bool),
	Restart,
}

/// 说给主程序听。它不在了就算了，窗口会自己关。
pub fn say(said: &Said) {
	let mut output = std::io::stdout().lock();
	let _ = writeln!(output, "{}", serde_json::to_string(said).expect("只有文字和数"));
	let _ = output.flush();
}

/// 主程序不在了。
struct Gone;

/// 主程序说的话，断开就是它不在了。
type Heard = Receiver<Sent>;

/// 窗口开着的时候，把主程序说的话交给它。配置变了，窗口的外衣跟着变。
fn relay(heard: Heard) -> impl FnOnce(Poster) {
	move |poster| {
		std::thread::spawn(move || {
			for sent in heard {
				if let Sent::State { settings, state, .. } = &sent
					&& coat::follow(settings, state)
				{
					poster.send(Restyle);
				}
				match sent {
					Sent::Probe(probe) => poster.send(probe),
					sent => poster.send(sent),
				}
			}
			poster.send(Gone);
		});
	}
}

/// 子进程这一侧：看第一条说开哪个窗口，开到用户关掉为止。
pub fn serve() -> windows::core::Result<()> {
	let mut input = BufReader::new(std::io::stdin());
	let mut line = String::new();
	input.read_line(&mut line)?;
	let (which, settings, state) = match serde_json::from_str(&line) {
		Ok(Sent::Start { which, settings, state }) => (which, *settings, state),
		Ok(_) => return Ok(()),
		Err(error) => {
			log(format_args!("看不懂主程序的话：{error}"));
			return Ok(());
		}
	};
	text::set_language(if state.english { Language::English } else { Language::Chinese });
	let (sender, heard) = channel();
	std::thread::spawn(move || {
		for line in input.lines().map_while(Result::ok) {
			match serde_json::from_str::<Sent>(&line) {
				Ok(sent) => {
					if sender.send(sent).is_err() {
						return;
					}
				}
				Err(error) => log(format_args!("看不懂主程序的话：{error}")),
			}
		}
	});
	coat::put_on(&settings, &state, matches!(which, Which::Settings(_)));
	let result = match which {
		Which::Settings(page) => window::open(page, settings, state, relay(heard)),
		Which::Glass { style, local, quiet } => studio::open(style, local, quiet, settings, state, relay(heard)),
		Which::Opacity(start) => dialogs::opacity(start, relay(heard)),
		Which::Icons { options, standard, local } => icons::open(options, standard, local, relay(heard)),
		Which::Smart { form, new, desktops } => dialogs::smart(form, new, desktops, state.sandbox, relay(heard)),
		Which::Lock { errand, zone } => lock::open(errand, &zone, settings, state.sandbox, heard),
	};
	crate::ui::window::undress();
	result
}
