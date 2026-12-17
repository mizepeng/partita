// 分区着色器与选中光晕共用玻璃中心坐标和晶面法线。光移动时只改变入射方向。
float hash(float2 p)
{
	float3 p3 = frac(p.xyx * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return frac((p3.x + p3.y) * p3.z);
}

// 沿四组斜向局部改变晶体生长方向和密度。以下计算只依赖材质坐标，不受光源影响。
float2 iceDomain(float2 p)
{
	float4 bend = p.x * float4(0.142, 0.164, 0.081, -0.074) + p.y * float4(0.087, -0.116, -0.163, -0.104);
	float4 fold = abs(frac(bend + float4(0.36, 0.69, 0.13, 0.87)) - 0.5);
	float2 axis = p.x * float2(0.66, -0.33) + p.y * float2(0.32, 0.78);
	return axis + fold.xy * 2.15 + fold.zw * 1.95;
}

// 一次比较周围四个错位晶核。限制核的移动范围，候选集合切换处最近核仍在公共边一侧。
float2 iceFacet(float2 p, out float2 at, out float4 distances, out float4 seeds)
{
	float2 q = iceDomain(p);
	float base = dot(floor(q), float2(139, 293) / 1024);
	float4 u = frac(base + float4(0, 139, 293, 432) / 1024);
	seeds = frac((u * 9 + 5) * u);
	float4 dx = frac(q.x) - float4(0, 1, 0, 1) - (frac(seeds * 53) - 0.5) * 0.44;
	float4 dy = frac(q.y) - float4(0, 0, 1, 1) - (frac(seeds * 89) - 0.5) * 0.44;
	distances = dx * dx + dy * dy;
	float2 pair = min(distances.xy, distances.zw);
	float4 winner = step(distances, min(pair.x, pair.y));
	at = float2(dot(dx, winner), dot(dy, winner));
	float2 normal = frac(dot(seeds, winner) * float2(127, 173)) - 0.5;
	// 按晶面倾角切出两侧的细小碎晶，较平的晶面保持完整。
	float cleavage = dot(at, normal);
	return abs(cleavage) > 0.115 ? normal.yx * float2(-1, 1) : normal;
}

// 晶面内的亮斑按倾角收窄，避免每条边都出现等宽的亮线。光源移动时切面保持固定。
float iceLight(float2 at, float2 facet, float2 incident, float iceScale)
{
	float facing = saturate(0.46 + 1.2 * dot(facet, incident) * rsqrt(0.18 + dot(incident, incident)));
	float glint = saturate(1 - abs(dot(at, facet.yx) + 0.16 * facet.x) * min(iceScale, 9));
	return 0.18 + facing * (0.32 + 0.38 * facing * glint);
}
