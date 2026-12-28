// 一个分区的背景：背景颜色、边框和标题栏的压暗，需要时在最下面垫一层模糊的壁纸。
// 画在玻璃的那张表面上，四角按到圆角矩形的距离抗锯齿。坐标都是目标里的物理像素。
Texture2D blurred : register(t0);
Texture2D before : register(t1);
SamplerState linearMirror : register(s0);

cbuffer Plate : register(b0)
{
	// 左、上、右、下。
	float4 box;
	float4 title;
	// 没有预乘的颜色。
	float4 fill;
	float4 edge;
	float radius;
	float border;
	float shade;
	// 有没有垫模糊的壁纸。
	float backed;
	// 目标像素到壁纸坐标的换算。
	float2 size;
	float2 offset;
	float2 beforeSize;
	float2 beforeOffset;
	// 换壁纸时淡入了多少。
	float turned;
};

// 离圆角矩形的边有多远，里面是负的。
float Outside(float2 p, float4 r, float corner)
{
	float2 reach = (r.zw - r.xy) * 0.5;
	corner = min(corner, min(reach.x, reach.y));
	float2 q = abs(p - (r.xy + r.zw) * 0.5) - reach + corner;
	return length(max(q, 0)) + min(max(q.x, q.y), 0) - corner;
}

float4 Plate(float4 position : SV_Position) : SV_Target
{
	float2 p = position.xy;
	float outer = saturate(0.5 - Outside(p, box, radius));
	float inner = saturate(0.5 - Outside(p, box + float4(border, border, -border, -border), max(radius - border, 0)));
	float2 titled = step(title.xy, p) * step(p, title.zw);
	float dark = shade * titled.x * titled.y;
	float4 body = float4(fill.rgb * fill.a * (1 - dark), 1 - (1 - fill.a) * (1 - dark));
	float4 color = lerp(float4(edge.rgb * edge.a, edge.a), body, inner);
	if (backed > 0)
	{
		float3 back = blurred.SampleLevel(linearMirror, p * size + offset, 0).rgb;
		if (turned < 1)
		{
			back = lerp(before.SampleLevel(linearMirror, p * beforeSize + beforeOffset, 0).rgb, back, turned);
		}
		color += float4(back, 1) * (1 - color.a);
	}
	return color * outer;
}
