//! 给程序带上清单：对话框用新样式的公共控件。

fn main() {
	println!("cargo:rerun-if-changed=build.rs");
	println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
	println!(
		"cargo:rustc-link-arg-bins=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
	);
}
