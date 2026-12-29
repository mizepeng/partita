// 比较同一块地方的前后两帧，只有不一样的像素才算画上去，数一数有没有画上的就知道变了没有。
Texture2D<float4> before : register(t0);
Texture2D<float4> after : register(t1);

float4 Changed(float4 position : SV_Position) : SV_Target
{
	int3 at = int3(position.xy, 0);
	if (all(before.Load(at).rgb == after.Load(at).rgb))
	{
		discard;
	}
	return 1;
}
