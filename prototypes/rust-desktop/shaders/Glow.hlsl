// 玻璃分区里选中的图标背后的光晕，是图标的主色。冰晶材质的按晶面分出明暗，和分区玻璃里的是同一套晶面。
// 坐标都是目标里的物理像素。
#include "GlassIce.hlsli"
#include "Rounded.hlsli"

cbuffer Glow : register(b0)
{
	// 底色的范围：左、上、右、下。
	float4 box;
	// 没有预乘的颜色，最后一项是最亮的地方有多不透明。
	float4 color;
	// 图标的中心。
	float2 center;
	float radius;
	float corner;
	// 分区的中心，晶面从这里排起。
	float2 origin;
	// 晶面有多大，冰晶有多明显，光斜着照过来的程度。
	float cell;
	float ice;
	float slant;
};

float4 Glow(float4 position : SV_Position) : SV_Target
{
	float2 p = position.xy;
	float t = distance(p, center) / radius;
	float amount = t < 0.44 ? lerp(0.45, 1, t / 0.44) : t < 0.7 ? lerp(1, 0.52, (t - 0.44) / 0.26) : 0.52 * saturate((1 - t) / 0.3);
	float alpha = color.a * amount * saturate(0.5 - Outside(p, box, corner));
	if (ice > 0)
	{
		float2 at;
		float4 distances, seeds;
		float2 facet = iceFacet((p - origin) / cell, at, distances, seeds);
		float facing = saturate(0.46 + dot(facet, center - p) / cell * slant);
		alpha *= lerp(1, 0.18 + facing * (0.36 + 0.24 * facing), ice);
	}
	return float4(color.rgb * alpha, alpha);
}
