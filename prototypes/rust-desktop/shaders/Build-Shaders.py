"""编译原型用的着色器：从 WPF 版的 LiquidGlass.hlsl 生成两份玻璃，再加上分区背景 Plate.hlsl 和选中图标的光晕 Glow.hlsl。

- LiquidGlass.ps：标准画质用的。保留全部动效和材质，只把不会变的画质档位、HDR 和动态壁纸固定下来，编译器就能去掉这些分支。
- LiquidGlassFull.ps：换了画质或者高光强度时才加载，只固定 HDR 和动态壁纸。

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

ALWAYS = {
	"hdr": "0",
	"liveDisplay": "0",
	"hasImage": "1",
	"advanced": "1",
}

STANDARD = {
	**ALWAYS,
	"samples": "2",
	"aa": "1",
	"lighting": "2",
	"shine": "1",
	"inverseRatio": "float2(1, 1)",
}


def compile(source, entry, output):
	command = [sys.argv[1], "-nologo", "-T", "ps_5_0", "-E", entry, "-O3", "-Qstrip_debug", "-I", str(SOURCE), "-Fo", str(HERE / output), str(source)]
	subprocess.run(command, check=True)


def main():
	text = (SOURCE / "LiquidGlass.hlsl").read_text(encoding="utf-8-sig")
	# 宏要放在常量缓冲声明之后，否则会改到声明本身。
	end = text.index("};", text.index("cbuffer Glass")) + 3
	for output, fixed in (("LiquidGlass.ps", STANDARD), ("LiquidGlassFull.ps", ALWAYS)):
		macros = "".join(f"#define {name} ({value})\n" for name, value in fixed.items())
		with tempfile.TemporaryDirectory() as folder:
			source = Path(folder) / "LiquidGlass.hlsl"
			source.write_text(text[:end] + macros + text[end:], encoding="utf-8")
			compile(source, "Pixel", output)
	compile(HERE / "Plate.hlsl", "Plate", "Plate.ps")
	compile(HERE / "Glow.hlsl", "Glow", "Glow.ps")


main()
