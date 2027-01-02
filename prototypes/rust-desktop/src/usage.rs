//! 打开记录，给速览里的搜索排先后：每打开一次加 1 分，每过 14 天减半，用得多、用得近的排在前面。
//!
//! 桌面图标的在 `usage.json`，从速览里搜到再打开的文件在 `file-search.json`，后者不存路径。格式都和 WPF 版一样。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::metrics::log;
use crate::text::fold;

/// 减到这么少就不再留着，打开过一次以后大约两个月。
const LEAST: f64 = 0.05;
const LIMIT: usize = 500;
const HALF_LIFE: f64 = 14.0 * 86_400.0;

/// 从 1970 年起的秒数。
pub fn now() -> f64 {
	SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// 过了一段时间以后还剩多少分。
pub fn faded(score: f64, updated: f64, now: f64) -> f64 {
	score * 0.5f64.powf((now - updated).max(0.0) / HALF_LIFE)
}

/// 1970 年 1 月 1 日起的第几天，换成年月日。
fn date(days: i64) -> (i64, i64, i64) {
	// 从 3 月起算一年，闰日就在最后。四百年一轮。
	let shifted = days + 719_468;
	let (era, day) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
	let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
	let rest = day - (365 * year + year / 4 - year / 100);
	let month = (5 * rest + 2) / 153;
	let month_day = rest - (153 * month + 2) / 5 + 1;
	let month = if month < 10 { month + 3 } else { month - 9 };
	(year + era * 400 + i64::from(month <= 2), month, month_day)
}

fn days(year: i64, month: i64, day: i64) -> i64 {
	let year = year - i64::from(month <= 2);
	let (era, year) = (year.div_euclid(400), year.rem_euclid(400));
	let rest = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
	era * 146_097 + year * 365 + year / 4 - year / 100 + rest - 719_468
}

/// 和 .NET 写的 UTC 时间一样。
pub fn write_time(at: f64) -> String {
	let millis = (at * 1000.0).round() as i64;
	let (seconds, millis) = (millis.div_euclid(1000), millis.rem_euclid(1000));
	let ((year, month, day), rest) = (date(seconds.div_euclid(86_400)), seconds.rem_euclid(86_400));
	format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

pub fn read_time(text: &str) -> Option<f64> {
	let (day, time) = text.strip_suffix('Z')?.split_once('T')?;
	let mut day = day.splitn(3, '-').map(str::parse::<i64>);
	let mut time = time.splitn(3, ':');
	let (year, month, date) = (day.next()?.ok()?, day.next()?.ok()?, day.next()?.ok()?);
	let (hour, minute, second) = (time.next()?.parse::<f64>().ok()?, time.next()?.parse::<f64>().ok()?, time.next()?.parse::<f64>().ok()?);
	((1..=12).contains(&month) && (1..=31).contains(&date)).then(|| days(year, month, date) as f64 * 86_400.0 + hour * 3600.0 + minute * 60.0 + second)
}

/// 先写临时文件再换上，写到一半退出不会丢掉原来的。不等它刷进磁盘，只用来存丢了也不要紧的，要紧的用 [`crate::replace::write`]。
pub fn replace(path: &Path, text: &str) -> std::io::Result<()> {
	if let Some(folder) = path.parent() {
		std::fs::create_dir_all(folder)?;
	}
	let temporary = PathBuf::from(format!("{}.tmp", path.display()));
	std::fs::write(&temporary, text)?;
	crate::replace::over(&temporary, path, None)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Stored {
	score: f64,
	updated: String,
}

struct Record {
	key: String,
	score: f64,
	updated: f64,
}

/// 桌面图标的打开记录。键是完整路径，系统图标是 `::{CLSID}`，不分大小写。
pub struct Usage {
	path: PathBuf,
	records: HashMap<String, Record>,
}

impl Usage {
	/// 读不出来就从头记起，只影响搜索的先后。
	pub fn load(folder: &Path) -> Self {
		let path = folder.join("usage.json");
		let stored: HashMap<String, Stored> = match std::fs::read_to_string(&path) {
			Ok(text) => serde_json::from_str(text.trim_start_matches('\u{FEFF}')).unwrap_or_else(|error| {
				log(format_args!("读取图标打开记录失败，从头记起：{error}"));
				HashMap::new()
			}),
			Err(_) => HashMap::new(),
		};
		let records = stored.into_iter().filter_map(|(key, s)| Some((fold(&key), Record { key, score: s.score, updated: read_time(&s.updated)? }))).collect();
		Self { path, records }
	}

	pub fn score(&self, key: &str) -> f64 {
		self.records.get(&fold(key)).map_or(0.0, |r| faded(r.score, r.updated, now()))
	}

	/// 打开了一次。
	pub fn add(&mut self, key: &str) {
		self.add_at(key, now());
		self.save();
	}

	fn add_at(&mut self, key: &str, at: f64) {
		let record = self.records.entry(fold(key)).or_insert_with(|| Record { key: key.to_owned(), score: 0.0, updated: at });
		(record.score, record.updated) = (faded(record.score, record.updated, at) + 1.0, at);
		self.trim(at);
	}

	/// 改了名，记录跟着走。同一次改名可能通知好几回，没有旧的就什么也不做。
	pub fn rename(&mut self, old: &str, new: &str) {
		if let Some(record) = self.records.remove(&fold(old)) {
			self.records.insert(fold(new), Record { key: new.to_owned(), ..record });
			self.save();
		}
	}

	fn trim(&mut self, at: f64) {
		self.records.retain(|_, r| faded(r.score, r.updated, at) >= LEAST);
		if self.records.len() > LIMIT {
			let mut scores: Vec<f64> = self.records.values().map(|r| faded(r.score, r.updated, at)).collect();
			scores.sort_by(|a, b| b.total_cmp(a));
			let least = scores[LIMIT - 1];
			self.records.retain(|_, r| faded(r.score, r.updated, at) >= least);
		}
	}

	fn save(&self) {
		let stored: std::collections::BTreeMap<&str, Stored> = self.records.values().map(|r| (r.key.as_str(), Stored { score: r.score, updated: write_time(r.updated) })).collect();
		let written = serde_json::to_string_pretty(&stored).map_err(std::io::Error::other).and_then(|text| replace(&self.path, &text));
		if let Err(error) = written {
			log(format_args!("保存图标打开记录失败：{error}"));
		}
	}
}

/// 搜到的文件的打开记录。只存每个路径加了密钥的摘要，每个数据目录的密钥不同。
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Secret {
	key: String,
	items: HashMap<String, Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Value {
	value: f64,
	updated: String,
}

/// `digest` 是带密钥的摘要，`fresh` 是生成新密钥。
pub struct FileUsage {
	path: PathBuf,
	key: Vec<u8>,
	items: HashMap<String, (f64, f64)>,
	digest: fn(&[u8], &[u8]) -> Option<[u8; 32]>,
}

impl FileUsage {
	pub fn load(folder: &Path, digest: fn(&[u8], &[u8]) -> Option<[u8; 32]>, fresh: impl Fn() -> [u8; 32]) -> Self {
		let path = folder.join("file-search.json");
		let read = || {
			let text = std::fs::read_to_string(&path).ok().filter(|t| t.len() <= 262_144)?;
			let secret: Secret = serde_json::from_str(&text).ok()?;
			let key = decode(&secret.key).filter(|k| k.len() == 32)?;
			let items = secret.items.into_iter().map(|(id, v)| Some((id, (v.value, read_time(&v.updated)?)))).collect::<Option<HashMap<_, _>>>()?;
			(items.len() <= LIMIT && items.iter().all(|(id, v)| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) && v.0 >= 0.0)).then_some((key, items))
		};
		let (key, items) = read().unwrap_or_else(|| (fresh().to_vec(), HashMap::new()));
		Self { path, key, items, digest }
	}

	fn id(&self, path: &str) -> Option<String> {
		(self.digest)(&self.key, fold(path).as_bytes()).map(|d| d.iter().map(|b| format!("{b:02X}")).collect())
	}

	pub fn score(&self, path: &str) -> f64 {
		// 没有记录时不用算摘要。
		if self.items.is_empty() {
			return 0.0;
		}
		self.id(path).and_then(|id| self.items.get(&id)).map_or(0.0, |&(score, updated)| faded(score, updated, now()))
	}

	pub fn add(&mut self, path: &str) {
		let (Some(id), at) = (self.id(path), now()) else {
			return;
		};
		let score = self.items.get(&id).map_or(0.0, |&(score, updated)| faded(score, updated, at)) + 1.0;
		self.items.insert(id, (score, at));
		self.items.retain(|_, v| faded(v.0, v.1, at) >= LEAST);
		if self.items.len() > LIMIT {
			let mut kept: Vec<_> = self.items.drain().collect();
			kept.sort_by(|a, b| faded(b.1.0, b.1.1, at).total_cmp(&faded(a.1.0, a.1.1, at)));
			kept.truncate(LIMIT);
			self.items = kept.into_iter().collect();
		}
		let secret = Secret { key: encode(&self.key), items: self.items.iter().map(|(id, v)| (id.clone(), Value { value: v.0, updated: write_time(v.1) })).collect() };
		let written = serde_json::to_string(&secret).map_err(std::io::Error::other).and_then(|text| replace(&self.path, &text));
		if let Err(error) = written {
			log(format_args!("保存速览文件的使用记录失败：{error}"));
		}
	}
}

/// 清掉搜到的文件的打开记录。
pub fn clear_files(folder: &Path) -> bool {
	["file-search.json", "file-search.json.tmp"].iter().all(|name| match std::fs::remove_file(folder.join(name)) {
		Ok(()) => true,
		Err(error) => error.kind() == std::io::ErrorKind::NotFound,
	})
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(bytes: &[u8]) -> String {
	bytes
		.chunks(3)
		.flat_map(|c| {
			let value = c.iter().chain([&0; 2]).take(3).fold(0usize, |v, &b| v << 8 | usize::from(b));
			(0..4).map(move |i| if i <= c.len() { LETTERS[value >> (18 - 6 * i) & 63] as char } else { '=' })
		})
		.collect()
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
	let text = text.trim_end_matches('=');
	let mut out = Vec::new();
	for chunk in text.as_bytes().chunks(4) {
		let mut value = 0;
		for b in chunk {
			value = value << 6 | LETTERS.iter().position(|l| l == b)?;
		}
		value <<= 6 * (4 - chunk.len());
		out.extend(value.to_be_bytes()[5..].iter().take(chunk.len() - 1));
	}
	Some(out)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn folder(name: &str) -> PathBuf {
		let folder = std::env::temp_dir().join(format!("partita-{name}-{}", std::process::id()));
		std::fs::create_dir_all(&folder).unwrap();
		folder
	}

	#[test]
	fn times_match_dotnet() {
		assert_eq!(write_time(0.0), "1970-01-01T00:00:00.000Z");
		assert_eq!(write_time(1_798_472_499.125), "2026-12-28T15:41:39.125Z");
		assert_eq!(read_time("2026-12-28T15:41:39.1250000Z"), Some(1_798_472_499.125));
		assert_eq!(read_time("2026-12-28T15:41:39Z"), Some(1_798_472_499.0));
		for day in [951_782_400.0, 951_868_800.0, 4_107_542_400.0, -86_400.0] {
			assert_eq!(read_time(&write_time(day)), Some(day));
		}
		assert_eq!((read_time("2026-13-01T00:00:00Z"), read_time("昨天")), (None, None));
	}

	#[test]
	fn scores_halve_every_two_weeks() {
		let folder = folder("usage");
		let mut usage = Usage::load(&folder);
		let start = now();
		usage.add_at(r"C:\桌面\甲.txt", start - HALF_LIFE);
		usage.add_at(r"c:\桌面\甲.TXT", start);
		assert!((usage.score(r"C:\桌面\甲.txt") - 1.5).abs() < 1e-3);
		assert_eq!(usage.score("没有"), 0.0);
		// 很久没用的不再留着。
		usage.add_at("旧的", start - 5.0 * HALF_LIFE);
		usage.add_at("新的", start);
		assert_eq!(usage.records.len(), 2);
		usage.rename(r"C:\桌面\甲.txt", r"C:\桌面\乙.txt");
		let again = Usage::load(&folder);
		assert!(again.score(r"C:\桌面\乙.txt") > 1.4 && again.score(r"C:\桌面\甲.txt") == 0.0);
		std::fs::remove_dir_all(folder).unwrap();
	}

	#[test]
	fn reads_what_the_old_version_wrote() {
		let folder = folder("usage-old");
		std::fs::write(folder.join("usage.json"), "{\r\n  \"::{645FF040-5081-101B-9F08-00AA002F954E}\": {\r\n    \"Score\": 3.5,\r\n    \"Updated\": \"2999-01-01T00:00:00.1234567Z\"\r\n  }\r\n}").unwrap();
		assert_eq!(Usage::load(&folder).score("::{645ff040-5081-101b-9f08-00aa002f954e}"), 3.5);
		std::fs::remove_dir_all(folder).unwrap();
	}

	#[test]
	fn file_records_hide_the_path() {
		let folder = folder("usage-files");
		// 测试不需要真的摘要，换成看得出输入的假的。
		let digest: fn(&[u8], &[u8]) -> Option<[u8; 32]> = |key, text| {
			let mut out = [key[0]; 32];
			text.iter().enumerate().for_each(|(i, b)| out[i % 32] = out[i % 32].wrapping_mul(31).wrapping_add(*b));
			Some(out)
		};
		let mut usage = FileUsage::load(&folder, digest, || [7; 32]);
		usage.add(r"C:\资料\甲.txt");
		usage.add(r"c:\资料\甲.txt");
		let text = std::fs::read_to_string(folder.join("file-search.json")).unwrap();
		assert!(!text.contains("资料") && text.contains(r#""Key":"BwcH"#), "{text}");
		let again = FileUsage::load(&folder, digest, || [9; 32]);
		assert!((again.score(r"C:\资料\甲.txt") - 2.0).abs() < 1e-3 && again.score("别的") == 0.0);
		assert!(clear_files(&folder) && clear_files(&folder));
		assert_eq!(FileUsage::load(&folder, digest, || [9; 32]).score(r"C:\资料\甲.txt"), 0.0);
		std::fs::remove_dir_all(folder).unwrap();
	}

	#[test]
	fn base64_round_trips() {
		assert_eq!(encode(b"Partita"), "UGFydGl0YQ==");
		for length in 0..9u8 {
			let bytes: Vec<u8> = (0..length).map(|b| b.wrapping_mul(97)).collect();
			assert_eq!(decode(&encode(&bytes)).unwrap(), bytes);
		}
		assert_eq!(decode("不是"), None);
	}
}
