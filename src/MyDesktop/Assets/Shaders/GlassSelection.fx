#include "GlassIce.hlsli"

sampler2D light : register(s0);
float4 bounds : register(c0);
float4 lamp : register(c1);

float4 main(float2 uv : TEXCOORD) : COLOR
{
	float2 p = uv * bounds.zw;
	float2 at;
	float4 distances, seeds;
	float2 facet = iceFacet(bounds.xy + p, at, distances, seeds);
	float facing = saturate(0.46 + dot(facet, lamp.xy - p) * lamp.z);
	float response = 0.18 + facing * (0.36 + 0.24 * facing);
	return tex2D(light, uv) * lerp(1, response, lamp.w);
}
