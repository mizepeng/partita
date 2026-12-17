// 全屏三角形覆盖当前显示器与分区的交集。像素着色器中的 SV_Position 始终相对分区左上角。
float4 Vertex(uint id : SV_VertexID) : SV_Position
{
	float2 uv = float2((id << 1) & 2, id & 2);
	return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}

Texture2D wallpaper : register(t0);
Texture2D foreground : register(t1);
SamplerState linearMirror : register(s0);

cbuffer Glass : register(b0)
{
	float2 size;
	float2 offset;
	float2 pixel;
	float radius;
	float scale;
	float strength;
	float softness;
	float dispersion;
	float shine;
	float2 pointer;
	float hover;
	float hasImage;
	float2 inverseRatio;
	float margin;
	float advanced;
	float samples;
	float aa;
	float lighting;
	float hdr;
	float4 mTravel;
	float4 mLanding;
	float4 mState;
	float4 mTitle;
	float4 mScroll;
	float4 mIcon;
	float4 mGlow;
	float4 mLink;
	float4 mElastic;
	float4 mCapsule;
	float4 mNear;
	float sWidth;
	float sThickness;
	float sCurve;
	float sMagnify;
	float sCompress;
	float sDouble;
	float sCaustics;
	float sContinuity;
	float sEdgeBlur;
	float sGrain;
	float sIce;
	float sIceScale;
	float sSaturation;
	float sBrightness;
	float sContrast;
	float sTint;
	float sTintHue;
	float sIridescence;
	float sShineWidth;
	float sAngle;
	float sLightHue;
	float sLightColor;
	float sFill;
	float sFresnel;
	float sReflection;
	float sClarity;
	float sInnerLight;
	float sAmbient;
	float sBloom;
	float sInnerShadow;
	float sShadow;
	float sElevation;
	float sShadowSoftness;
	float sOcclusion;
	float sPointer;
	float sLift;
	float sReadability;
	float liveDisplay;
	float sCenterZoom;
	float sFillAngle;
	float sFillHue;
	float sFillColor;
	float rippleCount;
	float lampCount;
	float4 liveClip;
	float4 layerUV;
	float4 mRipples[24];
	// 每个飞行光源占两个向量，分别为位置、半径、亮度和主色、落点形变。
	float4 mLamps[16];
};

float3 readColor(float2 uv)
{
	// 显示器来源只能读取分区可见范围以内的像素，避免模糊和色散从边缘外带入相邻应用。
	if (liveDisplay > 0)
	{
		float2 low = (offset + margin + 0.5) * pixel;
		float2 high = (offset + size - margin - 0.5) * pixel;
		// 双线性过滤也必须留在当前可见块的像素中心之间，色散和大半径模糊不能读到遮挡内容。
		if (liveClip.z > liveClip.x)
		{
			low = (liveClip.xy + 0.5) * pixel;
			high = (liveClip.zw - 0.5) * pixel;
		}
		uv = clamp(uv, max(low, pixel * 0.5), min(high, 1 - pixel * 0.5));
	}
	float3 c = wallpaper.SampleLevel(linearMirror, uv, 0).rgb;
	if (hdr > 0)
	{
		// 捕获帧为线性 scRGB，压缩高亮并转换到当前 SDR 合成目标。
		c = max(c, 0);
		c = c / (1 + 0.33 * c);
		c = lerp(12.92 * c, 1.055 * pow(max(c, 0.00001), 1.0 / 2.4) - 0.055, step(0.0031308, c));
	}
	// 前景由 WPF 以预乘透明度绘制，不含另一块玻璃的实时背景。折射、柔化和色散共用已经裁好的采样点。
	[branch]
	if (layerUV.x > 0)
	{
		float2 layerPoint = uv * layerUV.xy + layerUV.zw;
		if (all(layerPoint >= 0) && all(layerPoint <= 1))
		{
			float4 layer = foreground.SampleLevel(linearMirror, layerPoint, 0);
			c = layer.rgb + (1 - layer.a) * saturate(c);
		}
	}
	return saturate(c);
}

float3 blurred(float2 uv, float spread)
{
	// 动态壁纸还没取景时没有背景纹理，扫光和胶囊仍可绘制，省去两轮模糊采样。
	[branch]
	if (hasImage == 0)
	{
		return 0;
	}
	float3 original = readColor(uv);
	if (spread < 0.01)
	{
		return original;
	}
	float2 r = pixel * spread;
	float3 sum = 4 * original;
	sum += 2 * (readColor(uv + r * float2(0.5, 0)) + readColor(uv - r * float2(0.5, 0)));
	sum += 2 * (readColor(uv + r * float2(0, 0.5)) + readColor(uv - r * float2(0, 0.5)));
	if (samples < 0.5)
	{
		return sum / 12;
	}
	sum += readColor(uv + r * 0.7) + readColor(uv - r * 0.7);
	sum += readColor(uv + r * float2(-0.7, 0.7)) + readColor(uv - r * float2(-0.7, 0.7));
	if (samples < 1.5 || spread < 1)
	{
		return sum / 16;
	}
	float3 baseBlur = sum / 16;
	// 黄金角圆盘分布，减少柔化半径较大时的重复轮廓。
	[unroll]
	for (int i = 0; i < 12; ++i)
	{
		float angle = 2.399963 * i;
		sum += 2 * readColor(uv + float2(cos(angle), sin(angle)) * sqrt((i + 0.5) / 12.0) * r);
	}
	return lerp(baseBlur, sum / 40, smoothstep(1, 3.5, spread));
}

float3 hue(float degrees)
{
	return saturate(abs(frac(degrees / 360 + float3(0, 0.666667, 0.333333)) * 6 - 3) - 1);
}

#include "GlassIce.hlsli"

float3 linearLight(float3 rgb)
{
	return lerp(rgb / 12.92, pow((rgb + 0.055) / 1.055, 2.4), step(0.04045, rgb));
}

float3 displayLight(float3 rgb)
{
	return lerp(12.92 * rgb, 1.055 * pow(max(rgb, 0.000001), 1.0 / 2.4) - 0.055, step(0.0031308, rgb));
}

// 仅在局部光源附近检查最近的相邻面。两侧倾斜程度相近时不额外勾边。
float iceRidge(float4 distances, float4 seeds, float2 at, float2 facet, float2 incident)
{
	float2 pair = min(distances.xy, distances.zw);
	float best = min(pair.x, pair.y);
	distances += step(distances, best) * 4;
	pair = min(distances.xy, distances.zw);
	float second = min(pair.x, pair.y);
	float2 other = frac(dot(seeds, step(distances, second)) * float2(127, 173)) - 0.5;
	float2 change = facet - other;
	float glint = saturate(2 * dot(change, incident) * rsqrt(0.1 + dot(incident, incident)) - 0.3);
	return glint * saturate(0.6 + dot(at, change.yx)) * saturate(1 - (second - best) * sIceScale * 0.65);
}

float2 wave(float2 p, float4 ripple)
{
	float2 d = (p - ripple.xy) / scale;
	float r = length(d);
	float front = (r - ripple.z * 235) * 0.12;
	return d / max(1, r) * sin(front) * exp2(-0.09 * front * front) * ripple.w;
}

// 有限宽度的波包。x 是有符号高度，y 是归一化的外向法线分量，边界处高度和斜率同时归零。
float2 packet(float u)
{
	float a = saturate(1 - u * u);
	return a * a * float2(a, 3.5 * u);
}

// xy 累积水面偏转，z 累积高低。所有落点共用一张水面，最后只计算一次光照。
float3 clickWave(float2 p, float4 ripple)
{
	[branch]
	if (ripple.w <= 0)
	{
		return 0;
	}
	float t = ripple.z;
	float2 v = (p - ripple.xy) / scale;
	float r2 = dot(v, v);
	// 先压入中心，再释放外行波。接触斑和传播半径都从零开始，避免首帧在外围凭空亮起。
	float release = max(0, t - 0.022);
	float travel = 334 * release * release / ((release + 0.028) * (1 + 1.16 * t));
	float contact = 12 * t / (t + 0.024);
	float width = min(2 * travel, 8 + travel * 0.104);
	float extent = max(contact, 1.06 * travel + width);
	[branch]
	if (r2 > extent * extent)
	{
		return 0;
	}
	float r = sqrt(r2);
	float2 radial = v / max(0.5, r);
	float2 surface = packet(r / max(0.01, contact)) * (1.1 * smoothstep(0.034, 0.105, t) - 1);
	surface *= 1 - smoothstep(0.105, 0.165, t);
	// 波峰、波谷和次波依次离开落点。沿圆周的细小曲率差随传播展开，不逐帧引入噪声。
	float bend = radial.x * (radial.x * radial.x - 3 * radial.y * radial.y);
	float skew = radial.y * (radial.y * radial.y - 3 * radial.x * radial.x);
	float drift = lerp(bend, skew, saturate(travel * 0.008));
	float front = travel * (1 + 0.024 * drift + 0.029 * radial.x * radial.y);
	float invWidth = rcp(max(width, 0.01));
	float2 train = packet((r - front) * invWidth);
	train -= 0.55 * packet((r - 0.86 * front + 4) * invWidth) * smoothstep(0.07, 0.145, t);
	train += 0.38 * packet((r - 0.69 * front + 8) * invWidth * 1.13) * smoothstep(0.105, 0.215, t);
	surface += train * ((1 + 0.13 * drift) * smoothstep(0.035, 0.085, t));
	return float3(radial * surface.y, surface.x) * ripple.w;
}

float insideShape(float2 p, float2 halfSize, float corner)
{
	float2 q = abs(p) - halfSize + corner;
	float2 v = max(q, 0);
	float2 v2 = v * v;
	float curve = lerp(length(v), sqrt(length(v2)), sContinuity * 0.01);
	return corner - (curve + min(max(q.x, q.y), 0));
}

float insideLink(float2 p)
{
	float x = dot(p, mLink.xy);
	float y = dot(p, float2(-mLink.y, mLink.x));
	float end = abs(x) / max(1, mLink.z);
	// 两端与分区相接，中间最细。断开时中央先收窄，余下两端缩回各自分区。
	float thickness = mLink.w + min(20 * scale, mLink.z * 0.6) * end * end;
	return min(thickness - abs(y), mLink.z - abs(x));
}

float rectMask(float2 p, float4 area, float fade)
{
	float2 d = min(p - area.xy, area.zw - p);
	return smoothstep(-fade, fade, min(d.x, d.y)) * step(1, area.z - area.x);
}

// 与分区毛玻璃相同，先按用户半径缩小，再以六个低分辨率像素为高斯半径。
// 所有采样都经过 readColor，不能从预览矩形、授权显示器或可见块以外读入颜色。
float4 Frosted(float4 position : SV_Position) : SV_Target
{
	if (hasImage == 0)
	{
		return 0;
	}
	float2 p = position.xy * inverseRatio;
	float2 halfSize = size * 0.5;
	float corner = min(radius, min(halfSize.x, halfSize.y));
	float2 q = abs(p - halfSize) - halfSize + corner;
	float d = corner - length(max(q, 0)) - min(max(q.x, q.y), 0);
	float alpha = saturate(d / max(inverseRatio.x, inverseRatio.y) + 0.5);
	float3 sum = 0;
	float total = 0;
	[loop]
	for (int y = -6; y <= 6; ++y)
	{
		[unroll]
		for (int x = -6; x <= 6; ++x)
		{
			float2 delta = float2(x, y);
			float weight = exp(-dot(delta, delta) / 8);
			sum += weight * readColor((offset + p + delta * inverseRatio) * pixel);
			total += weight;
		}
	}
	return float4(sum * (alpha / total), alpha);
}

float4 Pixel(float4 position : SV_Position) : SV_Target
{
	float2 p = position.xy * inverseRatio;
	float2 local = p - size * 0.5;
	float2 halfSize = max(size * 0.5 - margin, 1);
	float2 normPos = local / halfSize;
	float2 pull = mTravel.xy * scale;
	float2 bent = local - pull * (1 - saturate(dot(normPos, normPos) * 0.45));
	float lift = mElastic.y * sLift * 0.01;
	// 仅移动玻璃轮廓。原始采样坐标、前景控件和命中区域保持不动。
	// 弹簧越过平衡点时短暂拉高轮廓，回落后保持抬起。保留最外侧的抗锯齿余量。
	float swell = smoothstep(1, 1.22, mElastic.y) * sLift * 0.024;
	float rise = 0.95 * lift;
	float2 expand = 4.6 * lift + swell * float2(0.52, 1);
	expand = min(expand, max(0, (margin - 1) / scale - rise));
	bent.y += rise * scale;
	halfSize = max(halfSize * (1 - mTravel.w) + (expand + mElastic.z) * scale, 0.5);
	float shortSide = min(halfSize.x, halfSize.y);
	float corner = min(radius + min(radius, 2 * scale) * lift, shortSide);
	float d = insideShape(bent, halfSize, corner);
	float2 q = abs(bent) - halfSize + corner;
	float band = min(sWidth * scale, shortSide * 0.72);
	// 以圆弧的法线作为主方向，向带宽方向平滑延拓，抑制大曲率处的尖角。
	float2 edge = max(q + max(0, band - corner), 0);
	edge = edge * lerp(float2(1, 1), edge * edge / max(1, band * band), 0.44 * sContinuity * 0.01);
	float2 direction = sign(bent) * edge / max(length(edge), 0.001);
	if (mLink.z > 0)
	{
		d = insideLink(local);
		float2 grad = float2(insideLink(local + float2(1, 0)), insideLink(local + float2(0, 1))) - d;
		direction = -grad / max(length(grad), 0.001);
		band = max(1, min(band, abs(mLink.w) + 1));
	}
	float feather = aa < 0.5 ? 0.001 : (aa < 1.5 ? 1 : max(1, abs(ddx(d)) + abs(ddy(d))));
	float mask = saturate(d / feather + 0.5);
	if (aa > 2.5 && abs(d) < 1.5 && mLink.z == 0)
	{
		float2 jitter = inverseRatio * 0.28;
		float4 distances = float4(insideShape(bent + jitter, halfSize, corner), insideShape(bent - jitter, halfSize, corner),
				insideShape(bent + float2(jitter.x, -jitter.y), halfSize, corner), insideShape(bent + float2(-jitter.x, jitter.y), halfSize, corner));
		mask = dot(saturate(distances * 2 + 0.5), float4(0.25, 0.25, 0.25, 0.25));
	}
	float fromEdge = saturate(d / max(band, 1));
	float slope = pow(max(0, 1 - fromEdge), 0.6 + sCurve * 0.014);
	float2 uv0 = (p + offset) * pixel;
	float2 cursor = (pointer - p) / max(scale, 0.01);
	float intensity = saturate(hover + mElastic.x) * sPointer * 0.0125 / (1 + dot(cursor, cursor) / 18000);

	if (d < -1)
	{
		if (mLink.z > 0 || margin < 1)
		{
			return 0;
		}
		float falloff = (sShadowSoftness + 0.65 * sElevation * lift + 1) * scale;
		float shadowD = insideShape(bent - float2(0, sElevation * scale * (0.5 + lift)), halfSize, corner);
		float outer = saturate(sShadow * 0.009 * exp2(min(0, shadowD) * 2.5 / falloff));
		float glow = sBloom * 0.0025 * (0.18 + intensity + mState.x) * exp2(d / (4 * scale));
		float3 tint = lerp(hue(sLightHue), readColor(uv0), hasImage * 0.75);
		return float4(tint * glow, saturate(outer + glow)) * saturate((margin + d) / (3 * scale));
	}

	float4 flightLight = 0;
	float2 impact = 0;
	[loop]
	for (int j = 0; j < (int)lampCount; j++)
	{
		float4 lamp = mLamps[j * 2];
		float2 a = (p - lamp.xy) / lamp.z;
		float r2 = dot(a, a);
		[branch]
		if (r2 < 4)
		{
			float4 tint = mLamps[j * 2 + 1];
			float falloff = exp2(-1.8 * r2) * saturate(4 - r2);
			// 色光在图标边缘形成柔和亮环。叠加后统一压缩，避免连续落地过曝。
			float rim = r2 - 0.22;
			float glow = lamp.w * falloff * (0.72 + 0.66 * exp2(-32 * rim * rim));
			flightLight += float4(tint.rgb, 1) * glow;
			// 压入和回弹改变局部法线，保留分区外框与实际点击位置。
			impact += a * exp2(-4.5 * r2) * tint.w;
		}
	}
	float2 landing = wave(p, mLanding);
	float3 water = 0;
	[loop]
	for (int i = 0; i < (int)rippleCount; i++)
	{
		water += clickWave(p, mRipples[i]);
	}
	// 只限制合成后的偏转，远处波纹不受点击频率影响。
	float2 click = water.xy * rsqrt(1 + 0.58 * dot(water.xy, water.xy));
	float height = water.z * rsqrt(1 + water.z * water.z);
	float2 surface = direction * slope;
	float2 at = 0, facet = 0;
	float4 distances = 0, seeds = 0;
	// 强制按材质分支，避免编译器把晶核搜索展开到不含冰晶的分区。
	[branch]
	if (sIce > 0)
	{
		facet = iceFacet(local / (sIceScale * scale), at, distances, seeds);
		surface += facet * sIce * 0.007;
	}
	surface += landing * 0.26 + click * 0.37 + impact * rsqrt(1 + dot(impact, impact)) * 1.46;
	float power = strength * sThickness * 0.01;
	float2 displacement = -surface * (band * power / (1 + 0.32 * abs(power)));
	displacement *= 1 + sCompress * 0.014 * fromEdge;
	float center = saturate(1 - dot(normPos, normPos));
	displacement -= local * (sMagnify * 0.002 * slope + sCenterZoom * 0.004 * center * center);
	// 仅让曲面随拖动发生形变，玻璃中央仍对齐壁纸的屏幕坐标。
	displacement -= pull * (0.35 * slope);
	float2 uv = uv0 + displacement * pixel;
	float2 delta = displacement * pixel * dispersion;
	float3 color = blurred(uv, (softness + sEdgeBlur * slope) * scale);
	if (hasImage > 0 && dispersion > 0 && (slope > 0 || sIce > 0))
	{
		// 色散趋近于零时逐渐回到同一模糊层，防止磨砂与厚玻璃内缘出现矩形的清晰度分界。
		float2 shift = delta / max(pixel, 0.000001);
		float splitWeight = saturate(length(shift) * 0.8) / (1 + softness * 0.12);
		float3 split = float3(readColor(uv + delta).r, color.g, readColor(uv - delta).b);
		color = lerp(color, split, splitWeight);
	}
	if (hasImage > 0 && sDouble > 0 && slope > 0)
	{
		color = lerp(color, readColor(uv0 + displacement * pixel * 0.55), sDouble * 0.01 * slope);
	}
	float luminance = dot(color, float3(0.2126, 0.7152, 0.0722));
	if (advanced > 0)
	{
		color = lerp(luminance.xxx, color, sSaturation * 0.01);
		color = ((color - 0.5) * sContrast * 0.01 + 0.5) * sBrightness * 0.01;
		color = lerp(color, hue(sTintHue), saturate(sTint * (0.01 + 0.004 * slope)));
		color += (hash(floor(local)) - 0.5) * sGrain * 0.002;
	}
	float3 normal = normalize(float3(surface, 0.28 + fromEdge));
	float fresnel = pow(saturate(1 - normal.z), 3);
	float angle = radians(sAngle);
	float2 lightDir = float2(cos(angle), sin(angle));
	float key = saturate(dot(normal, normalize(float3(lightDir, 0.32))));
	float fillAngle = radians(sFillAngle);
	float2 fillDir = float2(cos(fillAngle), sin(fillAngle));
	float fill = saturate(dot(normal, normalize(float3(fillDir, 0.26)))) * sFill * 0.01;
	float spot = saturate(dot(normal, normalize(float3(cursor, 14))));
	float rim = 1 - smoothstep(0, max(1.2, 1.6 * scale), d);
	float inner = exp2(-100 * pow(abs(fromEdge - 0.42), 2)) * step(0.001, slope);
	float facing = dot(direction, mNear.xy);
	float occlusion = saturate(facing) * mNear.z * sOcclusion * 0.01;
	float shadow = saturate(sInnerShadow * 0.005 * slope * (1 - key) + occlusion * slope);
	float light = (0.14 + 0.72 * key + 0.68 * fill) * rim + 0.22 * fresnel + 0.003 * inner * key * sInnerLight;
	float shininess = 2 + 32 * (1 - sShineWidth * 0.01);
	light += slope * (0.65 * pow(key, shininess) + 0.46 * pow(fill, 4));
	float pointerLight = 0;
	if (lighting > 0)
	{
		// 聚光由坡度、光源方向与指针位置共同决定，平坦部分只接住少量有色光。
		pointerLight = intensity * (slope * pow(spot, 4) + rim * 0.5);
		float2 incident = cursor / 40;
		float coverage = saturate(1 - dot(incident, incident) * 0.2);
		float direct = 0.55 * smoothstep(12, 90, sLightColor);
		[branch]
		if (sIce > 0 && intensity * coverage > 0)
		{
			float response = iceLight(at, facet, incident, sIceScale);
			pointerLight *= lerp(1, response, sIce * 0.01 * coverage);
			direct = lerp(direct, (direct + 0.36) * response, sIce * 0.01);
		}
		pointerLight += intensity * direct * coverage * coverage;
		light += length(landing) * 0.13;
		// 朝向光源的坡面接光，背光面变暗；给平滑背景留一段柔和的反光，而非整圈描白。
		float glint = dot(click, lightDir);
		float bounce = dot(click, fillDir) * sFill * 0.01;
		// 折射看合成坡度，聚光看合成高度。相向的波峰即使坡度抵消，交点仍能接光。
		light += saturate(glint) * (0.22 + 0.39 * saturate(glint)) + saturate(bounce) * 0.11;
		light += height * height * (0.22 + 0.16 * saturate(glint));
		shadow += saturate(-glint) * 0.17 + saturate(-height) * 0.10;
		float leading = rcp(1 + dot(cursor, cursor) / 6300);
		light += mState.x * (rim + slope) * (0.12 + 0.64 * leading);
		if (mTravel.z > 0)
		{
			float sweep = (normPos.x + normPos.y * 0.36 + 1.6 - mTravel.z * 3.2);
			light += exp2(-21 * sweep * sweep) * (0.15 + slope * 0.72) * mElastic.w;
		}
	}
	float3 specular = lerp(float3(1, 1, 1), hue(sLightHue), sLightColor * 0.01);
	float3 fillColor = lerp(float3(1, 1, 1), hue(sFillHue), sFillColor * 0.01);
	specular = lerp(specular, fillColor, fill / (0.15 + fill + key));
	float2 reflected = uv0 - displacement * pixel * 0.55;
	float3 environment = blurred(reflected, (100 - sClarity) * 0.07 * scale);
	if (lighting > 1)
	{
		specular = lerp(specular, environment, sAmbient * 0.007 * hasImage);
		float sheen = sIridescence * 0.01 * slope;
		float3 film = hue((normal.x + normal.y + normal.z * 4 + intensity) * 95);
		specular = lerp(specular, film, sheen);
		float2 dx = ddx(displacement);
		float2 dy = ddy(displacement);
		float focus = saturate(1 - abs((1 + dx.x) * (1 + dy.y) - dy.x * dx.y));
		float convergence = saturate(-dx.x - dy.y);
		light += focus * sCaustics * 0.005 * slope * (0.2 + luminance);
		float catchLight = saturate(0.3 + 1.8 * abs(dot(click, lightDir)));
		light += convergence * sCaustics * 0.006 * saturate(dot(click, click) * 4) * catchLight;
		light += sBloom * 0.0015 * slope * key;
		pointerLight += sBloom * 0.0015 * slope * intensity;
	}
	float reflection = saturate(sFresnel * 0.015 * fresnel + sReflection * 0.007 * slope);
	color = lerp(color, environment, reflection);
	// 标题和滚动视口的明暗衬底只改变背景，不对前景文字做二次栅格化。
	float contrast = rectMask(p, mTitle, 5 * scale) * sReadability * 0.005;
	float scroll = max(mScroll.z * saturate(1 - abs(p.y - mScroll.x) / (18 * scale)), mScroll.w * saturate(1 - abs(p.y - mScroll.y) / (18 * scale)));
	if (scroll > 0 && hasImage > 0)
	{
		color = lerp(color, blurred(uv, 6 * scale), scroll);
	}
	float contrastAmount = (contrast + mState.w * 0.07) * (mGlow.w < 0 ? 1 - luminance : luminance);
	if (mGlow.w < 0)
	{
		light += contrastAmount;
	}
	else
	{
		shadow += contrastAmount;
	}
	shadow = saturate(shadow + scroll * 0.28);
	if (mCapsule.z > mCapsule.x)
	{
		float2 h = 0.5 * (mCapsule.zw - mCapsule.xy);
		float label = insideShape(p - mCapsule.xy - h, h, min(h.x, h.y));
		float rimWidth = max(1, scale * 1.1);
		float glassTop = saturate(0.5 - (p.y - mCapsule.y - h.y) / max(1, 2 * h.y));
		light += mState.y * ((0.14 + 0.13 * glassTop) * saturate(label) + 0.36 * saturate(1 - abs(label) / rimWidth));
	}
	light = saturate(light * shine);
	float alpha = lerp(light + shadow * (1 - light), 1, hasImage);
	color = lerp(color * hasImage * (1 - shadow), specular, light);
	if (flightLight.a > 0)
	{
		float amount = 1 - exp2(-1.6 * flightLight.a);
		color = lerp(color, flightLight.rgb / flightLight.a, amount);
		alpha += (1 - alpha) * amount;
	}
	float3 iconLight = 0;
	if (mIcon.z > 0 && mIcon.w > 0)
	{
		// 高亮环落在图标的可见外缘，宽光晕往外扩散。即使没有壁纸纹理也独立合成主色。
		float2 a = (p - mIcon.xy) / mIcon.z;
		float2 toward = clamp((pointer - mIcon.xy) / mIcon.z, -0.65, 0.65);
		float2 offsetGlow = a - toward * 0.20;
		float ring = length(offsetGlow) - 0.54;
		float halo = exp2(-dot(offsetGlow, offsetGlow) * 1.04);
		float opacity = saturate(mIcon.w * (1.08 * halo + 0.52 * exp2(-ring * ring * 14)));
		float3 tint = mGlow.rgb;
		float peak = max(tint.r, max(tint.g, tint.b));
		float low = min(tint.r, min(tint.g, tint.b));
		tint = peak < 0.10 ? float3(0.76, 0.80, 0.88) : saturate((tint - low * 0.26) / max(0.10, peak - low * 0.26));
		// 图标光在曲面的迎光侧更亮，靠近光源中心时收敛，保留白色图标的笔画。
		float2 incident = toward - a;
		float incidence = dot(normal.xy, incident) * rsqrt(0.16 + dot(incident, incident));
		opacity *= 1 - slope * (0.22 - 0.22 * incidence);
		[branch]
		if (sIce > 0 && opacity > 0.001)
		{
			float response = iceLight(at, facet, incident, sIceScale);
			opacity *= lerp(1, response + 0.42 * iceRidge(distances, seeds, at, facet, incident), sIce * 0.01);
		}
		float protect = smoothstep(0, 30, max(sIce, sTint));
		iconLight = tint * opacity * lerp(1, 0.60 + 0.40 * smoothstep(0.02, 0.32, dot(a, a)), protect);
	}
	// 染色层吸收穿透光的互补色，表面仍反射一部分原色。两束光在线性空间相加，按剩余亮度压缩高光。
	[branch]
	if (any(iconLight > 0.001) || pointerLight * shine > 0.001)
	{
		float3 filter = lerp(1, hue(sTintHue), saturate(sTint * (0.01 + 0.004 * slope)));
		float3 transmission = lerp(1, filter * filter, 0.88);
		float3 lightRGB = linearLight(iconLight) + linearLight(saturate(specular * pointerLight * shine));
		float3 energy = lightRGB * transmission;
		float3 base = linearLight(saturate(color));
		float3 glow = energy / (1 + 0.55 * energy);
		color = displayLight(base + (1 - base) * glow);
		alpha += (1 - alpha) * displayLight(max(glow.r, max(glow.g, glow.b)).xxx).x;
	}
	return float4(min(saturate(color), alpha), alpha) * mask;
}
