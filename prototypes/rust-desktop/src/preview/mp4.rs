//! MP4 里系统不认的声音标记。
//!
//! 未压缩的声音有两套写法。ISO 23003-5 用 `ipcm`（整数）和 `fpcm`（浮点），新的剪辑工具和 ffmpeg 都这么写，
//! Media Foundation 不认，整个文件都不放。QuickTime 的老写法它认得，数据是一样的，只要换掉标记那几个字节。

use std::io::{Read, Seek, SeekFrom};

use serde::{Deserialize, Serialize};

/// 索引超过这么大就不看了，几个小时的视频也只有几 MB。
const LARGEST: u64 = 32 << 20;

/// 最外层最多看这么多块。分段写的文件每一两秒就有两块。
const MOST: usize = 10_000;

/// 放这个文件时要照顾的地方。原文件不改，只在读出来以后换。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mend {
	/// 从文件的第几个字节起换成什么。
	pub patches: Vec<(u64, Vec<u8>)>,
	/// 声音换了标记也放不了，已经整个藏掉，只放画面。
	pub mute: bool,
}

/// 一块数据：类型、内容从哪里开始、到哪里结束。
type Part<'a> = (&'a [u8], usize, usize);

fn number(bytes: &[u8], at: usize) -> Option<u32> {
	Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// `from` 到 `to` 里的一块一块。大小写得不对就到此为止。
fn parts(bytes: &[u8], from: usize, to: usize) -> impl Iterator<Item = Part<'_>> {
	let mut at = from;
	std::iter::from_fn(move || {
		let (size, kind) = (number(bytes, at)? as usize, bytes.get(at + 4..at + 8)?);
		let (start, size) = match size {
			0 => (at + 8, to - at),
			1 => (at + 16, usize::try_from(u64::from_be_bytes(bytes.get(at + 8..at + 16)?.try_into().ok()?)).ok()?),
			size => (at + 8, size),
		};
		let end = at.checked_add(size).filter(|&end| end >= start && end <= to)?;
		at = end;
		Some((kind, start, end))
	})
}

/// 顺着 `path` 一层层往里找，每层取第一块。
fn dig(bytes: &[u8], (from, to): (usize, usize), path: &[&[u8; 4]]) -> Option<(usize, usize)> {
	path.iter().try_fold((from, to), |(from, to), name| parts(bytes, from, to).find(|p| p.0 == *name).map(|p| (p.1, p.2)))
}

/// 未压缩的声音换成哪个标记系统就认得。都是逐个试出来的，声音的波形也核对过。
fn known(float: bool, little: bool, bits: u8) -> Option<&'static [u8; 4]> {
	match (float, little, bits) {
		(false, true, 16 | 24 | 32) => Some(b"sowt"),
		(false, false, 16) => Some(b"twos"),
		(false, false, 24) => Some(b"in24"),
		(false, false, 32) => Some(b"in32"),
		(true, false, 32) => Some(b"fl32"),
		// 老写法里的浮点数只有高位在前的。
		_ => None,
	}
}

/// `moov` 是整块索引的内容，在文件里从 `base` 开始。
fn mend(moov: &[u8], base: u64) -> Mend {
	let mut mend = Mend::default();
	let mut silent = Vec::new();
	let mut pictures = 0;
	for (_, start, end) in parts(moov, 0, moov.len()).filter(|p| p.0 == b"trak") {
		let Some(media) = dig(moov, (start, end), &[b"mdia"]) else {
			continue;
		};
		let kind = dig(moov, media, &[b"hdlr"]).and_then(|(at, _)| moov.get(at + 8..at + 12));
		let Some((table, close)) = dig(moov, media, &[b"minf", b"stbl", b"stsd"]) else {
			continue;
		};
		// 前面是版本和条数。
		for (code, at, end) in parts(moov, table + 8, close) {
			pictures += u32::from(kind == Some(b"vide"));
			if kind != Some(b"soun") || !matches!(code, b"ipcm" | b"fpcm") {
				continue;
			}
			// 版本 4 字节，然后是字节次序和位数。
			let shape = dig(moov, (at + 28, end), &[b"pcmC"]).and_then(|(at, _)| Some((moov.get(at + 4)? & 1 == 1, *moov.get(at + 5)?)));
			match shape.and_then(|(little, bits)| Some((known(code == b"fpcm", little, bits)?, bits))) {
				Some((code, bits)) => {
					mend.patches.push((base + at as u64 - 4, code.to_vec()));
					// 这里规定写 16，老写法要写真的位数。
					mend.patches.push((base + at as u64 + 18, u16::from(bits).to_be_bytes().to_vec()));
				}
				None => silent.push((base + start as u64 - 4, b"free".to_vec())),
			}
		}
	}
	// 只有声音的文件藏掉以后什么都没有了，不如让它照实说放不了。
	if pictures > 0 && !silent.is_empty() {
		mend.mute = true;
		mend.patches.extend(silent);
	}
	mend
}

/// 找到索引，看看有没有要换的。看不懂就当作没有，交给系统去认。
pub fn read(file: &mut (impl Read + Seek), length: u64) -> Mend {
	let mut at = 0;
	for _ in 0..MOST {
		let mut head = [0; 16];
		if length - at < 16 || file.seek(SeekFrom::Start(at)).and_then(|_| file.read_exact(&mut head)).is_err() {
			break;
		}
		let (start, size) = match number(&head, 0).unwrap_or_default() {
			0 => (8, length - at),
			1 => (16, u64::from_be_bytes(head[8..].try_into().expect("正好 8 个字节"))),
			size => (8, u64::from(size)),
		};
		let Some(end) = at.checked_add(size).filter(|&end| size >= start && end <= length) else {
			break;
		};
		if &head[4..8] == b"moov" {
			if size > LARGEST {
				break;
			}
			let mut moov = vec![0; (size - start) as usize];
			let read = file.seek(SeekFrom::Start(at + start)).and_then(|_| file.read_exact(&mut moov));
			return read.map(|()| mend(&moov, at + start)).unwrap_or_default();
		}
		at = end;
	}
	Mend::default()
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::io::Cursor;

	fn part(kind: &[u8; 4], content: &[&[u8]]) -> Vec<u8> {
		let content = content.concat();
		[&(content.len() as u32 + 8).to_be_bytes(), kind.as_slice(), &content].concat()
	}

	fn track(kind: &[u8; 4], entry: Vec<u8>) -> Vec<u8> {
		let handler = part(b"hdlr", &[&[0; 8], kind, &[0; 12]]);
		let table = part(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &entry]);
		part(b"trak", &[&part(b"tkhd", &[&[0; 84]]), &part(b"mdia", &[&handler, &part(b"minf", &[&part(b"stbl", &[&table])])])])
	}

	fn video() -> Vec<u8> {
		track(b"vide", part(b"hvc1", &[&[0; 78]]))
	}

	/// 照规定，位数那一格总是写 16。
	fn sound(code: &[u8; 4], little: bool, bits: u8) -> Vec<u8> {
		let shape = part(b"pcmC", &[&[0, 0, 0, 0, u8::from(little), bits]]);
		track(b"soun", part(code, &[&[0, 0, 0, 0, 0, 0, 0, 1], &[0; 8], &[0, 2, 0, 16], &[0; 8], &part(b"chnl", &[&[0; 14]]), &shape]))
	}

	/// 媒体数据里也有这几个字，不能换到那里去。
	fn file(tracks: &[Vec<u8>], first: bool) -> Vec<u8> {
		let data = part(b"mdat", &[b"\0\0\0\x5Cipcm trak pcmC"]);
		let index = part(b"moov", &[&part(b"mvhd", &[&[0; 100]]), &tracks.concat()]);
		let (a, b) = if first { (index, data) } else { (data, index) };
		[part(b"ftyp", &[b"isom\0\0\x02\0"]), a, b].concat()
	}

	fn look(bytes: &[u8]) -> Mend {
		read(&mut Cursor::new(bytes), bytes.len() as u64)
	}

	fn mended(mut bytes: Vec<u8>) -> Vec<u8> {
		for (at, patch) in look(&bytes).patches {
			bytes[at as usize..at as usize + patch.len()].copy_from_slice(&patch);
		}
		bytes
	}

	fn find(bytes: &[u8], word: &[u8]) -> Vec<usize> {
		bytes.windows(word.len()).enumerate().filter(|w| w.1 == word).map(|w| w.0).collect()
	}

	#[test]
	fn each_plain_sound_gets_the_name_windows_knows() {
		for (code, little, bits, wanted) in [(b"ipcm", true, 16, b"sowt"), (b"ipcm", true, 24, b"sowt"), (b"ipcm", false, 16, b"twos"), (b"ipcm", false, 24, b"in24"), (b"ipcm", false, 32, b"in32"), (b"fpcm", false, 32, b"fl32")] {
			for first in [true, false] {
				let before = file(&[video(), sound(code, little, bits)], first);
				let after = mended(before.clone());
				assert_eq!(before.len(), after.len());
				let at = find(&after, wanted);
				assert_eq!(at.len(), 1, "{wanted:?}");
				assert_eq!(after[at[0] + 22..at[0] + 24], [0, bits]);
				// 只动了标记和位数，数据里的字没有动。
				assert!(before.iter().zip(&after).filter(|(a, b)| a != b).count() <= 5);
				assert_eq!(find(&after, b"ipcm trak pcmC"), find(&before, b"ipcm trak pcmC"));
				assert!(!look(&before).mute);
			}
		}
	}

	#[test]
	fn a_sound_windows_cannot_play_is_hidden_only_when_there_is_a_picture() {
		let both = file(&[video(), sound(b"fpcm", true, 32)], false);
		assert!(look(&both).mute);
		let after = mended(both.clone());
		assert_eq!((find(&after, b"free").len(), find(&after, b"trak").len()), (1, find(&both, b"trak").len() - 1));
		assert_eq!(look(&file(&[sound(b"fpcm", true, 32)], false)), Mend::default());
	}

	#[test]
	fn other_and_broken_files_are_left_alone() {
		let plain = file(&[video(), track(b"soun", part(b"mp4a", &[&[0; 28]]))], true);
		assert_eq!(look(&plain), Mend::default());
		// 缺了一截、大小写得不对，都不能出错。
		let whole = file(&[video(), sound(b"ipcm", true, 16)], true);
		for cut in 0..whole.len() {
			look(&whole[..cut]);
			let mut wrong = whole.clone();
			wrong[cut] = 0xFF;
			look(&wrong);
			wrong[cut] = 0;
			look(&wrong);
		}
	}
}
