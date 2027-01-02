//! 自动测试和测量：依次执行的步骤、模拟的操作、要等到的结果。

use super::*;

/// 自动测量的步骤，依次执行。
#[derive(Clone, Debug)]
pub enum Step {
	Wait(f64),
	/// 等到进程启动后的第几秒。
	Until(f64),
	Memory(&'static str),
	/// 拖动第几个分区，持续几秒，绕圈半径。
	Drag(usize, f64, f64),
	/// 按住第几个分区的标题或标签拖到一个地方再松手，持续几秒。最后一项是有没有按住 Shift。
	Carry(usize, Place, f64, bool),
	/// 同上，不按 Shift，拖到以后不松手，用来看拖动中的画面。
	Hold(usize, Place, f64),
	/// 来回切换第一组标签，量从换标签到画好的耗时，共几次。
	Switch(usize),
	/// 所有分区依次卷起、展开，共几次。
	Roll(usize),
	/// 上下来回滚动第一个分区，共几格。
	Scroll(usize),
	/// 鼠标每毫秒动一下，走几秒，可以同时每秒点几下。只在第几个分区里走，不给就划过整个屏幕。
	Wander(Option<usize>, f64, u32),
	/// 先等动效做完，再看接下来几秒里是不是一次也没有提交。
	Quiet(f64, f64),
	/// 每种动效摆一个固定的样子，各存一张画面。
	Poses(PathBuf),
	/// 等文件夹列完、图标取完，最多等几秒。
	Loaded(f64),
	/// 在后台不停改动文件夹，持续几秒，不等它做完。
	Churn(f64),
	Act(Act),
	/// 做一件事，前面是说明。
	Do(&'static str, fn(&mut App) -> Result<()>),
	/// 等到成立，最多等几秒。
	Check(&'static str, fn(&App) -> bool, f64),
	/// 等到符合预期，最多等几秒。
	Expect(Expect, f64),
	Idle(f64),
	/// 什么都不做，看主循环是不是真的停下来等着，前面是说明，后面是几秒。
	Still(&'static str, f64),
	/// 播放动态壁纸，看这几秒里跟上了多少帧、花了多少 CPU。
	Play(f64),
	/// 同一张图，比较取景得到的和直接当壁纸用的画出来差多少。
	SameGlass,
	/// 连续重画最上层分区并等显卡做完，量一帧的实际耗时。
	Bench(usize),
	CheckHit,
	Snapshot(PathBuf),
	Quit,
}

/// 不符了几次。
static MISSED: AtomicU32 = AtomicU32::new(0);

/// 一项检查的结论。不符的记下来，退出码跟着它，只看退出码也不会漏掉。
pub(super) fn verdict(met: bool) -> &'static str {
	if met {
		"通过"
	} else {
		MISSED.fetch_add(1, Ordering::Relaxed);
		"不符"
	}
}

/// 到现在为止没有一项不符。
pub fn passed() -> bool {
	MISSED.load(Ordering::Relaxed) == 0
}

/// 检查多等几倍，由环境变量 `CHECK_SLACK` 给，电脑忙的时候用。只影响等多久才算不符，记下的耗时照旧。
fn slack() -> f64 {
	static SLACK: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
	*SLACK.get_or_init(|| std::env::var("CHECK_SLACK").ok().and_then(|v| v.parse().ok()).filter(|v| *v >= 1.0).unwrap_or(1.0))
}

/// 拖到哪里。
#[derive(Clone, Copy, Debug)]
pub enum Place {
	/// 第几个分区的标签上。没有合并时是标题栏正中。
	Tab(usize),
	/// 离按下的地方这么远。
	By(i32, i32),
}

/// 模拟的一次操作，和真实操作一样经过窗口消息。分区和图标都用序号，分区合并以后序号不变。
#[derive(Clone, Debug)]
pub enum Act {
	Hover(usize, usize),
	Leave,
	/// 鼠标停在分区左边外面，隔这么远。
	Near(usize, i32),
	/// 从现在起数每个分区的玻璃画了几次。
	Count,
	Click(usize, usize, bool),
	ClickBlank(usize),
	DoubleClick(usize, usize),
	Wheel(usize, i32),
	/// 按住标题栏，把分区拖开这么远再松手。
	DragBy(usize, i32, i32),
	/// 点第几个分区的标签。没有合并时是点标题栏正中。
	Tab(usize),
	/// 点第几个分区的卷起按钮。
	Toggle(usize),
	/// 在第几个分区的文件夹里新建、改名、删除一个文件。
	Create(usize, &'static str),
	Rename(usize, &'static str, &'static str),
	Delete(usize, &'static str),
	/// 在图标上按右键弹出菜单，最后一项是菜单进程要做的事，见 `menu` 里的说明。
	Menu(usize, usize, &'static str),
	/// 在图标上按下右键，先不松开。
	MenuDown(usize, usize),
	/// 不要准备好的菜单，下一次从头来。
	Forget,
	/// 结束准备好的菜单进程，界面不知道。
	Kill,
	/// 动态壁纸开始或者退出，只对测试画面有效。
	Film(bool),
	/// 用一个窗口从右边起盖住屏幕的百分之几，零是拿走。只在隔离桌面上做。
	Cover(i32),
	/// 记一行说明。
	Note(&'static str),
	/// 在后台一个接一个地弹出几次菜单，不等它做完。
	Menus(usize),
	/// 在分区的文件夹里生成一个这么多 MB 的文件。
	Fill(usize, &'static str, u64),
	/// 把一个分区里的文件拖到另一个分区。目标是不显示的标签时，放到它的标签上。
	Drop { from: usize, name: &'static str, to: usize, copy: bool, release: bool },
}

#[derive(Clone, Debug)]
pub enum Expect {
	Hover(Option<(usize, usize)>),
	Selected(Vec<(usize, usize)>),
	/// 合并在一起的分区，按标签顺序，最后一项是当前标签。
	Group(&'static [usize], usize),
	/// 分区有没有卷起。
	Collapsed(usize, bool),
	/// 滚到了顶端，或者底端。
	Top(usize),
	Bottom(usize),
	Has(usize, &'static str),
	Lacks(usize, &'static str),
	Opened(usize),
	/// 动态壁纸的状态。
	Live(State),
	/// 分区玻璃的样子，中间一项是说明。
	Look(usize, &'static str, fn(&Look) -> bool),
	/// 从 `Act::Count` 起，重画过玻璃的正好是这些分区。
	Painted(&'static [usize]),
	/// 结束了几个菜单进程、几个移动复制进程，其中几个没有正常结束。
	Finished { menus: usize, transfers: usize, failed: usize },
}

pub(super) enum Task {
	None,
	Until(f64),
	Sampling { label: &'static str, left: u32, next: f64, max: Memory },
	Dragging { until: f64 },
	Rolling { left: usize, next: f64 },
	Scrolling { left: usize, total: usize, next: f64 },
	Loading { until: f64 },
	Checking { what: &'static str, met: fn(&App) -> bool, since: f64, until: f64 },
	Expecting { what: Expect, since: f64, until: f64 },
	/// 最后一项是开始时提交过几次、内容重画过几块。
	Quieting { from: f64, until: f64, start: Option<(u64, u64)> },
	Playing { until: f64, from: f64, commits: u64, contents: u64, cpu: (f64, f64), sent: u64, frame: u64 },
	Idling { until: f64, commits: u64, moves: u64, cpu: f64, from: f64 },
	Stilling { what: &'static str, until: f64, from: f64, rounds: u64, cpu: f64 },
}

/// 静止时主循环一秒最多走几步。鼠标不在分区里时每秒看十次它在哪里，别的到点的事很少。
const CALM_ROUNDS: f64 = 40.0;

/// 自动拖动的速度，单位像素每秒。240 Hz 下每次刷新走 5 像素。
pub(super) const SCRIPT_SPEED: f64 = 1200.0;

impl App {
	/// 推进自动测量，返回下一次需要醒来的时刻。
	pub(super) fn advance(&mut self) -> Result<Option<f64>> {
		loop {
			// 模拟的拖放做完才走下一步。
			if self.rehearsing || matches!(self.next, Some(Next::Simulate(_))) {
				return Ok(None);
			}
			let at = now();
			match &mut self.task {
				Task::None => {
					let Some(step) = self.steps.pop_front() else {
						return Ok(None);
					};
					self.begin(step)?;
					if self.quit {
						return Ok(None);
					}
				}
				Task::Until(until) => {
					if at < *until {
						return Ok(Some(*until));
					}
					self.task = Task::None;
				}
				Task::Sampling { label, left, next, max } => {
					if at < *next {
						return Ok(Some(*next));
					}
					let mut sample = Memory::sample();
					(sample.video, sample.shared_video) = self.gpu.video_memory();
					*max = max.max(sample);
					*left -= 1;
					*next = at + 1.0;
					if *left == 0 {
						log(format_args!("内存（{label}，5 次最大值）：{max}"));
						log(format_args!("内存构成：{}", own_breakdown()));
						log(format_args!("最大的普通分配：{} MB", largest_allocations()));
						self.task = Task::None;
					}
				}
				Task::Dragging { until } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let held = self.drag.as_ref().map(|d| (d.screen, d.hand)).or_else(|| self.tab_drag.as_ref().map(|t| (t.screen, t.hand)));
					if let Some((screen, hand)) = held {
						// 和真实操作一样经过窗口消息松开。
						post(&self.screens[screen], WM_LBUTTONUP, hand.at(at))?;
					} else {
						self.script = None;
						log("自动拖动没有开始，这一段的数据无效");
					}
					self.task = Task::Until(at + 0.3);
				}
				Task::Rolling { left, next } => {
					if at < *next {
						return Ok(Some(*next));
					}
					if *left == 0 {
						self.task = Task::None;
						continue;
					}
					*left -= 1;
					*next = at + 0.4;
					let turn = *left;
					let screen = &self.screens[0];
					let index = turn % screen.fences.len();
					let point = button_center(screen, index, Button::Roll);
					if hit_test(&screen.order, &screen.shapes(), screen.area, point) == Hit::Button(index, Button::Roll) {
						post(screen, WM_LBUTTONDOWN, point)?;
					} else {
						// 箭头被别的分区压住时点不到，直接切换。
						self.toggle(0, index);
					}
				}
				Task::Scrolling { left, total, next } => {
					if at < *next {
						return Ok(Some(*next));
					}
					if *left == 0 {
						self.task = Task::None;
						continue;
					}
					// 两格往下、两格往上，一直连着滚，不会滚到头就停。
					let delta = if (*total - *left) / 2 % 2 == 0 { -1 } else { 1 };
					*left -= 1;
					*next = at + 0.15;
					self.act(&Act::Wheel(0, delta))?;
				}
				Task::Loading { until } => {
					let (until, loading) = (*until, self.loading());
					if loading && at < until {
						return Ok(Some(until));
					}
					if loading {
						log("文件夹没有在限定时间内读完");
					}
					self.task = Task::None;
				}
				Task::Checking { what, met, since, until } => {
					let (what, met, since, until) = (*what, *met, *since, *until);
					let met = met(self);
					if !met && at < until {
						// 不是所有变化都会叫醒消息循环，隔一会儿看一次。
						return Ok(Some((at + 0.05).min(until)));
					}
					log(format_args!("操作检查{}：{what}，{:.0} 毫秒", verdict(met), (at - since) * 1000.0));
					self.task = Task::None;
				}
				Task::Expecting { what, since, until } => {
					let (what, since, until) = (what.clone(), *since, *until);
					let met = self.meets(&what);
					if !met && at < until {
						return Ok(Some(until));
					}
					let took = (at - since) * 1000.0;
					let result = verdict(met);
					if let Expect::Look(number, name, _) = what {
						let look = if met { String::new() } else { format!("，{:?}", self.screens[0].fences[self.locate(number).1].look) };
						log(format_args!("操作检查{result}：分区 {number} 的玻璃「{name}」，{took:.0} 毫秒{look}"));
					} else {
						log(format_args!("操作检查{result}：{what:?}，{took:.0} 毫秒"));
					}
					self.task = Task::None;
				}
				Task::Quieting { from, until, start } => {
					if at < *from {
						return Ok(Some(*from));
					}
					let (from, until, start) = (*from, *until, *start);
					let now = (self.commits, self.count_contents());
					let Some(start) = start else {
						// 按钮要在鼠标离开一会儿以后才淡出，不算动效没停。
						if let Some(fade) = self.fading() {
							self.task = Task::Quieting { from: fade, until: fade + until - from, start: None };
							return Ok(Some(fade));
						}
						self.task = Task::Quieting { from, until, start: Some(now) };
						return Ok(Some(until));
					};
					if at < until {
						return Ok(Some(until));
					}
					// 内容有变化说明是文件或图标变了，不是动效没停。
					let (count, contents, seconds) = (now.0 - start.0, now.1 - start.1, until - from);
					log(format_args!("操作检查{}：动效停下以后 {seconds:.1} 秒里提交 {count} 次，内容重画 {contents} 块", verdict(count == 0)));
					self.task = Task::None;
				}
				Task::Playing { until, from, commits, contents, cpu, sent, frame } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let (from, used, sampled) = (*from, exact_cpu_seconds() - cpu.0, cpu_seconds() - cpu.1);
					let seconds = at - from;
					let (sent, composed) = (self.live.as_ref().map_or(0, Live::sent) - *sent, compositor_frame().0 - *frame);
					let (commits, contents) = (*commits, *contents);
					let (commits, contents) = (self.commits - commits, self.count_contents() - contents);
					let shown = self.live.as_mut().and_then(|l| l.shown.take()).unwrap_or_default();
					let each: Vec<usize> = (0..seconds as usize).map(|s| shown.iter().filter(|f| (f.0 - from) as usize == s).count()).collect();
					let mut delays: Vec<f32> = shown.iter().map(|f| f.1).collect();
					delays.sort_by(f32::total_cmp);
					let pick = |part: usize| delays.get((delays.len() * part / 100).min(delays.len().saturating_sub(1))).map_or(0.0, |d| d * 1000.0);
					log(format_args!(
						"播放 {seconds:.1} 秒：系统合成 {composed} 次，送来 {sent} 帧，换上 {} 帧，每秒 {:.1} 帧；从送来到提交中位 {:.2} 毫秒，99 分位 {:.2}，最慢 {:.2}；提交 {commits} 次，内容重画 {contents} 块，CPU {:.1} 毫秒，相当于单核的 {:.2}%（系统抽样 {:.2}%）；每一秒的帧数 {each:?}",
						delays.len(), delays.len() as f64 / seconds, pick(50), pick(99), pick(100), used * 1000.0, used / seconds * 100.0, sampled / seconds * 100.0
					));
					self.task = Task::None;
				}
				Task::Stilling { what, until, from, rounds, cpu } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let (seconds, what) = (at - *from, *what);
					let (rounds, cpu) = ((self.rounds - *rounds) as f64 / seconds, (exact_cpu_seconds() - *cpu) / seconds * 100.0);
					log(format_args!("操作检查{}：静止，{what}，主循环每秒 {rounds:.0} 步，相当于单核的 {cpu:.2}%", verdict(rounds <= CALM_ROUNDS)));
					self.task = Task::None;
				}
				Task::Idling { until, commits, moves, cpu, from } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let used = cpu_seconds() - *cpu;
					log(format_args!(
						"静止 {:.1} 秒：提交 {} 次，CPU {:.1} 毫秒，相当于单核的 {:.4}%，期间收到鼠标消息 {} 次{}",
						at - *from,
						self.commits - *commits,
						used * 1000.0,
						used / (at - *from) * 100.0,
						self.moves - *moves,
						if self.moves == *moves { "" } else { "，有人碰过鼠标，这一段不算" },
					));
					self.task = Task::None;
				}
			}
		}
	}

	pub(super) fn begin(&mut self, step: Step) -> Result<()> {
		let at = now();
		self.task = match step {
			Step::Wait(seconds) => Task::Until(at + seconds),
			Step::Until(age) => Task::Until(at + (age - process_age()).max(0.0)),
			Step::Memory(label) => Task::Sampling { label, left: 5, next: at, max: Memory::default() },
			Step::Drag(target, seconds, radius) => {
				let target = target % self.screens[0].fences.len();
				let screen = &self.screens[0];
				let point = title_point(screen, target);
				if hit_test(&screen.order, &screen.shapes(), screen.area, point) != Hit::Title(target) {
					// 标题栏被别的分区压住时点不到，先提到最上层。
					self.screens[0].bring_to_front(target)?;
					self.commit()?;
				}
				log(format_args!("自动拖动「{}」{seconds} 秒，半径 {radius} 像素", self.screens[0].fences[target].tab().group.title));
				self.script = Some(Hand::Circle { start: at, from: point, radius });
				post(&self.screens[0], WM_LBUTTONDOWN, point)?;
				Task::Dragging { until: at + seconds }
			}
			Step::Carry(number, place, seconds, _) | Step::Hold(number, place, seconds) => {
				let shift = matches!(step, Step::Carry(.., true));
				let from = self.tab_center(number);
				let to = match place {
					Place::Tab(number) => self.tab_center(number),
					Place::By(x, y) => Point { x: from.x + x, y: from.y + y },
				};
				let (screen, fence, _) = self.locate(number);
				// 可能被别的分区压住，先提到最上层。
				self.screens[screen].bring_to_front(fence)?;
				self.script = Some(Hand::Line { start: at, from, to, seconds });
				post_with(&self.screens[screen], WM_LBUTTONDOWN, if shift { MK_SHIFT.0 as usize } else { 0 }, from)?;
				// 到了以后停一下再松手。
				let until = at + seconds + 0.05;
				if matches!(step, Step::Hold(..)) { Task::Until(until) } else { Task::Dragging { until } }
			}
			Step::Switch(times) => {
				self.time_switch(times)?;
				Task::None
			}
			Step::Roll(times) => {
				log(format_args!("自动卷起和展开，共 {times} 次"));
				Task::Rolling { left: times, next: at }
			}
			Step::Scroll(times) => {
				log(format_args!("自动滚动第一个分区，共 {times} 格"));
				Task::Scrolling { left: times, total: times, next: at }
			}
			Step::Loaded(seconds) => Task::Loading { until: at + seconds },
			Step::Churn(seconds) => {
				if let Some(folders) = self.own_folders() {
					log(format_args!("在后台不停改动文件夹，持续 {seconds} 秒"));
					demo::churn(folders, seconds);
				}
				Task::None
			}
			Step::Act(act) => {
				self.act(&act)?;
				Task::None
			}
			Step::Do(what, act) => {
				if let Err(error) = act(self) {
					log(format_args!("操作检查{}：{what}没有做成，{error}", verdict(false)));
				}
				// 刚才算好的醒来时刻里没有这个动作定下的事，马上再看一遍。
				self.next.get_or_insert(Next::Again);
				Task::None
			}
			Step::Check(what, met, seconds) => Task::Checking { what, met, since: at, until: at + seconds * slack() },
			Step::Expect(what, seconds) => Task::Expecting { what, since: at, until: at + seconds },
			Step::Idle(seconds) => Task::Idling { until: at + seconds, commits: self.commits, moves: self.moves, cpu: cpu_seconds(), from: at },
			Step::Still(what, seconds) => Task::Stilling { what, until: at + seconds, from: at, rounds: self.rounds, cpu: exact_cpu_seconds() },
			Step::Play(seconds) => {
				if let Some(live) = &mut self.live {
					live.shown = Some(Vec::new());
				}
				Task::Playing { until: at + seconds, from: at, commits: self.commits, contents: self.count_contents(), cpu: (exact_cpu_seconds(), cpu_seconds()), sent: self.live.as_ref().map_or(0, Live::sent), frame: compositor_frame().0 }
			}
			Step::SameGlass => {
				self.compare_glass()?;
				Task::None
			}
			Step::Wander(number, seconds, clicks) => {
				let s = &self.screens[0];
				// 分区里靠边的地方留出来，不会碰到别的分区。整个屏幕时四边也留一点。
				let area = number.map_or(s.work.inflate(-20), |n| {
					let fence = self.locate(n).1;
					let whole = s.fences[fence].whole();
					let body = s.frame(fence).body().offset(whole.left, whole.top);
					body.inflate(-body.width().min(body.height()) / 8)
				});
				log(format_args!("鼠标{}移动 {seconds} 秒，每秒点 {clicks} 下", number.map_or("划过整个屏幕".to_owned(), |n| format!("在分区 {n} 里"))));
				wander(s, area, seconds, clicks);
				Task::Until(at + seconds + 0.1)
			}
			Step::Quiet(rest, seconds) => Task::Quieting { from: at + rest, until: at + rest + seconds, start: None },
			Step::Poses(path) => {
				self.poses(&path)?;
				Task::None
			}
			Step::Bench(times) => {
				self.bench(times)?;
				Task::None
			}
			Step::CheckHit => {
				self.check_hit();
				Task::None
			}
			Step::Snapshot(_) if self.source == Source::Desktop => {
				log("正在用真实桌面的动态壁纸，不保存画面");
				Task::None
			}
			Step::Snapshot(path) => {
				for (i, screen) in self.screens.iter().enumerate() {
					let path = path.with_extension(format!("{i}.png"));
					snapshot::save(&self.gpu, &screen.compose(&self.gpu, &self.painter)?, &path)?;
					// 散放图标单独在一个窗口里。
					for (window, name) in [(screen.canvas, "window.png"), (screen.ground, "ground.png")] {
						snapshot::capture(window, screen.area.width(), screen.area.height(), &path.with_extension(name))?;
					}
					log(format_args!("画面已存到 {}", path.display()));
				}
				Task::None
			}
			Step::Quit => {
				self.quit = true;
				Task::None
			}
		};
		Ok(())
	}

	/// 测试文件夹里各分区的目录。不是本程序生成的就不许改动，返回空。
	pub(super) fn own_folders(&self) -> Option<Vec<PathBuf>> {
		let mut tabs: Vec<&Tab> = self.tabs().collect();
		tabs.sort_by_key(|t| t.number);
		let folders: Vec<PathBuf> = tabs.iter().filter_map(|t| t.group.folder.clone()).collect();
		let own = folders.first().and_then(|f| f.parent()).is_some_and(demo::is_demo);
		if !own {
			log("不是 --make-folder 生成的测试文件夹，跳过改动文件的步骤");
		}
		own.then_some(folders)
	}

	/// 要用到菜单进程和拖放的操作。不是这类操作时返回假。
	pub(super) fn act_on_files(&mut self, act: &Act) -> Result<bool> {
		let (Act::Menu(..) | Act::Menus(_) | Act::Fill(..) | Act::Drop { .. }) = act else {
			return Ok(false);
		};
		if let Act::Menu(_, _, probe) = act {
			// 消息在 `act` 里发。
			self.probe = probe;
			return Ok(false);
		}
		let Some(folders) = self.own_folders() else {
			return Ok(true);
		};
		match *act {
			Act::Menus(times) => {
				let first = std::fs::read_dir(&folders[0]).ok().and_then(|f| f.flatten().next()).map(|f| f.path());
				if let (Some(path), Some(watcher)) = (first, &self.watcher) {
					self.menus += times;
					let request = move || Request { point: Point { x: 40, y: 1400 }, above: false, extended: false, started: now(), probe: "close".to_owned(), subject: crate::menu::Subject::Items(vec![path.clone()]), ..Default::default() };
					jobs::repeat_menu(times, request, watcher.reporter.clone());
				}
			}
			Act::Fill(fence, name, size) => {
				let made = std::fs::File::create(folders[fence].join(name)).and_then(|f| f.set_len(size << 20));
				if let Err(error) = made {
					log(format_args!("操作检查{}：生成大文件失败，{error}", verdict(false)));
				}
			}
			Act::Drop { from, name, to, copy, release } => {
				// 目标可能被前面拖动过的分区压住，先提到最上层。
				let (_, fence, tab) = self.locate(to);
				self.screens[0].bring_to_front(fence)?;
				let f = &self.screens[0].fences[fence];
				let bounds = f.visible();
				let middle = Point { x: (bounds.left + bounds.right) / 2, y: (bounds.top + bounds.bottom) / 2 };
				let at = if tab == f.active { middle } else { self.tab_center(to) };
				let keys = transfer::Keys { control: copy, ..Default::default() };
				self.next = Some(Next::Simulate(transfer::Rehearsal { paths: vec![folders[from].join(name)], at, keys, hold: 0.0, release, leave: false }));
			}
			_ => {}
		}
		Ok(true)
	}

	/// 第几个分区的标签正中，没有合并时是标题栏正中。屏幕坐标。
	pub(super) fn tab_center(&self, number: usize) -> Point {
		let (screen, fence, tab) = self.locate(number);
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let r = f.strips.get(tab).copied().unwrap_or_else(|| s.frame(fence).title_room(0, true));
		r.offset(f.whole().left, f.whole().top).middle()
	}

	/// 执行一次模拟的操作。
	pub(super) fn act(&mut self, act: &Act) -> Result<()> {
		if self.act_on_files(act)? {
			return Ok(());
		}
		if let Act::Tab(number) | Act::Toggle(number) = *act {
			// 可能被别的分区压住，先提到最上层。
			let fence = self.locate(number).1;
			self.screens[0].bring_to_front(fence)?;
		}
		let screen = &self.screens[0];
		let middle = |r: Rect| Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
		let place = |number: usize| self.locate(number).1;
		let on = |number: usize, item: usize| {
			let fence = place(number);
			let (cell, bounds) = (middle(self.cell(0, fence, item)), screen.fences[fence].whole());
			Point { x: bounds.left + cell.x, y: bounds.top + cell.y }
		};
		match *act {
			Act::Tab(number) => {
				post(screen, WM_LBUTTONDOWN, self.tab_center(number))?;
				post(screen, WM_LBUTTONUP, self.tab_center(number))
			}
			Act::Toggle(number) => {
				post(screen, WM_LBUTTONDOWN, button_center(screen, place(number), Button::Roll))
			}
			Act::DragBy(fence, x, y) => {
				let from = title_point(screen, place(fence));
				post(screen, WM_LBUTTONDOWN, from)?;
				post(screen, WM_LBUTTONUP, Point { x: from.x + x, y: from.y + y })
			}
			Act::MenuDown(fence, item) => post(screen, WM_RBUTTONDOWN, on(fence, item)),
			Act::Forget => {
				(self.ready_menu, self.prepare_at) = (None, None);
				Ok(())
			}
			Act::Kill => {
				self.ready_menu.iter().for_each(Menu::kill);
				Ok(())
			}
			Act::Film(present) => {
				self.live.iter().for_each(|l| l.present(present));
				Ok(())
			}
			Act::Cover(percent) => self.cover(percent),
			Act::Note(text) => {
				log(text);
				Ok(())
			}
			Act::Hover(fence, item) => post(screen, WM_MOUSEMOVE, on(fence, item)),
			Act::Near(number, distance) => {
				let r = screen.fences[place(number)].visible();
				post(screen, WM_MOUSEMOVE, Point { x: r.left - distance, y: (r.top + r.bottom) / 2 })
			}
			Act::Count => {
				self.painted = self.count_painted();
				Ok(())
			}
			Act::Leave => {
				HELD.set(Some(pointer::FAR));
				unsafe { PostMessageW(Some(screen.input), WM_MOUSELEAVE, WPARAM(0), LPARAM(0)) }
			}
			Act::Click(fence, item, add) => {
				post_with(screen, WM_LBUTTONDOWN, if add { MK_CONTROL.0 as usize } else { 0 }, on(fence, item))?;
				post(screen, WM_LBUTTONUP, on(fence, item))
			}
			Act::ClickBlank(fence) => {
				// 左边的内边距里没有图标，又在调整大小的边以内。
				let r = screen.fences[place(fence)].visible();
				let inset = (6.5 * screen.metrics.scale) as i32;
				post(screen, WM_LBUTTONDOWN, Point { x: r.left + inset, y: r.bottom - 4 * inset })
			}
			Act::Menu(fence, item, _) => {
				post(screen, WM_RBUTTONDOWN, on(fence, item))?;
				post(screen, WM_RBUTTONUP, on(fence, item))
			}
			Act::Menus(_) | Act::Fill(..) | Act::Drop { .. } => Ok(()),
			Act::DoubleClick(fence, item) => post(screen, WM_LBUTTONDBLCLK, on(fence, item)),
			Act::Wheel(fence, notches) => {
				let point = middle(screen.fences[place(fence)].visible());
				let keys = ((notches * WHEEL_DELTA as i32) << 16) as u32 as usize;
				// 滚轮消息带的是屏幕坐标，和其他鼠标消息不同。
				let position = (point.x as u16 as u32 | (point.y as u16 as u32) << 16) as isize;
				unsafe { PostMessageW(Some(screen.input), WM_MOUSEWHEEL, WPARAM(keys), LPARAM(position)) }
			}
			Act::Create(..) | Act::Rename(..) | Act::Delete(..) => {
				let Some(folders) = self.own_folders() else {
					return Ok(());
				};
				let result = match *act {
					Act::Create(fence, name) => std::fs::write(folders[fence].join(name), ""),
					Act::Rename(fence, from, to) => std::fs::rename(folders[fence].join(from), folders[fence].join(to)),
					Act::Delete(fence, name) => std::fs::remove_file(folders[fence].join(name)),
					_ => Ok(()),
				};
				if let Err(error) = result {
					log(format_args!("操作检查{}：{act:?} 失败，{error}", verdict(false)));
				}
				Ok(())
			}
		}
	}

	pub(super) fn meets(&self, what: &Expect) -> bool {
		let fence = |number: usize| &self.screens[0].fences[self.locate(number).1];
		let tab = |number: usize| self.tabs().find(|t| t.number == number).expect("合并和拆开都不会丢掉标签");
		// 比较文件名而不是显示名，显示名会按系统设置隐藏扩展名。
		let has = |number: usize, name: &str| tab(number).group.items.iter().any(|i| i.icon.is_some() && i.path.as_ref().is_some_and(|p| p.ends_with(name)));
		match what {
			Expect::Hover(at) => {
				let place = |at: At| match at.home {
					Home::Fence(fence) => Some((self.screens[at.screen].fences[fence].tab().number, at.index)),
					Home::Desktop => None,
				};
				self.hovered_item().and_then(place) == *at
			}
			Expect::Selected(list) => {
				let mut selected: Vec<(usize, usize)> =
					self.tabs().flat_map(|t| t.group.items.iter().enumerate().filter(|(_, i)| i.selected).map(move |(i, _)| (t.number, i))).collect();
				selected.sort_unstable();
				selected == *list
			}
			Expect::Group(numbers, active) => {
				let f = fence(*active);
				f.tab().number == *active && f.tabs.iter().map(|t| t.number).eq(numbers.iter().copied())
			}
			Expect::Collapsed(number, collapsed) => {
				let f = fence(*number);
				let frame = f.frame(&self.screens[0].metrics);
				f.collapsed == *collapsed && f.roll.is_none() && f.extent == if *collapsed { frame.strip() } else { frame.extent() }
			}
			Expect::Top(number) => fence(*number).scrolling.is_none() && tab(*number).scroll == 0,
			Expect::Bottom(number) => {
				let (f, t) = (fence(*number), tab(*number));
				f.scrolling.is_none() && t.scroll > 0 && t.scroll == f.frame(&self.screens[0].metrics).max_scroll(&f.flow)
			}
			Expect::Has(fence, name) => has(*fence, name),
			Expect::Lacks(fence, name) => !has(*fence, name),
			Expect::Opened(times) => self.opened == *times,
			Expect::Live(state) => self.live_state() == *state,
			Expect::Look(number, _, meets) => meets(&fence(*number).look),
			Expect::Painted(numbers) => self.count_painted().iter().zip(&self.painted).enumerate().all(|(i, (now, before))| (now != before) == numbers.contains(&i)),
			Expect::Finished { menus, transfers, failed } => self.finished == (*menus, *transfers, *failed),
		}
	}

	/// 每个编号所在的分区，玻璃画过几次。
	pub(super) fn count_painted(&self) -> Vec<u64> {
		(0..self.tabs().count()).map(|number| self.screens[0].fences[self.locate(number).1].painted).collect()
	}

	pub(super) fn count_contents(&self) -> u64 {
		self.screens.iter().map(|s| s.contents).sum()
	}

	/// 盖一个不透明的窗口，当作别的程序。
	pub(super) fn cover(&mut self, percent: i32) -> Result<()> {
		if let Some(window) = self.cover.take() {
			unsafe { DestroyWindow(window)? };
		}
		if percent > 0 && self.isolated {
			let area = self.screens[0].area;
			let width = area.width() * percent / 100;
			// 这一类窗口默认让鼠标穿过去，加上 SS_NOTIFY 才和别的程序一样挡得住。
			let style = WS_POPUP | WS_VISIBLE | WINDOW_STYLE(0x100);
			self.cover = Some(unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("Static"), w!("遮挡"), style, area.right - width, area.top, width, area.height(), None, None, None, None)? });
		}
		Ok(())
	}

	/// 测试画面不动时，取景得到的壁纸和直接画出来的壁纸，各叠一遍全部分区，逐像素比较。
	pub(super) fn compare_glass(&mut self) -> Result<()> {
		let screen = &mut self.screens[0];
		let live = screen.paper().expect("用着玻璃").clone();
		let captured = snapshot::read(&self.gpu, &screen.compose(&self.gpu, &self.painter)?)?;
		let drawn = film::paint(&self.gpu, (live.width, live.height))?;
		screen.show_live(Some(Wallpaper { view: drawn.view, ..live.clone() }));
		let expected = snapshot::read(&self.gpu, &screen.compose(&self.gpu, &self.painter)?)?;
		screen.show_live(Some(live));
		let worst = captured.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
		let (captured, expected) = (captured.as_chunks::<4>().0, expected.as_chunks::<4>().0);
		let different = captured.iter().zip(expected).filter(|(a, b)| a != b).count();
		let colors: HashSet<&[u8; 4]> = captured.iter().step_by(997).collect();
		let good = self.live_state() == State::Playing && worst <= 2;
		log(format_args!("操作检查{}：取景的玻璃和直接画的最大差 {worst}/255，{different} 个像素不同，画面里约有 {} 种颜色", verdict(good), colors.len()));
		Ok(())
	}

	/// 每种动效摆一个固定的样子，全部分区都一样，各存一张画面，用来和 WPF 版的着色器逐像素比较。
	pub(super) fn poses(&mut self, path: &Path) -> Result<()> {
		let screen = &mut self.screens[0];
		let before: Vec<Look> = screen.fences.iter().map(|f| f.look).collect();
		for (name, look) in motion::poses(&screen.metrics) {
			for (f, before) in screen.fences.iter_mut().zip(&before) {
				f.look = look(*before);
			}
			snapshot::save(&self.gpu, &screen.compose(&self.gpu, &self.painter)?, &path.with_extension(format!("{name}.png")))?;
		}
		for (f, before) in screen.fences.iter_mut().zip(before) {
			f.look = before;
		}
		Ok(())
	}

	/// 量最上层分区一帧的耗时：重画玻璃、复制、提交，并等显卡做完。
	pub(super) fn bench(&mut self, times: usize) -> Result<()> {
		let top = *self.screens[0].order.last().expect("至少有一个分区");
		self.gpu.finish()?;
		let mut worst: f64 = 0.0;
		let start = now();
		for _ in 0..times {
			let at = now();
			self.screens[0].mark(top);
			self.screens[0].flush(&self.gpu, &self.painter)?;
			self.gpu.finish()?;
			worst = worst.max(now() - at);
		}
		let mean = (now() - start) / times as f64;
		log(format_args!("单帧耗时（含等显卡做完，{times} 次）：平均 {:.3} 毫秒，最大 {:.3} 毫秒", mean * 1000.0, worst * 1000.0));
		Ok(())
	}

	/// 量切换标签的耗时：先按下标签，从松开鼠标开始算，到重画、提交并等显卡做完。
	pub(super) fn time_switch(&mut self, times: usize) -> Result<()> {
		// 一共多久，其中等显卡多久。
		let mut spent = Vec::with_capacity(times);
		for _ in 0..times {
			let (window, f) = (self.screens[0].input, &self.screens[0].fences[0]);
			let next = f.tabs[(f.active + 1) % f.tabs.len()].number;
			let point = self.tab_center(next);
			self.press(window, point, MODIFIERKEYS_FLAGS(0))?;
			self.commit()?;
			self.gpu.finish()?;
			let at = now();
			self.release(Some(point))?;
			self.commit()?;
			let committed = now();
			self.gpu.finish()?;
			let done = now();
			spent.push((done - at, done - committed));
			if self.screens[0].fences[0].tab().number != next {
				log(format_args!("操作检查{}：点了标签 {next}，没有切换过去", verdict(false)));
			}
		}
		// 第一次要建文字的缓存，另外看。
		let first = spent.first().map_or(0.0, |s| s.0);
		let average = spent.iter().map(|s| s.0).sum::<f64>() / times as f64;
		let late = spent.iter().filter(|s| s.0 > 1.0 / 240.0).count();
		spent.sort_by(|a, b| a.0.total_cmp(&b.0));
		let ms = |v: f64| v * 1000.0;
		let (typical, worst) = (spent[times * 99 / 100], spent[times - 1]);
		log(format_args!(
			"切换标签 {times} 次（从松开鼠标到显卡做完）：第一次 {:.3} 毫秒，平均 {:.3}，99 分位 {:.3}，最慢 {:.3}（其中等显卡 {:.3}），超过 4.17 毫秒的 {late} 次",
			ms(first), ms(average), ms(typical.0), ms(worst.0), ms(worst.1)
		));
		Ok(())
	}

	/// 检查鼠标命中：分区内归本程序，投影、圆角外和空白处归下面的窗口。
	pub(super) fn check_hit(&self) {
		let mut failures = 0;
		let mut total = 0;
		let mut expect = |name: &str, x: i32, y: i32, screen: &Screen, own: Option<usize>| {
			// 本该落空的位置可能正好压着别的分区。落在别的分区边上时圆角说不准，跳过。
			let point = Point { x, y };
			let covered = screen.visible().iter().any(|r| r.contains(point));
			let inside = screen.visible().iter().any(|r| r.inflate(-12).contains(point));
			if own.is_none() && covered != inside && name != "圆角外" {
				return;
			}
			let ours = own.is_some() || inside;
			total += 1;
			let found = unsafe { WindowFromPoint(POINT { x, y }) };
			if (found == screen.input) != ours || found == screen.canvas {
				failures += 1;
				let got = if found == screen.input { "鼠标窗口" } else if found == screen.canvas { "画面窗口" } else { "别的窗口" };
				let near: Vec<Rect> = screen.visible().into_iter().filter(|r| r.inflate(2).contains(point)).collect();
				log(format_args!("命中检查{}：{name}（{x}, {y}）得到{got}，附近的分区 {near:?}", verdict(false)));
			}
		};
		for screen in &self.screens {
			for (i, fence) in screen.fences.iter().enumerate() {
				let r = fence.visible();
				expect("标题", r.left + r.width() / 2, r.top + 5, screen, Some(i));
				expect("右下内侧", r.right - 12, r.bottom - 12, screen, Some(i));
				expect("圆角外", r.left, r.top, screen, None);
				expect("投影", r.left + r.width() / 2, r.bottom + 6, screen, None);
				if fence.collapsed {
					expect("卷起后的原内容区", r.left + r.width() / 2, r.bottom + 100, screen, None);
				}
			}
			let r = screen.work;
			expect("空白", r.right - 20, r.bottom - 20, screen, None);
		}
		log(format_args!("命中检查：{total} 处，{failures} 处不符"));
	}
}

/// 标题栏上能按住拖动的一点，屏幕坐标。
fn title_point(screen: &Screen, fence: usize) -> Point {
	let whole = screen.fences[fence].whole();
	let bar = screen.frame(fence).bar_inner().offset(whole.left, whole.top);
	Point { x: bar.left + bar.width() / 3, y: (bar.top + bar.bottom) / 2 }
}

/// 标题栏按钮正中，屏幕坐标。
pub(super) fn button_center(screen: &Screen, fence: usize, button: Button) -> Point {
	let whole = screen.fences[fence].whole();
	let area = screen.frame(fence).buttons().into_iter().find(|b| b.0 == button).map_or(Rect::default(), |b| b.1);
	area.offset(whole.left, whole.top).middle()
}

pub(super) fn post(screen: &Screen, message: u32, point: Point) -> Result<()> {
	post_with(screen, message, 0, point)
}

pub(super) fn post_with(screen: &Screen, message: u32, keys: usize, point: Point) -> Result<()> {
	HELD.set(Some(point));
	let (x, y) = (point.x - screen.area.left, point.y - screen.area.top);
	let position = (x as u16 as u32 | (y as u16 as u32) << 16) as isize;
	unsafe { PostMessageW(Some(screen.input), message, WPARAM(keys), LPARAM(position)) }
}

/// 在后台发鼠标消息，模拟每毫秒报告一次位置的鼠标。
///
/// 真实的鼠标移动没有取走之前，系统会合并成一条，这里也是上一条处理完才发下一条。
pub(super) fn wander(screen: &Screen, area: Rect, seconds: f64, clicks: u32) {
	let (window, origin) = (screen.input.0 as isize, (screen.area.left, screen.area.top));
	std::thread::spawn(move || {
		let send = |message: u32, point: Point| {
			let (x, y) = (point.x - origin.0, point.y - origin.1);
			let position = (x as u16 as u32 | (y as u16 as u32) << 16) as isize;
			let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(position)) };
		};
		let (start, mut clicked) = (now(), 0);
		loop {
			let t = now() - start;
			if t >= seconds {
				return;
			}
			// 横竖两个方向的快慢不同，路线不重复。
			let along = |low: i32, high: i32, speed: f64| low + (f64::from(high - low) * (0.5 + 0.5 * (t * speed).sin())) as i32;
			let point = Point { x: along(area.left, area.right, 2.3), y: along(area.top, area.bottom, 3.7) };
			if !MOVE_PENDING.swap(true, Ordering::AcqRel) {
				send(WM_MOUSEMOVE, point);
			}
			if t * f64::from(clicks) > f64::from(clicked) {
				clicked += 1;
				send(WM_LBUTTONDOWN, point);
				send(WM_LBUTTONUP, point);
			}
			std::thread::sleep(std::time::Duration::from_millis(1));
		}
	});
}
