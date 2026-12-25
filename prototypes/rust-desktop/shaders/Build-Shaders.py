"""从 WPF 版的 LiquidGlass.hlsl 生成精简版 LiquidGlass.ps。

原型没有水波、飞行光源、冰晶、HDR、动态壁纸、标签胶囊等效果。把对应参数固定成关闭值，编译器就能去掉这些分支。
画面与完整版一致，显卡驱动少占约 8 MB 私有内存。编译产物随仓库提交，平时构建不需要运行本脚本。

用法（在仓库根目录）：python prototypes/rust-desktop/shaders/Build-Shaders.py <fxc.exe 的路径>
"""

import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[2] / "src/MyDesktop/Assets/Shaders"

FIXED = {
	"rippleCount": "0",
	"lampCount": "0",
	"sIce": "0",
	"hdr": "0",
	"liveDisplay": "0",
	"hover": "0",
	"sGrain": "0",
	"sTint": "0",
	"sMagnify": "0",
	"sCenterZoom": "0",
	"sEdgeBlur": "0",
	"hasImage": "1",
	"advanced": "1",
	"samples": "2",
	"aa": "1",
	"lighting": "2",
	"shine": "1",
	"inverseRatio": "float2(1, 1)",
	"pointer": "float2(0, 0)",
	"mGlow": "float4(0, 0, 0, 1)",
	**{name: "float4(0, 0, 0, 0)" for name in ("mTravel", "mLanding", "mScroll", "mIcon", "mLink", "mElastic", "mCapsule", "mNear")},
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
