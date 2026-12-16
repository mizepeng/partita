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
public sealed record GlassStyle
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
	[GlassRange(0, 100, 5)]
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

	internal static readonly GlassStyle[] Presets =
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
		return index < 0 ? 8 : index;
	}
}

/// <summary>
/// 预设文件只接受已知的材质参数。设置里的扩展字段异常时仅丢弃该材质，保留布局和图标。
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
		}
		if (strict && (count == 0 || obj.EnumerateObject().Count() != count + 1))
		{
			throw new InvalidDataException();
		}
		return style;
	}

	public override void Write(Utf8JsonWriter writer, GlassStyle value, JsonSerializerOptions options)
	{
		writer.WriteStartObject();
		writer.WriteNumber("Version", 1);
		foreach (var p in GlassStyle.Parameters)
		{
			writer.WriteNumber(p.Name, p.Read(value));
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

public sealed record GlassQuality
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
