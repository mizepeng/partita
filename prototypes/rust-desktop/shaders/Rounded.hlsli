// 离圆角矩形的边有多远，里面是负的。
float Outside(float2 p, float4 r, float corner)
{
	float2 reach = (r.zw - r.xy) * 0.5;
	corner = min(corner, min(reach.x, reach.y));
	float2 q = abs(p - (r.xy + r.zw) * 0.5) - reach + corner;
	return length(max(q, 0)) + min(max(q.x, q.y), 0) - corner;
}
