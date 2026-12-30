//! 把不透明图片压成 BC7，显存和它的后备空间都降到四分之一。只用模式 6，编码快，暗色渐变也不出色带。

/// 每块 4×4 像素压成 16 字节。
pub const BLOCK: usize = 16;

/// 模式 6 的 4 位插值权重。编码时按等距取整，结果与它一致，所以只有解码用到。
#[cfg(test)]
const WEIGHTS: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// 压缩四行像素。`rows` 是 BGRA，长度正好是 4 行；`width` 必须是 4 的倍数。
pub fn encode_rows(rows: &[u8], width: usize, output: &mut [u8]) {
	for (x, target) in (0..width).step_by(4).zip(output.as_chunks_mut::<BLOCK>().0) {
		let mut block = [[0.0f32; 3]; 16];
		for (i, pixel) in block.iter_mut().enumerate() {
			let at = ((i / 4) * width + x + i % 4) * 4;
			*pixel = [f32::from(rows[at + 2]), f32::from(rows[at + 1]), f32::from(rows[at])];
		}
		*target = encode_block(&block).to_le_bytes();
	}
}

/// 沿颜色变化最大的方向取两个端点，再给每个像素选最近的插值。
fn encode_block(block: &[[f32; 3]; 16]) -> u128 {
	let mean: [f32; 3] = std::array::from_fn(|c| block.iter().map(|p| p[c]).sum::<f32>() / 16.0);
	let axis = principal_axis(block, &mean);
	let (mut low, mut high) = (0.0f32, 0.0f32);
	for p in block {
		let t = (0..3).map(|c| (p[c] - mean[c]) * axis[c]).sum::<f32>();
		low = low.min(t);
		high = high.max(t);
	}
	// 端点每个分量 7 位，末位固定为 1，这样透明度正好能取到 255。
	let end = |t: f32| -> [i32; 3] { std::array::from_fn(|c| (((mean[c] + axis[c] * t - 1.0) / 2.0).round() as i32).clamp(0, 127)) };
	let (mut first, mut second) = (end(low), end(high));
	let full = |e: &[i32; 3]| -> [f32; 3] { std::array::from_fn(|c| (e[c] * 2 + 1) as f32) };
	let (from, to) = (full(&first), full(&second));
	let delta: [f32; 3] = std::array::from_fn(|c| to[c] - from[c]);
	let length = delta.iter().map(|d| d * d).sum::<f32>();
	let mut indices = [0u8; 16];
	if length > 0.0 {
		for (index, p) in indices.iter_mut().zip(block) {
			let t = (0..3).map(|c| (p[c] - from[c]) * delta[c]).sum::<f32>() / length;
			*index = (t * 15.0).round().clamp(0.0, 15.0) as u8;
		}
	}
	// 第一个像素的最高位不存，必须为 0，否则对调两个端点。
	if indices[0] >= 8 {
		std::mem::swap(&mut first, &mut second);
		indices.iter_mut().for_each(|i| *i = 15 - *i);
	}
	pack(&first, &second, &indices)
}

fn principal_axis(block: &[[f32; 3]; 16], mean: &[f32; 3]) -> [f32; 3] {
	let mut covariance = [[0.0f32; 3]; 3];
	for p in block {
		let d: [f32; 3] = std::array::from_fn(|c| p[c] - mean[c]);
		for (row, a) in covariance.iter_mut().zip(d) {
			for (value, b) in row.iter_mut().zip(d) {
				*value += a * b;
			}
		}
	}
	// 从方差最大的那一行开始迭代，避免初值和主方向垂直。
	let start = (0..3).max_by(|&a, &b| covariance[a][a].total_cmp(&covariance[b][b])).unwrap_or(0);
	let mut axis = covariance[start];
	for _ in 0..4 {
		let next: [f32; 3] = std::array::from_fn(|r| (0..3).map(|c| covariance[r][c] * axis[c]).sum());
		let length = next.iter().map(|v| v * v).sum::<f32>().sqrt();
		if length < 1e-6 {
			return [0.0; 3];
		}
		axis = next.map(|v| v / length);
	}
	axis
}

fn pack(first: &[i32; 3], second: &[i32; 3], indices: &[u8; 16]) -> u128 {
	// 模式 6：第 6 位为 1。
	let mut bits = 1u128 << 6;
	let mut at = 7;
	let mut push = |value: u128, count: u32| {
		bits |= value << at;
		at += count;
	};
	for c in 0..3 {
		push(first[c] as u128, 7);
		push(second[c] as u128, 7);
	}
	// 两个端点的透明度和末位，合起来都是 255。
	push(127, 7);
	push(127, 7);
	push(0b11, 2);
	for (i, &index) in indices.iter().enumerate() {
		push(u128::from(index), if i == 0 { 3 } else { 4 });
	}
	bits
}

/// 解出一块的 RGBA。只供测试和核对，显卡上由硬件解码。
#[cfg(test)]
fn decode_block(bits: u128) -> [[i32; 4]; 16] {
	assert_eq!(bits & 0x7f, 1 << 6);
	let mut at = 7;
	let mut take = |count: u32| {
		let value = (bits >> at) & ((1 << count) - 1);
		at += count;
		value as i32
	};
	let raw: [[i32; 2]; 4] = std::array::from_fn(|_| [take(7), take(7)]);
	let last = [take(1), take(1)];
	let ends: [[i32; 2]; 4] = std::array::from_fn(|c| [raw[c][0] * 2 + last[0], raw[c][1] * 2 + last[1]]);
	std::array::from_fn(|i| {
		let weight = WEIGHTS[take(if i == 0 { 3 } else { 4 }) as usize];
		std::array::from_fn(|c| ((64 - weight) * ends[c][0] + weight * ends[c][1] + 32) >> 6)
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 压缩再解开，返回最大误差。
	fn worst(block: &[[f32; 3]; 16]) -> f32 {
		let decoded = decode_block(encode_block(block));
		assert!(decoded.iter().all(|p| p[3] == 255), "必须完全不透明");
		block.iter().zip(&decoded).flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c] as f32).abs())).fold(0.0, f32::max)
	}

	#[test]
	fn solid_colours_stay() {
		for colour in [[0.0; 3], [255.0; 3], [3.0, 17.0, 46.0], [200.0, 11.0, 90.0]] {
			assert!(worst(&[colour; 16]) <= 1.0, "{colour:?}");
		}
	}

	#[test]
	fn dark_gradient_has_no_visible_steps() {
		// 壁纸里大片的深蓝渐变，每像素只差一点。
		let block = std::array::from_fn(|i| [2.0 + (i % 4) as f32, 10.0 + (i / 4) as f32, 30.0 + (i % 4 + i / 4) as f32]);
		assert!(worst(&block) <= 2.5, "{}", worst(&block));
	}

	#[test]
	fn two_colour_edge_is_kept() {
		// 第一个像素落在两端都要对，覆盖对调端点的分支。
		for flip in [false, true] {
			let block = std::array::from_fn(|i| if (i % 4 < 2) == flip { [250.0, 240.0, 10.0] } else { [5.0, 20.0, 180.0] });
			assert!(worst(&block) <= 2.0, "{}", worst(&block));
		}
	}

	#[test]
	fn rows_are_split_into_blocks() {
		// 两块不同的纯色，核对通道顺序和块的先后。
		let rows: Vec<u8> = (0..4 * 8).flat_map(|i| if i % 8 < 4 { [30, 20, 10, 255] } else { [90, 80, 70, 255] }).collect();
		let mut output = [0u8; 2 * BLOCK];
		encode_rows(&rows, 8, &mut output);
		let colour = |i: usize| decode_block(u128::from_le_bytes(output[i * BLOCK..(i + 1) * BLOCK].try_into().unwrap()))[5];
		for (i, expected) in [[10, 20, 30], [70, 80, 90]].into_iter().enumerate() {
			assert!(colour(i).iter().zip(expected).all(|(a, b)| (a - b).abs() <= 1), "{:?}", colour(i));
		}
	}
}
