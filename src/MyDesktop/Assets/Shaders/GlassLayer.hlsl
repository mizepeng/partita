// 把下层玻璃和下层前景按预乘透明度依次叠进同一张纹理，供上层玻璃取样。
Texture2D layer : register(t0);
SamplerState linearMirror : register(s0);

cbuffer Layer : register(b0)
{
	// 目标像素到来源纹理坐标的换算。
	float2 size;
	float2 offset;
	float opacity;
};

float4 Layer(float4 position : SV_Position) : SV_Target
{
	return layer.SampleLevel(linearMirror, position.xy * size + offset, 0) * opacity;
}
