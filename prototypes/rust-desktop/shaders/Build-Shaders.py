"""从 WPF 版的 LiquidGlass.hlsl 生成原型用的 LiquidGlass.ps。

保留全部动效和材质，只把不会变的画质档位、HDR 和动态壁纸固定下来，编译器就能去掉这些分支。
编译产物随仓库提交，平时构建不需要运行本脚本。

编译目标用 5.0：同一份源码按 4.0 编译，显卡驱动会多占几 MB 内存。

用法（在仓库根目录）：python prototypes/rust-desktop/shaders/Build-Shaders.py <fxc.exe 的路径>
"""

import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[2] / "src/MyDesktop/Assets/Shaders"

FIXED = {
	"hdr": "0",
	"liveDisplay": "0",
	"hasImage": "1",
	"advanced": "1",
	"samples": "2",
	"aa": "1",
	"lighting": "2",
	"shine": "1",
	"inverseRatio": "float2(1, 1)",
}


def main():
	text = (SOURCE / "LiquidGlass.hlsl").read_text(encoding="utf-8-sig")
	# 宏要放在常量缓冲声明之后，否则会改到声明本身。
	end = text.index("};", text.index("cbuffer Glass")) + 3
	macros = "".join(f"#define {name} ({value})\n" for name, value in FIXED.items())
	with tempfile.TemporaryDirectory() as folder:
		source = Path(folder) / "LiquidGlass.hlsl"
		source.write_text(text[:end] + macros + text[end:], encoding="utf-8")
		output = HERE / "LiquidGlass.ps"
		command = [sys.argv[1], "-nologo", "-T", "ps_5_0", "-E", "Pixel", "-O3", "-Qstrip_debug", "-I", str(SOURCE), "-Fo", str(output), str(source)]
		subprocess.run(command, check=True)


main()
