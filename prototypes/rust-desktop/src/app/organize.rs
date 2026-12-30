//! 一键整理和自动整理：按规则把桌面上散放的图标归入各个分区。规则与 WPF 版 `Services/DesktopOrganizer.cs` 一致。

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use super::flights::Boarding;
use super::*;
use crate::files::{Fact, Purpose, Request};
use crate::flight::{GROUP_STAGGER, STAGGER};
use crate::settings::FenceSettings;
use crate::settings::categories::{Categories, ambiguous};
use crate::settings::rules::{OrganizeRule, RuleContext, has_extension};
use crate::settings::store::BackupReason;
use crate::text::{self, fold};

/// 下载还没完成的临时文件。
const DOWNLOADING: &str = ".crdownload; .part; .partial; .tmp; .download; .opdownload";
/// 只自动整理这段时间内新建的，从别处移来的旧文件不归类。
const NEW: Duration = Duration::from_mins(10);
/// 隔这么久看一次内容还变不变。
const CHECK_EVERY: f64 = 4.0;
/// 看这么多次还在变就算了，约 2 分钟。
const MOST_CHECKS: u32 = 30;

/// 自动整理里等着内容稳定的一个新文件。
#[derive(Default)]
struct Pending {
	path: String,
	checks: u32,
	/// 上次看到的内容指纹。
	print: Option<String>,
	/// 刚下载完改的名，不看新建时间。
	downloaded: bool,
}

/// 要归入同一个分区的图标。
struct Batch {
	/// 按第几条规则，以及规则的名称，中途规则变了能看出来。
	rule: usize,
	name: String,
	keys: Vec<String>,
	/// 一键整理：出错时提示，没显示的标签会切过去。
	interactive: bool,
}

#[derive(Default)]
pub(super) struct Organizer {
	categories: Option<Categories>,
	pending: HashMap<String, Pending>,
	check_at: Option<f64>,
	/// 正在后台看新文件，等结果回来。
	checking: bool,
	batches: VecDeque<Batch>,
	next: f64,
}

impl Organizer {
	pub(super) fn busy(&self) -> bool {
		!self.batches.is_empty()
	}

	/// 没有等着看的新文件。
	pub(super) fn settled(&self) -> bool {
		self.pending.is_empty() && self.check_at.is_none()
	}
}

struct Context<'a> {
	targets: HashMap<&'a Path, &'a str>,
	categories: Option<&'a Categories>,
}

impl RuleContext for Context<'_> {
	fn target(&self, path: &Path) -> Option<String> {
		self.targets.get(path).map(|t| (*t).to_owned())
	}

	fn category(&self, name: &str) -> &[String] {
		self.categories.map_or(&[], |c| c.programs(name))
	}
}

/// 下载还没完成。
pub(super) fn downloading(path: &Path) -> bool {
	has_extension(DOWNLOADING, path)
}

/// `folder` 就是 `path`，或者在它里面。
fn holds(path: &Path, folder: &Path) -> bool {
	let (path, folder) = (fold(&path.to_string_lossy()), fold(&folder.to_string_lossy()));
	Path::new(&folder).starts_with(Path::new(&path))
}

/// 可以整理：不是隐藏的，不是下载中的，也不是 `kept` 里的文件夹或者它们的上级。
fn movable(fact: &Fact, kept: &[PathBuf]) -> bool {
	!fact.hidden && (fact.folder || !downloading(&fact.path)) && !kept.iter().any(|k| holds(&fact.path, k))
}

/// 每条规则分到哪些项目，按规则的先后，没分到的规则不出现。
fn sort_out(rules: &[OrganizeRule], facts: &[&Fact], context: &impl RuleContext) -> Vec<(usize, Vec<String>)> {
	let mut groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
	for fact in facts {
		if let Some(rule) = OrganizeRule::find(rules, &fact.path, fact.folder, context) {
			groups.entry(rule).or_default().push(fact.path.to_string_lossy().into_owned());
		}
	}
	groups.into_iter().collect()
}

impl App {
	/// 一键整理：先在后台查桌面上散放的都是什么，查完再问用户。
	pub(super) fn organize(&mut self) {
		let Some((desk, snapshot)) = self.desk.as_ref().and_then(|d| Some((d, d.snapshot.as_ref()?))) else {
			return;
		};
		let fenced = crate::desktop::members::fenced(&desk.settings.fences);
		let paths = snapshot.items.iter().filter(|e| e.file && !fenced.contains(&fold(&e.key))).map(|e| PathBuf::from(&e.key)).collect();
		if let Some(watcher) = &mut self.watcher {
			watcher.ask(Request::Survey { paths, purpose: Purpose::Tidy });
		}
	}

	/// 桌面上多了这些项目，开着自动整理时过几秒归类。`finished` 是同时有下载中的临时文件不见了。
	pub(super) fn arrived(&mut self, keys: Vec<String>, finished: bool) {
		if keys.is_empty() || !self.desk.as_ref().is_some_and(|d| d.settings.auto_organize) {
			return;
		}
		for path in keys {
			self.organizer.pending.insert(fold(&path), Pending { path, downloaded: finished, ..Default::default() });
		}
		self.organizer.check_at = Some(now() + CHECK_EVERY);
	}

	/// 后台查完了这些项目。
	pub(super) fn surveyed(&mut self, facts: &[Fact], purpose: Purpose) -> Result<()> {
		match purpose {
			Purpose::Tidy => self.confirm_tidy(facts),
			Purpose::New => self.sort_new(facts),
			Purpose::Rule(number) => self.confirm_rule(number, facts),
		}
	}

	/// 按规则分好，顺便读一遍快捷方式分类表。
	fn plan(&mut self, facts: &[&Fact], interactive: bool) -> Vec<Batch> {
		let Some(desk) = &mut self.desk else {
			return Vec::new();
		};
		let categories = self.organizer.categories.get_or_insert_with(|| desk.categories());
		if let Err(error) = categories.load(&desk.settings.rules) {
			categories.error = Some(text::reason(&error));
		}
		let targets = facts.iter().filter_map(|f| Some((f.path.as_path(), f.target.as_deref()?))).collect();
		let context = Context { targets, categories: Some(categories) };
		let groups = sort_out(&desk.settings.rules, facts, &context);
		groups.into_iter().map(|(rule, keys)| Batch { rule, name: desk.settings.rules[rule].name.clone(), keys, interactive }).collect()
	}

	/// 不能整理的文件夹：本程序自己的数据，和映射着的文件夹。
	fn kept_folders(&self) -> Vec<PathBuf> {
		let Some(desk) = &self.desk else {
			return Vec::new();
		};
		let portals = desk.settings.fences.iter().filter(|f| f.is_portal && !f.folder_path.is_empty()).map(|f| PathBuf::from(&f.folder_path));
		portals.chain([desk.store_folder().to_owned()]).collect()
	}

	/// 先说规则有没有问题，再问要不要开始。
	fn confirm_tidy(&mut self, facts: &[Fact]) -> Result<()> {
		let kept = self.kept_folders();
		let facts: Vec<&Fact> = facts.iter().filter(|f| movable(f, &kept)).collect();
		let plan = self.plan(&facts, true);
		let (Some(desk), Some(categories)) = (&self.desk, &self.organizer.categories) else {
			return Ok(());
		};
		let (rules, file) = (&desk.settings.rules, categories.file.display().to_string());
		// 放在「没有需要整理的」之前：桌面上暂时没东西整理，也要让用户知道规则有问题。
		let notice = if let Some(error) = categories.error.as_ref().filter(|_| rules.iter().any(|r| !r.shortcut_category.trim().is_empty())) {
			Some(text::tidy_up_table_unreadable(&file, error))
		} else {
			Some(categories.missing(rules)).filter(|m| !m.is_empty()).map(|missing| {
				log(format_args!("一键整理：规则用到的快捷方式类别在分类表里没有：{}", missing.join("、")));
				text::tidy_up_categories_missing(&file, &missing, &ambiguous(rules))
			})
		};
		let Some(notice) = notice else {
			return self.start_tidy(plan);
		};
		let question = Question::Message { title: text::tidy_up_title().to_owned(), text: notice, buttons: vec![text::tidy_up_anyway().to_owned(), text::cancel().to_owned()], probe: false };
		self.ask(question, move |app, answer| if answer == Answer::Button(0) { app.start_tidy(plan) } else { Ok(()) })
	}

	fn start_tidy(&mut self, plan: Vec<Batch>) -> Result<()> {
		let title = text::tidy_up_title();
		if plan.is_empty() {
			return self.tell(title, text::tidy_up_nothing().to_owned());
		}
		let groups: Vec<(&str, usize)> = plan.iter().map(|b| (b.name.as_str(), b.keys.len())).collect();
		let question = Question::Message { title: title.to_owned(), text: text::tidy_up_confirm(&groups), buttons: vec![text::tidy_up_start().to_owned(), text::cancel().to_owned()], probe: false };
		self.ask(question, move |app, answer| {
			let Some(desk) = app.desk.as_ref().filter(|_| answer == Answer::Button(0)) else {
				return Ok(());
			};
			let Err(error) = desk.back_up(BackupReason::Organize) else {
				app.organizer.batches.extend(plan);
				return Ok(());
			};
			// 整理随时可以拖回来，备份不了时让用户自己决定。
			let text = text::backup_failed_continue(&text::reason(&error));
			let question = Question::Message { title: title.to_owned(), text, buttons: vec![text::continue_without_backup().to_owned(), text::cancel().to_owned()], probe: false };
			app.ask(question, move |app, answer| {
				if answer == Answer::Button(0) {
					app.organizer.batches.extend(plan);
				}
				Ok(())
			})
		})
	}

	/// 自动整理：内容连着两次没变的归类，不见了的、有了归属的、不是新的不再管。
	fn sort_new(&mut self, facts: &[Fact]) -> Result<()> {
		self.organizer.checking = false;
		let kept = self.kept_folders();
		let Some(desk) = self.desk.as_ref().filter(|d| d.settings.auto_organize) else {
			self.organizer.pending.clear();
			return Ok(());
		};
		let (fenced, clock) = (crate::desktop::members::fenced(&desk.settings.fences), SystemTime::now());
		let mut ready = Vec::new();
		let there: HashMap<String, &Fact> = facts.iter().map(|f| (fold(&f.path.to_string_lossy()), f)).collect();
		self.organizer.pending.retain(|key, item| {
			let Some(fact) = there.get(key).filter(|f| !fenced.contains(key) && movable(f, &kept)) else {
				return false;
			};
			let fresh = fact.created.is_some_and(|t| clock.duration_since(t).unwrap_or_default() < NEW);
			if !fresh && !item.downloaded {
				return false;
			}
			// 不等文件解锁：只是归类，不碰文件。文档开着时一直独占，等下去会漏掉。
			if fact.print.is_some() && fact.print == item.print {
				ready.push(*fact);
				return false;
			}
			item.print.clone_from(&fact.print);
			item.checks += 1;
			item.checks < MOST_CHECKS
		});
		self.organizer.check_at = (!self.organizer.pending.is_empty()).then(|| now() + CHECK_EVERY);
		if !ready.is_empty() {
			log(format_args!("自动整理 {} 个新项目", ready.len()));
			let plan = self.plan(&ready, false);
			self.organizer.batches.extend(plan);
		}
		Ok(())
	}

	/// 到点看新文件，轮到时把一批图标归入分区。返回下次要看的时刻。
	pub(super) fn tend_tidy(&mut self) -> Result<Option<f64>> {
		let at = now();
		if self.organizer.check_at.is_some_and(|t| at >= t) && !self.organizer.checking {
			if self.field.is_some() {
				// 正在改名，等改完再看。
				self.organizer.check_at = Some(at + CHECK_EVERY);
			} else if let Some(watcher) = &mut self.watcher {
				let paths = self.organizer.pending.values().map(|p| PathBuf::from(&p.path)).collect();
				watcher.ask(Request::Survey { paths, purpose: Purpose::New });
				(self.organizer.check_at, self.organizer.checking) = (None, true);
			}
		}
		while self.organizer.busy() {
			if at < self.organizer.next {
				return Ok(self.organizer.check_at.into_iter().chain([self.organizer.next]).reduce(f64::min));
			}
			let batch = self.organizer.batches.pop_front().expect("刚看过");
			let interactive = batch.interactive;
			match self.file_away(batch) {
				Ok(true) => {}
				// 等同组的图标先落地。
				Ok(false) => break,
				Err(error) => {
					log(format_args!("整理出错：{error}"));
					self.organizer.batches.clear();
					if interactive {
						self.tell(text::tidy_up_title(), text::tidy_up_failed(&error.message()))?;
					}
				}
			}
		}
		Ok(self.organizer.check_at)
	}

	/// 规则对应的分区：先按记下的编号，再按同名的桌面分区，都没有就新建。
	fn rule_fence(&mut self, batch: &Batch) -> Result<Option<usize>> {
		let Some(desk) = &self.desk else {
			return Ok(None);
		};
		let Some(rule) = desk.settings.rules.get(batch.rule).filter(|r| r.name == batch.name) else {
			return Ok(None);
		};
		let fences = || desk.settings.fences.iter().filter(|f| !f.is_portal);
		let known = rule.fence_id.as_ref().and_then(|id| fences().find(|f| f.id == *id)).or_else(|| fences().find(|f| f.title == batch.name)).map(|f| f.id.clone());
		let number = known.and_then(|id| self.tabs().find(|t| t.group.id == id).map(|t| t.number));
		let number = match number {
			Some(number) => number,
			None => {
				let title = super::fences::unique_title(&desk.settings, &batch.name);
				self.create_fence(FenceSettings { title, ..Default::default() }, 0, None)?
			}
		};
		let id = self.tabs().find(|t| t.number == number).map(|t| t.group.id.clone());
		if let Some(desk) = &mut self.desk {
			desk.settings.rules[batch.rule].fence_id = id;
			desk.save_soon();
		}
		Ok(Some(number))
	}

	/// 把一批图标归入分区，排好起飞的先后。返回假时还没有做，等同组的图标先落地。
	fn file_away(&mut self, batch: Batch) -> Result<bool> {
		let Some(number) = self.rule_fence(&batch)? else {
			return Ok(true);
		};
		let at = now();
		if !self.can_fly() {
			self.assign(Some(number), &batch.keys, None);
			return Ok(true);
		}
		if let Some((screen, fence, tab)) = self.find_tab(number).filter(|&(s, f, t)| batch.interactive && self.screens[s].fences[f].active != t) {
			// 让用户看到图标飞进这个标签。飞向上一个标签的先落定，免得飞到一半被切走。
			let together: Vec<usize> = self.screens[screen].fences[fence].tabs.iter().map(|t| t.number).collect();
			if self.expecting(&together) {
				self.organizer.batches.push_front(batch);
				return Ok(false);
			}
			self.switch_tab(screen, fence, tab);
		}
		// 起点要在归入之前取，归入以后它们就不排在桌面上了。
		let mut keys = Vec::new();
		for key in batch.keys.iter().map(|k| fold(k)) {
			let Some((from, Some(place))) = self.loose_picture(&key) else {
				continue;
			};
			let Some(desk) = &mut self.desk else {
				break;
			};
			if let Some(&cell) = desk.cells.get(&key) {
				desk.departing.insert(key.clone(), cell);
				self.boarding.push_back(Boarding { at: at + keys.len() as f64 * STAGGER, key: key.clone(), number, from, place, size: from.width() });
				keys.push(key);
			}
		}
		self.boarding.make_contiguous().sort_by(|a, b| a.at.total_cmp(&b.at));
		if let Some(desk) = &mut self.desk {
			desk.away.extend(keys);
		}
		self.assign(Some(number), &batch.keys, None);
		self.organizer.next = at + GROUP_STAGGER;
		Ok(true)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn fact(path: &str) -> Fact {
		Fact { path: path.into(), folder: !path.contains('.'), hidden: false, created: None, print: None, target: None }
	}

	#[test]
	fn own_and_mapped_folders_stay() {
		let kept = [PathBuf::from(r"C:\桌面\资料\照片"), PathBuf::from(r"D:\数据")];
		let ok = |path: &str| movable(&fact(path), &kept);
		// 映射着的文件夹本身，和装着它的文件夹。
		assert_eq!([r"C:\桌面\资料", r"c:\桌面\资料\照片", r"C:\桌面\资料2", r"C:\桌面\文档.txt"].map(ok), [false, false, true, true]);
		assert!(!ok(r"C:\桌面\电影.mkv.crdownload"));
		assert!(!movable(&Fact { hidden: true, ..fact(r"C:\桌面\desktop.ini") }, &kept));
	}

	#[test]
	fn groups_follow_the_rules() {
		let rules = OrganizeRule::defaults([]);
		let facts = [r"C:\a.png", r"C:\b.docx", r"C:\资料", r"C:\c.jpg", r"C:\d.未知"].map(fact);
		let context = Context { targets: HashMap::new(), categories: None };
		let sorted = sort_out(&rules, &facts.iter().collect::<Vec<_>>(), &context);
		let names: Vec<(String, usize)> = sorted.iter().map(|(rule, keys)| (rules[*rule].name.clone(), keys.len())).collect();
		let expected = [text::rule_folders(), text::rule_documents(), text::rule_pictures(), text::rule_other()];
		assert_eq!(names.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), expected);
		assert_eq!(names[2].1, 2);
	}
}
