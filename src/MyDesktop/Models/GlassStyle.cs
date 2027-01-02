using System.Reflection;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace MyDesktop.Models;

/// <summary>
/// 参数范围同时用于编辑器、导入和旧配置校验。数值为整档，GPU 常量由渲染端换算。
/// </summary>
[AttributeUsage(AttributeTargets.Property)]
internal sealed class GlassRangeAttribute(int min, int max, int step) : Attribute
{
	public int Min => min;
	public int Max => max;
	public int Step => step;
}

internal sealed record GlassParameter(PropertyInfo Property, GlassRangeAttribute Range)
{
	public string Name => Property.Name;
	public int Read(GlassStyle style) => (int)Property.GetValue(style)!;
	public GlassStyle Change(GlassStyle style, int value)
	{
		var copy = style with { };
		Property.SetValue(copy, Math.Clamp(value, Range.Min, Range.Max));
		return copy;
	}
}

[JsonConverter(typeof(GlassStyleConverter))]
public sealed record GlassStyle : SettingsRecord
{
	[GlassRange(-150, 150, 5)]
	public int Refraction { get; init; } = 85;
	[GlassRange(2, 48, 1)]
	public int Width { get; init; } = 18;
	[GlassRange(5, 200, 5)]
	public int Thickness { get; init; } = 100;
	[GlassRange(20, 200, 5)]
	public int Curve { get; init; } = 100;
	[GlassRange(-60, 100, 5)]
	public int Magnify { get; init; } = 0;
	[GlassRange(-60, 100, 5)]
	public int CenterZoom { get; init; }
	[GlassRange(0, 100, 5)]
	public int Compress { get; init; } = 20;
	[GlassRange(0, 70, 1)]
	public int Double { get; init; } = 6;
	[GlassRange(0, 150, 2)]
	public int Caustics { get; init; } = 32;
	[GlassRange(0, 35, 1)]
	public int Dispersion { get; init; } = 8;
	[GlassRange(-1, 64, 1)]
	public int Radius { get; init; } = -1;
	[GlassRange(0, 100, 1)]
	public int Continuity { get; init; } = 30;
	[GlassRange(0, 16, 1)]
	public int Softness { get; init; } = 2;
	[GlassRange(0, 16, 1)]
	public int EdgeBlur { get; init; } = 0;
	[GlassRange(0, 80, 1)]
	public int Grain { get; init; } = 0;
	[GlassRange(0, 100, 1)]
	public int Ice { get; init; } = 0;
	[GlassRange(4, 120, 2)]
	public int IceScale { get; init; } = 28;
	[GlassRange(0, 200, 2)]
	public int Saturation { get; init; } = 112;
	[GlassRange(30, 160, 2)]
	public int Brightness { get; init; } = 100;
	[GlassRange(30, 170, 2)]
	public int Contrast { get; init; } = 100;
	[GlassRange(0, 90, 1)]
	public int Tint { get; init; } = 0;
	[GlassRange(0, 360, 1)]
	public int TintHue { get; init; } = 205;
	[GlassRange(0, 100, 2)]
	public int Iridescence { get; init; } = 6;
	[GlassRange(0, 200, 5)]
	public int Shine { get; init; } = 100;
	[GlassRange(1, 100, 1)]
	public int ShineWidth { get; init; } = 24;
	[GlassRange(0, 360, 1)]
	public int Angle { get; init; } = 230;
	[GlassRange(0, 360, 1)]
	public int LightHue { get; init; } = 34;
	[GlassRange(0, 100, 1)]
	public int LightColor { get; init; } = 12;
	[GlassRange(0, 100, 5)]
	public int Fill { get; init; } = 55;
	[GlassRange(0, 360, 1)]
	public int FillAngle { get; init; } = 50;
	[GlassRange(0, 360, 1)]
	public int FillHue { get; init; } = 202;
	[GlassRange(0, 100, 1)]
	public int FillColor { get; init; } = 18;
	[GlassRange(0, 150, 2)]
	public int Fresnel { get; init; } = 68;
	[GlassRange(0, 100, 1)]
	public int Reflection { get; init; } = 45;
	[GlassRange(0, 100, 1)]
	public int Clarity { get; init; } = 80;
	[GlassRange(0, 150, 2)]
	public int InnerLight { get; init; } = 42;
	[GlassRange(0, 100, 1)]
	public int Ambient { get; init; } = 28;
	[GlassRange(0, 120, 2)]
	public int Bloom { get; init; } = 22;
	[GlassRange(0, 100, 1)]
	public int InnerShadow { get; init; } = 35;
	[GlassRange(0, 100, 1)]
	public int Shadow { get; init; } = 32;
	[GlassRange(0, 20, 1)]
	public int Elevation { get; init; } = 6;
	[GlassRange(1, 30, 1)]
	public int ShadowSoftness { get; init; } = 12;
	[GlassRange(0, 100, 1)]
	public int Occlusion { get; init; } = 30;
	[GlassRange(30, 200, 5)]
	public int Speed { get; init; } = 100;
	[GlassRange(0, 100, 1)]
	public int Elasticity { get; init; } = 55;
	[GlassRange(5, 100, 5)]
	public int Damping { get; init; } = 60;
	[GlassRange(0, 100, 1)]
	public int Inertia { get; init; } = 45;
	[GlassRange(0, 100, 1)]
	public int Deform { get; init; } = 35;
	[GlassRange(10, 100, 5)]
	public int Decay { get; init; } = 60;
	[GlassRange(0, 150, 5)]
	public int Pointer { get; init; } = 80;
	[GlassRange(0, 100, 5)]
	public int Proximity { get; init; } = 65;
	[GlassRange(0, 100, 5)]
	public int Lift { get; init; } = 55;
	[GlassRange(0, 100, 5)]
	public int HoverSweep { get; init; }
	[GlassRange(0, 100, 2)]
	public int Ripple { get; init; } = 64;
	[GlassRange(0, 100, 5)]
	public int Landing { get; init; } = 75;
	[GlassRange(0, 100, 5)]
	public int FlightLight { get; init; } = 70;
	[GlassRange(0, 100, 5)]
	public int ImpactShape { get; init; } = 60;
	[GlassRange(0, 100, 5)]
	public int VelocityResponse { get; init; } = 75;
	[GlassRange(0, 100, 5)]
	public int Fusion { get; init; } = 80;
	[GlassRange(0, 100, 5)]
	public int Tab { get; init; } = 80;
	[GlassRange(0, 100, 5)]
	public int Scroll { get; init; } = 50;
	[GlassRange(0, 100, 5)]
	public int Glow { get; init; } = 55;
	[GlassRange(0, 100, 5)]
	public int Accent { get; init; } = 75;
	[GlassRange(0, 100, 1)]
	public int Readability { get; init; } = 38;
	internal static readonly GlassParameter[] Parameters = typeof(GlassStyle).GetProperties()
			.Where(p => p.GetCustomAttribute<GlassRangeAttribute>() != null)
			.Select(p => new GlassParameter(p, p.GetCustomAttribute<GlassRangeAttribute>()!)).ToArray();

	internal static readonly GlassStyle Standard = new();

	// 日常材质保留原有参数，通透款尽量保留图像的线条和颜色，其余各款分别调整光学、表面和光源。
	internal static readonly GlassStyle[] Presets =
	[
		Standard,
		// 极致通透。薄镜片仅在一圈细边处偏折，中心不柔化、不染色。
		new()
		{
			Softness = 0, Width = 6, Thickness = 50, Refraction = 45, Double = 0, Caustics = 0, Dispersion = 0, Radius = 5,
			Saturation = 100, Brightness = 88, Iridescence = 0, Ambient = 8, Reflection = 10, Clarity = 100, Shine = 65, Shadow = 18, InnerLight = 10,
		},
		// 柔和磨砂。漫射压低底图反差，颗粒和宽高光保留细腻的表面。
		new()
		{
			Softness = 16, EdgeBlur = 4, Grain = 24, Width = 20, Radius = 20, Refraction = 30, Double = 0, Caustics = 0, Dispersion = 0,
			Saturation = 48, Brightness = 114, Contrast = 48, Shine = 60, ShineWidth = 88, Fresnel = 14, Reflection = 6, Clarity = 4, Readability = 90,
		},
		// 厚重水晶。琥珀色厚切面、多重倒影和锐利的内层聚光。
		new()
		{
			Width = 42, Thickness = 180, Curve = 70, Refraction = 115, Compress = 50, Double = 44, Caustics = 108, Dispersion = 23, Radius = 12,
			Softness = 1, Saturation = 80, Brightness = 84, Contrast = 108, Tint = 24, TintHue = 28, Shine = 140, ShineWidth = 12, LightColor = 46,
			InnerLight = 124, InnerShadow = 72, Shadow = 58, Fresnel = 90, Reflection = 36, Clarity = 96, FillHue = 40, FillColor = 48, Readability = 66,
		},
		// 柔软凝胶。饱满的圆角和中央放大配合缓慢回弹。
		new()
		{
			Width = 32, Thickness = 130, Curve = 40, Magnify = 25, CenterZoom = 90, Radius = 32, Continuity = 4, Dispersion = 1,
			Softness = 4, EdgeBlur = 4, Saturation = 84, Contrast = 86, Tint = 26, TintHue = 336, Shine = 125, ShineWidth = 86, Fill = 70,
			InnerLight = 10, InnerShadow = 56, ShadowSoftness = 18, Elevation = 10, Elasticity = 96, Deform = 85, Damping = 30, Inertia = 88, Ripple = 90,
		},
		// 霓虹虹彩。深紫底压住背景，给青紫双色光和薄膜反射留出亮度。
		new()
		{
			Width = 36, Curve = 45, CenterZoom = -35, Radius = 32, Continuity = 80, Softness = 3, Saturation = 110, Brightness = 60, Contrast = 112,
			Tint = 24, TintHue = 266, Iridescence = 96, Shine = 160, ShineWidth = 78, LightHue = 288, LightColor = 76, Fill = 90, FillHue = 172, FillColor = 88,
			InnerLight = 100, Bloom = 100, Pointer = 135, Shadow = 44, Reflection = 20, Fresnel = 24,
		},
		// 深邃黑晶。低饱和暗面只保留清晰的银色双边和局部倒影。
		new()
		{
			Brightness = 32, Contrast = 130, Saturation = 32, Softness = 6, Width = 16, Radius = 10, Dispersion = 0, Iridescence = 0,
			Shine = 130, ShineWidth = 6, LightColor = 0, FillColor = 0, InnerLight = 118, InnerShadow = 72, Ambient = 8, Shadow = 68,
		},
		// 光学玻璃。清晰中央、连续曲面和冷暖双光，限制重影与色散，保留边缘的细节。
		new()
		{
			Width = 29, Thickness = 105, Curve = 60, Refraction = 75, CenterZoom = 60, Compress = 25, Double = 0,
			Caustics = 88, Dispersion = 2, Radius = 30, Continuity = 16, Softness = 0, EdgeBlur = 1, Saturation = 100, Brightness = 74, Contrast = 108,
			Shine = 160, ShineWidth = 62, Angle = 232, LightHue = 188, LightColor = 36, Fill = 90, FillAngle = 60, FillHue = 38, FillColor = 44,
			Fresnel = 48, Reflection = 26, Clarity = 96, InnerLight = 86, Ambient = 18, Bloom = 36, InnerShadow = 72, Shadow = 56, Elevation = 9,
			Readability = 82, Deform = 68, Ripple = 80, Pointer = 110, Proximity = 85, Lift = 75, Tab = 95,
		},
		Standard,
		// 染色玻璃。深海青色滤光，柔化高频细节。
		new()
		{
			Tint = 44, TintHue = 186, Saturation = 80, Brightness = 62, Contrast = 112, Softness = 3, Width = 24, Radius = 16,
			Shine = 95, LightHue = 174, LightColor = 62, FillHue = 198, FillColor = 42, Shadow = 44, Readability = 80,
		},
		// 冰晶玻璃。只用不规则折射和冷光勾出晶面，保留无染色的底图。
		new()
		{
			Ice = 76, IceScale = 6, Grain = 8, Softness = 3, EdgeBlur = 4, Width = 20, Thickness = 95, Dispersion = 3, Double = 0,
			Saturation = 46, Contrast = 78, Brightness = 86, Shine = 120, ShineWidth = 74, LightHue = 192, LightColor = 60, Radius = 18,
			FillHue = 196, Fill = 80, FillColor = 64, Readability = 86,
		},
	];

	// 设置保存的是参数副本。旧版配方仅用于辨认和原有冰晶迁移，明确重选时才套用新版。
	internal static readonly GlassStyle[] LegacyPresets =
	[
		Standard,
		new() { Softness = 0, Width = 10, Thickness = 62, Refraction = 55, Dispersion = 2, Ambient = 10, Shine = 75, Shadow = 16 },
		new() { Softness = 11, EdgeBlur = 3, Grain = 24, Reflection = 18, Clarity = 25, Width = 22, Readability = 70, ShineWidth = 70 },
		new() { Width = 31, Thickness = 165, Double = 36, Caustics = 90, Dispersion = 18, InnerLight = 100, Fresnel = 95, Radius = 24, Shine = 145 },
		new() { Width = 35, Curve = 78, Magnify = 18, CenterZoom = 15, Radius = 31, Continuity = 86, Elasticity = 96, Deform = 85, Damping = 32, Inertia = 88, Ripple = 90 },
		new() { Iridescence = 88, Bloom = 82, Saturation = 150, LightHue = 270, LightColor = 52, FillHue = 175, FillColor = 62, Shine = 138, Pointer = 135, Radius = 20 },
		new() { Brightness = 44, Contrast = 114, Saturation = 70, Softness = 4, Shine = 165, ShineWidth = 10, InnerLight = 108, Shadow = 63, Radius = 14 },
		new() { Width = 27, Thickness = 122, Double = 26, Caustics = 74, Reflection = 67, Fresnel = 90, Shine = 130, Dispersion = 14, Radius = 24, Deform = 68 },
		Standard,
		new() { Tint = 48, TintHue = 197, Saturation = 140, Width = 22, Shadow = 28 },
		new() { Ice = 68, IceScale = 30, Grain = 18, Softness = 3, EdgeBlur = 8, ShineWidth = 65, Radius = 18 },
	];

	// 只插值材质，不混合前后标签的图标、标题或截图。角度走短弧，圆角与目标窗口立即对齐。
	internal GlassStyle BlendFrom(GlassStyle from, float progress)
	{
		if (progress >= 1 || from == this)
		{
			return this;
		}
		var result = this with { };
		float amount = progress * progress * (3 - 2 * progress);
		foreach (var p in Parameters)
		{
			if (p.Name == nameof(Radius))
			{
				continue;
			}
			int start = p.Read(from);
			int delta = p.Read(this) - start;
			if (delta == 0)
			{
				continue;
			}
			bool angle = p.Name is nameof(Angle) or nameof(FillAngle) or nameof(TintHue) or nameof(LightHue) or nameof(FillHue);
			if (angle && Math.Abs(delta) > 180)
			{
				delta -= 360 * Math.Sign(delta);
			}
			int value = start + (int)MathF.Round(delta * amount);
			p.Property.SetValue(result, angle ? (value + 360) % 360 : value);
		}
		return result;
	}

	public static int Match(GlassStyle style)
	{
		int index = Array.IndexOf(Presets, style);
		if (index < 0)
		{
			index = Array.IndexOf(LegacyPresets, style);
		}
		return index < 0 ? 8 : index;
	}

	internal static bool IsLegacy(GlassStyle style)
	{
		int index = Match(style);
		return index != 8 && Presets[index] != style;
	}
}

/// <summary>
/// 预设文件只接受已知的材质参数。设置里不认识的参数和范围以外的数值原样留着，保存时写回去。
/// </summary>
internal sealed class GlassStyleConverter : JsonConverter<GlassStyle>
{
	public override GlassStyle Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options)
	{
		using var doc = JsonDocument.ParseValue(ref reader);
		return Parse(doc.RootElement, false);
	}

	public static GlassStyle Parse(JsonElement obj, bool strict)
	{
		var style = new GlassStyle();
		if (obj.ValueKind != JsonValueKind.Object || !obj.TryGetProperty("Version", out var v) || v.ValueKind != JsonValueKind.Number
				|| !v.TryGetInt32(out int version) || version != 1)
		{
			if (strict)
			{
				throw new InvalidDataException();
			}
			return style;
		}
		int count = 0;
		foreach (var param in GlassStyle.Parameters)
		{
			// 初版把默认扫光 45 写进了每份设置。仅迁移这个旧默认值，保留主动调过的强度。
			bool legacySweep = param.Name == nameof(GlassStyle.HoverSweep) && !obj.TryGetProperty(param.Name, out _);
			if (!obj.TryGetProperty(legacySweep ? "Sweep" : param.Name, out var value))
			{
				continue;
			}
			if (value.ValueKind == JsonValueKind.Number && value.TryGetInt32(out int n) && n >= param.Range.Min && n <= param.Range.Max)
			{
				param.Property.SetValue(style, legacySweep && n == 45 ? 0 : n);
				count++;
			}
			else if (strict)
			{
				throw new InvalidDataException();
			}
			else
			{
				(style.Unknown ??= []).KeepOption(param.Name, value.Clone(), param.Read(style));
			}
		}
		if (strict && (count == 0 || obj.EnumerateObject().Count() != count + 1))
		{
			throw new InvalidDataException();
		}
		foreach (var property in obj.EnumerateObject())
		{
			if (property.Name is not ("Version" or "Sweep") && !GlassStyle.Parameters.Any(p => p.Name == property.Name))
			{
				(style.Unknown ??= [])[property.Name] = property.Value.Clone();
			}
		}
		return style;
	}

	public override void Write(Utf8JsonWriter writer, GlassStyle value, JsonSerializerOptions options)
	{
		writer.WriteStartObject();
		writer.WriteNumber("Version", 1);
		foreach (var p in GlassStyle.Parameters)
		{
			int number = p.Read(value);
			if (value.Unknown?.WritesOwn(p.Name, number) != false)
			{
				writer.WriteNumber(p.Name, number);
			}
		}
		foreach (var (name, unknown) in value.Unknown ?? [])
		{
			writer.WritePropertyName(name);
			unknown.WriteTo(writer);
		}
		writer.WriteEndObject();
	}
}

/// <summary>
/// 仅用于设置模型的可选扩展属性。局部类型错误时保留旧版布局，使用该字段的默认值。
/// </summary>
internal sealed class GlassFieldConverter<T> : JsonConverter<T>
{
	public override T? Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options)
	{
		using var document = JsonDocument.ParseValue(ref reader);
		try
		{
			return document.RootElement.Deserialize<T>(options);
		}
		catch (JsonException)
		{
			return default;
		}
	}

	public override void Write(Utf8JsonWriter writer, T value, JsonSerializerOptions options) => JsonSerializer.Serialize(writer, value, options);
}

public sealed record GlassQuality : SettingsRecord
{
	public int Percent { get; init; } = 100;
	public int Fps { get; init; } = 60;
	public int Samples { get; init; } = 2;
	public int Antialias { get; init; } = 1;
	public int Lighting { get; init; } = 2;
	public int Motion { get; init; } = 2;
	public int Fullscreen { get; init; } = 1;
	public int Saver { get; init; } = 1;
	public bool FollowTransparency { get; init; } = true;

	internal static readonly int[] Sizes = [50, 75, 100, 125, 150, 200];
	internal static readonly int[] Rates = [0, 30, 60, 90, 120, 144, 165, 240];
	internal static readonly GlassQuality Standard = new();
	internal static readonly GlassQuality[] Levels =
	[
		new() { Percent = 75, Samples = 0, Antialias = 0, Motion = 1, Lighting = 1 },
		Standard,
		new() { Percent = 125, Fps = 120, Samples = 2, Antialias = 2 },
		new() { Percent = 150, Fps = 0, Samples = 2, Antialias = 3 },
	];

	public GlassQuality Validated() => this with
	{
		Percent = Sizes.Contains(Percent) ? Percent : 100, Fps = Rates.Contains(Fps) ? Fps : 60,
		Samples = Math.Clamp(Samples, 0, 2), Antialias = Math.Clamp(Antialias, 0, 3),
		Lighting = Math.Clamp(Lighting, 0, 2), Motion = Math.Clamp(Motion, 0, 2), Fullscreen = Math.Clamp(Fullscreen, 0, 2),
		Saver = Math.Clamp(Saver, 0, 2),
	};
}
