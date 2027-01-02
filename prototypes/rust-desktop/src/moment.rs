//! 日期和时间：和本地时间互相换算，读写配置里 .NET 写的那种写法。

use std::time::SystemTime;

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

/// 1970 年到 1601 年差多少个 100 纳秒。
const EPOCH: i64 = 116_444_736_000_000_000;

const SECOND: i64 = 10_000_000;

/// 一个时刻，1601 年起的 100 纳秒数，和文件系统的一样。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(i64);

/// 本地的日期和时间。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
	pub year: u16,
	pub month: u16,
	pub day: u16,
	pub hour: u16,
	pub minute: u16,
}

impl From<SystemTime> for Moment {
	fn from(time: SystemTime) -> Self {
		Self(EPOCH + time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as i64))
	}
}

fn split(ticks: i64) -> FILETIME {
	FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
}

fn ticks(time: &SYSTEMTIME) -> Option<i64> {
	let mut file = FILETIME::default();
	unsafe { SystemTimeToFileTime(time, &mut file) }.ok()?;
	Some(i64::from(file.dwHighDateTime) << 32 | i64::from(file.dwLowDateTime))
}

impl Moment {
	pub fn now() -> Self {
		SystemTime::now().into()
	}

	#[cfg(test)]
	pub fn from_unix(seconds: i64) -> Self {
		Self(EPOCH.saturating_add(seconds.saturating_mul(SECOND)))
	}

	/// 比 `earlier` 晚多少秒。
	pub fn since(self, earlier: Self) -> i64 {
		(self.0 - earlier.0) / SECOND
	}

	fn wall(self) -> Option<SYSTEMTIME> {
		let (mut universal, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
		unsafe { FileTimeToSystemTime(&split(self.0), &mut universal).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &universal, &mut local)) }.ok()?;
		Some(local)
	}

	pub fn local(self) -> Option<Local> {
		self.wall().map(|t| Local { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute })
	}

	/// 写成「2026-12-29T03:12:45.1234567+08:00」，.NET 和 [`Self::parse`] 都认得。
	pub fn stamp(self) -> Option<String> {
		let t = self.wall()?;
		// 换算时毫秒以下的丢了，两边都去掉再比。
		let offset = (ticks(&t)? - self.0).div_euclid(SECOND * 60) + i64::from((ticks(&t)? - self.0).rem_euclid(SECOND * 60) > SECOND * 30);
		let sign = if offset < 0 { '-' } else { '+' };
		let (date, time) = (format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond));
		Some(format!("{date}T{time}.{:07}{sign}{:02}:{:02}", self.0.rem_euclid(SECOND), offset.abs() / 60, offset.abs() % 60))
	}

	/// 没有写时区的当作本地时间，`Z` 是世界时。
	pub fn parse(text: &str) -> Option<Self> {
		let (date, time) = text.trim().split_once('T')?;
		let date: Vec<u16> = date.split('-').map(|part| part.parse().ok()).collect::<Option<_>>()?;
		let (time, zone) = time.find(['Z', '+', '-']).map_or((time, ""), |at| time.split_at(at));
		let (whole, part) = time.split_once('.').unwrap_or((time, ""));
		let whole: Vec<u16> = whole.split(':').map(|part| part.parse().ok()).collect::<Option<_>>()?;
		let (&[year, month, day], &[hour, minute, second]) = (date.as_slice(), whole.as_slice()) else {
			return None;
		};
		let part: i64 = if part.is_empty() { 0 } else { format!("{part:0<7}").get(..7)?.parse().ok()? };
		let written = SYSTEMTIME { wYear: year, wMonth: month, wDay: day, wHour: hour, wMinute: minute, wSecond: second, ..Default::default() };
		let at = match zone {
			"" => {
				let mut universal = SYSTEMTIME::default();
				unsafe { TzSpecificLocalTimeToSystemTime(None, &written, &mut universal) }.ok()?;
				ticks(&universal)?
			}
			"Z" => ticks(&written)?,
			_ => {
				let (hours, minutes) = zone[1..].split_once(':')?;
				let offset = (hours.parse::<i64>().ok()? * 60 + minutes.parse::<i64>().ok()?) * 60 * SECOND;
				ticks(&written)? - if zone.starts_with('-') { -offset } else { offset }
			}
		};
		Some(Self(at + part))
	}
}

impl Local {
	/// 「03:04」。
	pub fn clock(&self) -> String {
		format!("{:02}:{:02}", self.hour, self.minute)
	}

	/// 第几天，只用来算差几天。
	pub fn day_number(&self) -> i64 {
		// 把一二月算到上一年，闰日就在一年的最后。
		let (year, month) = if self.month > 2 { (i64::from(self.year), i64::from(self.month) - 3) } else { (i64::from(self.year) - 1, i64::from(self.month) + 9) };
		year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + (month * 153 + 2) / 5 + i64::from(self.day)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn dotnet_times_are_read() {
		let at = Moment::from_unix(1_766_966_400);
		assert_eq!(Moment::parse("2025-12-29T00:00:00Z"), Some(at));
		assert_eq!(Moment::parse("2025-12-29T08:00:00+08:00"), Some(at));
		assert_eq!(Moment::parse("2025-12-28T19:30:00-04:30"), Some(at));
		assert_eq!(Moment::parse("2025-12-29T00:00:00.5Z"), Some(Moment(at.0 + SECOND / 2)));
		assert_eq!(Moment::parse("2025-12-29T08:00:00.1234567+08:00"), Some(Moment(at.0 + 1_234_567)));
		assert_eq!(Moment::parse("2025-13-29T08:00:00"), None);
		assert_eq!(Moment::parse("昨天"), None);
		assert_eq!(Moment::parse(""), None);
	}

	#[test]
	fn a_moment_survives_being_written() {
		for at in [Moment::now(), Moment::from_unix(0), Moment(Moment::from_unix(1_766_966_400).0 + 1)] {
			assert_eq!(Moment::parse(&at.stamp().unwrap()), Some(at));
			let local = at.stamp().unwrap();
			// 去掉时区就按本地的读，结果一样。
			assert_eq!(Moment::parse(&local[..27]), Some(at));
		}
	}

	#[test]
	fn days_are_counted_across_months() {
		let on = |year, month, day| Local { year, month, day, hour: 0, minute: 0 }.day_number();
		assert_eq!(on(2024, 3, 1) - on(2024, 2, 28), 2);
		assert_eq!(on(2026, 1, 1) - on(2025, 12, 31), 1);
		assert_eq!(on(2100, 3, 1) - on(2100, 2, 28), 1);
		assert_eq!(on(2026, 12, 29) - on(2025, 12, 29), 365);
	}
}
