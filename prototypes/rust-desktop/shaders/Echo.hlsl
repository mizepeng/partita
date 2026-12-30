// 屏幕画面里有没有窗口自己：自己画的字和图案里不透明的像素，和屏幕上同一个地方差不多才算画上去，数一数有多少。
Texture2D<float4> screen : register(t0);
Texture2D<float4> face : register(t1);

float4 Echo(float4 position : SV_Position) : SV_Target
{
	int3 at = int3(position.xy, 0);
	float4 own = face.Load(at);
	if (own.a < 0.97 || any(abs(screen.Load(at).rgb - own.rgb) > 6.0 / 255))
	{
		discard;
	}
	return 1;
}
