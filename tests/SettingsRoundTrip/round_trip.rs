
/// 由 tests/SettingsRoundTrip/Test-SettingsRoundTrip.ps1 接在临时副本的 settings/mod.rs 后面，不进仓库里的 Rust 源码。
/// 把一个文件夹里的每份配置读进来再写出去，读不了的写下原因。
#[cfg(test)]
mod round_trip {
	use std::path::PathBuf;

	#[test]
	fn rewrite() {
		let folder = |name| PathBuf::from(std::env::var_os(name).expect("由测试脚本指定"));
		let (from, to) = (folder("PARTITA_ROUND_TRIP_IN"), folder("PARTITA_ROUND_TRIP_OUT"));
		for file in std::fs::read_dir(from).unwrap().flatten() {
			let text = std::fs::read_to_string(file.path()).unwrap();
			let target = to.join(file.file_name());
			match super::AppSettings::parse(&text) {
				Ok(settings) => std::fs::write(target, settings.to_json().unwrap()).unwrap(),
				Err(error) => std::fs::write(target.with_extension("error"), error.to_string()).unwrap(),
			}
		}
	}
}
