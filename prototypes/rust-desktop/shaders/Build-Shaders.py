"""编译原型用的着色器：从 WPF 版的 LiquidGlass.hlsl 生成三份玻璃，再加上分区背景 Plate.hlsl 和选中图标的光晕 Glow.hlsl。

- LiquidGlass.ps：标准画质用的。保留全部动效和材质，只把不会变的画质档位、HDR 和动态壁纸固定下来，编译器就能去掉这些分支。
- LiquidGlassFull.ps：换了画质或者高光强度时才加载，只固定 HDR 和动态壁纸。
- LiquidGlassScreen.ps：浮在应用上面、透出屏幕画面时才加载。只读分区范围以内的像素，HDR 显示器的浮点画面也认得。
- Changed.ps：比较屏幕上同一块地方的前后两帧，浮在应用上面时才加载。
- Echo.ps：核对屏幕画面里有没有窗口自己，开始取屏幕以后用几次。
- Turned.ps：把横竖对调存放的壁纸照原样画出来，只在检查画面时加载。

壁纸横竖对调存放时，驱动给纹理留的空间能少一截（见 src/wallpaper.rs 的 turns），三份玻璃都能读这样的壁纸。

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

SCREEN = {
	"hasImage": "1",
	"advanced": "1",
}

ALWAYS = {
	**SCREEN,
	"hdr": "0",
	"liveDisplay": "0",
}

STANDARD = {
	**ALWAYS,
	"samples": "2",
	"aa": "1",
	"lighting": "2",
	"shine": "1",
	"inverseRatio": "float2(1, 1)",
}


# 着色器里没有用到的一格，存壁纸是不是横竖对调的。先算坐标再取样，不加分支：分支会让驱动多占几 MB。
SAMPLE = ("wallpaper.SampleLevel(linearMirror, uv, 0)", "wallpaper.SampleLevel(linearMirror, mState.z > 0 ? uv.yx : uv, 0)")
WHOLE = ("position.xy * size + offset", "(position.xy * size + offset).yx")


def swap(text, change):
	assert text.count(change[0]) == 1, f"源码里找不到要改的地方：{change[0]}"
	return text.replace(*change)


def compile(source, entry, output):
	command = [sys.argv[1], "-nologo", "-T", "ps_5_0", "-E", entry, "-O3", "-Qstrip_debug", "-I", str(SOURCE), "-Fo", str(HERE / output), str(source)]
	subprocess.run(command, check=True)


def compile_text(text, entry, output):
	with tempfile.TemporaryDirectory() as folder:
		source = Path(folder) / "Source.hlsl"
		source.write_text(text, encoding="utf-8")
		compile(source, entry, output)


def main():
	text = swap((SOURCE / "LiquidGlass.hlsl").read_text(encoding="utf-8-sig"), SAMPLE)
	# 宏要放在常量缓冲声明之后，否则会改到声明本身。
	end = text.index("};", text.index("cbuffer Glass")) + 3
	for output, fixed in (("LiquidGlass.ps", STANDARD), ("LiquidGlassFull.ps", ALWAYS), ("LiquidGlassScreen.ps", SCREEN)):
		macros = "".join(f"#define {name} ({value})\n" for name, value in fixed.items())
		compile_text(text[:end] + macros + text[end:], "Pixel", output)
	compile_text(swap((SOURCE / "GlassLayer.hlsl").read_text(encoding="utf-8-sig"), WHOLE), "Layer", "Turned.ps")
	compile(HERE / "Plate.hlsl", "Plate", "Plate.ps")
	compile(HERE / "Glow.hlsl", "Glow", "Glow.ps")
	compile(HERE / "Changed.hlsl", "Changed", "Changed.ps")
	compile(HERE / "Echo.hlsl", "Echo", "Echo.ps")


main()
