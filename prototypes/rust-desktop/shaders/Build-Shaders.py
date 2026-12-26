"""从 WPF 版的 LiquidGlass.hlsl 生成精简版 LiquidGlass.ps。

原型没有水波、飞行光源、冰晶、HDR、动态壁纸、标签胶囊等效果。把对应参数固定成关闭值，编译器就能去掉这些分支。
画面与完整版一致，显卡驱动少占约 8 MB 私有内存。壁纸可以分成上下两张纹理，见 `SAMPLE`。编译产物随仓库提交，平时构建不需要运行本脚本。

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

# 壁纸分成两张时，按纵坐标决定从哪张取。两张在接缝处重叠几行，双线性过滤不会取到边外。
# 精简版不用 mTravel，借它放接缝的位置、上面一张的缩放、下面一张的缩放和偏移，全是 0 就是没有分。
READ = "wallpaper.SampleLevel(linearMirror, uv, 0).rgb"
SAMPLE = """
Texture2D wallpaperLower : register(t2);

float3 sampleWallpaper(float2 uv)
{
	float4 split = mTravel;
	// 超出屏幕的部分镜像回来，和采样器对整张纹理做的一样。
	float y = 1 - abs(1 - abs(uv.y));
	float3 color;
	[branch]
	if (split.x > 0 && y >= split.x)
	{
		color = wallpaperLower.SampleLevel(linearMirror, float2(uv.x, y * split.z + split.w), 0).rgb;
	}
	else
	{
		color = wallpaper.SampleLevel(linearMirror, split.x > 0 ? float2(uv.x, y * split.y) : uv, 0).rgb;
	}
	return color;
}

"""


def main():
	text = (SOURCE / "LiquidGlass.hlsl").read_text(encoding="utf-8-sig")
	assert text.count(READ) == 1, "取壁纸的那一句变了，要跟着改"
	text = text.replace(READ, "sampleWallpaper(uv)")
	# 宏要放在常量缓冲声明之后，否则会改到声明本身。
	end = text.index("};", text.index("cbuffer Glass")) + 3
	macros = "".join(f"#define {name} ({value})\n" for name, value in FIXED.items())
	with tempfile.TemporaryDirectory() as folder:
		source = Path(folder) / "LiquidGlass.hlsl"
		source.write_text(text[:end] + SAMPLE + macros + text[end:], encoding="utf-8")
		output = HERE / "LiquidGlass.ps"
		command = [sys.argv[1], "-nologo", "-T", "ps_5_0", "-E", "Pixel", "-O3", "-Qstrip_debug", "-I", str(SOURCE), "-Fo", str(output), str(source)]
		subprocess.run(command, check=True)


main()
