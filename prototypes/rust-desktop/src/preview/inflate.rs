//! 解开 Deflate 压缩的数据，ZIP 和 GZip 都用它。只解到要的长度为止，压缩包里写的长度不可信。

/// 解压出错：数据坏了，或者比预算长。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
	Broken,
	/// 解出来的超过了给的上限，已经解开的还在。
	TooLong,
}

struct Bits<'a> {
	data: &'a [u8],
	at: usize,
	held: u64,
	count: u32,
}

impl Bits<'_> {
	/// 至少攒够 `count` 位。到头以后补零，真的用到了才算坏。
	fn fill(&mut self, count: u32) {
		while self.count < count {
			let byte = self.data.get(self.at).copied().unwrap_or(0);
			self.held |= u64::from(byte) << self.count;
			self.at += 1;
			self.count += 8;
		}
	}

	fn drop(&mut self, count: u32) -> Result<(), Fault> {
		self.held >>= count;
		self.count -= count;
		// 补的零已经用掉了。
		if self.at - (self.count / 8) as usize > self.data.len() { Err(Fault::Broken) } else { Ok(()) }
	}

	fn take(&mut self, count: u32) -> Result<u32, Fault> {
		self.fill(count);
		let value = (self.held & ((1 << count) - 1)) as u32;
		self.drop(count).map(|()| value)
	}

	/// 跳到下一个整字节。
	fn align(&mut self) -> Result<(), Fault> {
		self.drop(self.count % 8)
	}
}

/// 一张哈夫曼表：每种长度有几个编码，和按编码次序排的符号。
struct Table {
	counts: [u16; 16],
	symbols: Vec<u16>,
	/// 前九位直接查到的符号和长度，长度为零的是编码更长。
	quick: Vec<(u16, u8)>,
}

const QUICK: u32 = 9;

impl Table {
	fn new(lengths: &[u8]) -> Result<Self, Fault> {
		let mut counts = [0u16; 16];
		for &length in lengths {
			counts[usize::from(length)] += 1;
		}
		counts[0] = 0;
		// 编码不能比位数能表示的还多。
		let mut left = 1i32;
		for &count in &counts[1..] {
			left = left * 2 - i32::from(count);
			if left < 0 {
				return Err(Fault::Broken);
			}
		}
		let mut starts = [0u16; 16];
		for i in 1..16 {
			starts[i] = starts[i - 1] + counts[i - 1];
		}
		let mut symbols = vec![0; lengths.iter().filter(|&&l| l > 0).count()];
		let mut codes = [0u32; 16];
		for i in 1..16 {
			codes[i] = (codes[i - 1] + u32::from(counts[i - 1])) << 1;
		}
		let mut quick = vec![(0, 0); 1 << QUICK];
		for (symbol, &length) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
			let slot = usize::from(length);
			symbols[usize::from(starts[slot])] = symbol as u16;
			starts[slot] += 1;
			let code = codes[slot];
			codes[slot] += 1;
			if u32::from(length) <= QUICK {
				let turned = code.reverse_bits() >> (32 - u32::from(length));
				(turned..1 << QUICK).step_by(1 << length).for_each(|i| quick[i as usize] = (symbol as u16, length));
			}
		}
		Ok(Self { counts, symbols, quick })
	}

	fn read(&self, bits: &mut Bits) -> Result<u16, Fault> {
		bits.fill(15);
		let (symbol, length) = self.quick[(bits.held & ((1 << QUICK) - 1)) as usize];
		if length > 0 {
			return bits.drop(u32::from(length)).map(|()| symbol);
		}
		let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
		for length in 1..16 {
			code |= (bits.held >> (length - 1) & 1) as i32;
			let count = i32::from(self.counts[length]);
			if code - count < first {
				bits.drop(length as u32)?;
				return self.symbols.get((index + code - first) as usize).copied().ok_or(Fault::Broken);
			}
			index += count;
			first = (first + count) << 1;
			code <<= 1;
		}
		Err(Fault::Broken)
	}
}

const LENGTHS: [(u16, u8); 29] = [
	(3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2),
	(31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4), (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0),
];
const DISTANCES: [(u16, u8); 30] = [
	(1, 0), (2, 0), (3, 0), (4, 0), (5, 1), (7, 1), (9, 2), (13, 2), (17, 3), (25, 3), (33, 4), (49, 4), (65, 5), (97, 5), (129, 6),
	(193, 6), (257, 7), (385, 7), (513, 8), (769, 8), (1025, 9), (1537, 9), (2049, 10), (3073, 10), (4097, 11), (6145, 11), (8193, 12), (12289, 12), (16385, 13), (24577, 13),
];
/// 编码长度的编码在数据里按这个次序排。
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

fn fixed() -> Result<(Table, Table), Fault> {
	let mut lengths = [8u8; 288];
	lengths[144..256].fill(9);
	lengths[256..280].fill(7);
	Ok((Table::new(&lengths)?, Table::new(&[5; 30])?))
}

fn dynamic(bits: &mut Bits) -> Result<(Table, Table), Fault> {
	let (literals, distances, codes) = (bits.take(5)? as usize + 257, bits.take(5)? as usize + 1, bits.take(4)? as usize + 4);
	let mut lengths = [0u8; 19];
	for &place in &ORDER[..codes] {
		lengths[place] = bits.take(3)? as u8;
	}
	let table = Table::new(&lengths)?;
	let mut lengths = Vec::with_capacity(literals + distances);
	while lengths.len() < literals + distances {
		let (value, times) = match table.read(bits)? {
			symbol @ 0..=15 => (symbol as u8, 1),
			16 => (*lengths.last().ok_or(Fault::Broken)?, bits.take(2)? + 3),
			17 => (0, bits.take(3)? + 3),
			_ => (0, bits.take(7)? + 11),
		};
		lengths.extend(std::iter::repeat_n(value, times as usize));
	}
	if lengths.len() > literals + distances || lengths[256] == 0 {
		return Err(Fault::Broken);
	}
	Ok((Table::new(&lengths[..literals])?, Table::new(&lengths[literals..])?))
}

/// 解开 `data`，写在 `out` 后面，最多写到 `limit` 字节。返回用掉了多少字节。
pub fn inflate(data: &[u8], out: &mut Vec<u8>, limit: usize) -> Result<usize, Fault> {
	let mut bits = Bits { data, at: 0, held: 0, count: 0 };
	let start = out.len();
	let limit = start + limit;
	loop {
		let last = bits.take(1)? == 1;
		let kind = bits.take(2)?;
		if kind == 0 {
			bits.align()?;
			let (length, check) = (bits.take(16)?, bits.take(16)?);
			if length != !check & 0xFFFF {
				return Err(Fault::Broken);
			}
			let from = bits.at - (bits.count / 8) as usize;
			(bits.held, bits.count) = (0, 0);
			let block = data.get(from..from + length as usize).ok_or(Fault::Broken)?;
			bits.at = from + block.len();
			let room = limit - out.len();
			out.extend_from_slice(&block[..block.len().min(room)]);
			if block.len() > room {
				return Err(Fault::TooLong);
			}
		} else {
			let (literals, distances) = match kind {
				1 => fixed()?,
				2 => dynamic(&mut bits)?,
				_ => return Err(Fault::Broken),
			};
			loop {
				let symbol = literals.read(&mut bits)?;
				if symbol == 256 {
					break;
				}
				if out.len() == limit {
					return Err(Fault::TooLong);
				}
				if symbol < 256 {
					out.push(symbol as u8);
					continue;
				}
				let &(base, extra) = LENGTHS.get(usize::from(symbol) - 257).ok_or(Fault::Broken)?;
				let length = usize::from(base) + bits.take(u32::from(extra))? as usize;
				let &(base, extra) = DISTANCES.get(usize::from(distances.read(&mut bits)?)).ok_or(Fault::Broken)?;
				let distance = usize::from(base) + bits.take(u32::from(extra))? as usize;
				if distance > out.len() - start {
					return Err(Fault::Broken);
				}
				let (from, room) = (out.len() - distance, limit - out.len());
				for i in 0..length.min(room) {
					out.push(out[from + i]);
				}
				if length > room {
					return Err(Fault::TooLong);
				}
			}
		}
		if last {
			return Ok(bits.at - (bits.count / 8) as usize);
		}
	}
}

/// 去掉 GZip 的头，解开里面的数据。
pub fn gunzip(data: &[u8], limit: usize) -> (Vec<u8>, Result<(), Fault>) {
	let mut out = Vec::new();
	let result = body(data).ok_or(Fault::Broken).and_then(|body| inflate(body, &mut out, limit)).map(|_| ());
	(out, result)
}

fn body(data: &[u8]) -> Option<&[u8]> {
	let [0x1F, 0x8B, 8, flags, ..] = *data else {
		return None;
	};
	let mut rest = data.get(10..)?;
	if flags & 4 != 0 {
		let length = usize::from(u16::from_le_bytes(*rest.first_chunk()?));
		rest = rest.get(2 + length..)?;
	}
	// 原来的文件名和说明，都以零结尾。
	for flag in [8, 16] {
		if flags & flag != 0 {
			rest = &rest[rest.iter().position(|&b| b == 0)? + 1..];
		}
	}
	if flags & 2 != 0 { rest.get(2..) } else { Some(rest) }
}

/// ZIP 用的校验和。
pub fn crc(data: &[u8]) -> u32 {
	const TABLE: [u32; 256] = {
		let mut table = [0; 256];
		let mut i = 0;
		while i < 256 {
			let (mut value, mut bit) = (i as u32, 0);
			while bit < 8 {
				value = if value & 1 == 1 { value >> 1 ^ 0xEDB8_8320 } else { value >> 1 };
				bit += 1;
			}
			table[i] = value;
			i += 1;
		}
		table
	};
	!data.iter().fold(!0, |value, &b| TABLE[((value ^ u32::from(b)) & 0xFF) as usize] ^ value >> 8)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn unpack(data: &[u8], limit: usize) -> Result<Vec<u8>, Fault> {
		let mut out = Vec::new();
		inflate(data, &mut out, limit).map(|used| {
			assert_eq!(used, data.len());
			out
		})
	}

	/// 都是 Python 的 zlib 压出来的。
	#[test]
	fn streams_from_another_encoder_unpack() {
		assert_eq!(unpack(&[0x03, 0x00], 10), Ok(vec![]));
		assert_eq!(unpack(&[0x4B, 0x4C, 0x4A, 0x06, 0x00], 10).as_deref(), Ok(&b"abc"[..]));
		// 不压缩的一块。
		assert_eq!(unpack(&[0x01, 0x03, 0x00, 0xFC, 0xFF, 0x61, 0x62, 0x63], 10).as_deref(), Ok(&b"abc"[..]));
		// 三百个 a，后面的从前一个字节抄。
		assert_eq!(unpack(&[0x4B, 0x4C, 0x1C, 0x05, 0xC4, 0x02, 0x00], 300).as_deref(), Ok(&[b'a'; 300][..]));
	}

	#[test]
	fn broken_or_endless_data_stops() {
		assert_eq!(unpack(&[0x4B, 0x4C, 0x1C, 0x05, 0xC4, 0x02, 0x00], 299), Err(Fault::TooLong));
		assert_eq!(unpack(&[0x4B, 0x4C], 10), Err(Fault::Broken));
		assert_eq!(unpack(&[0x07], 10), Err(Fault::Broken));
		assert_eq!(unpack(&[], 10), Err(Fault::Broken));
		assert_eq!(gunzip(b"abc", 10).1, Err(Fault::Broken));
	}

	#[test]
	fn the_checksum_matches_the_standard_one() {
		assert_eq!(crc(b"123456789"), 0xCBF4_3926);
	}
}
