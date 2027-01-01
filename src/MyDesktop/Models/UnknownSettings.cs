using System.Text.Json;
using System.Text.Json.Serialization;
using System.Text.Json.Serialization.Metadata;

namespace MyDesktop.Models;

/// <summary>
/// 一层设置里这个版本不认识的内容。经典版和 Rust 版共用一份 settings.json（约定见 docs/dev/requirements/20270101-rust-release/contract.md），
/// 另一版写的字段和选项值都原样留着，保存时写回去。
/// </summary>
internal sealed class UnknownFields : Dictionary<string, JsonElement>
{
	/// <summary>
	/// 认识的选项、不认识的值：读的时候改用的值。
	/// </summary>
	readonly Dictionary<string, object?> _fallbacks = [];

	/// <summary>
	/// 选项的值不认识，先当成 <paramref name="fallback"/> 用，原来的值留着。
	/// </summary>
	public void KeepOption(string name, JsonElement raw, object? fallback)
	{
		this[name] = raw;
		_fallbacks[name] = fallback;
	}

	/// <summary>
	/// 保存时写不写这个版本自己的值。用户没改过这一项时不写，由留着的原值代替。
	/// </summary>
	public bool WritesOwn(string name, object? value)
	{
		if (!_fallbacks.TryGetValue(name, out var fallback))
		{
			return true;
		}
		if (Equals(fallback, value))
		{
			return false;
		}
		DropOption(name);
		return true;
	}

	/// <summary>
	/// 用户改了这一项，原来的值不再写回去。
	/// </summary>
	public void DropOption(string name)
	{
		if (_fallbacks.Remove(name))
		{
			Remove(name);
		}
	}
}

/// <summary>
/// 设置里的一层。不公开 Unknown：导出对照数据的程序按公开属性逐个填值，不该碰它。
/// </summary>
public abstract class SettingsNode
{
	[JsonInclude]
	[JsonExtensionData]
	internal UnknownFields? Unknown { get; set; }
}

/// <summary>
/// 用记录写的一层。比较相等时不看 Unknown：带着另一版参数的材质、画质照样认得出是哪个预设。
/// </summary>
public abstract record SettingsRecord
{
	[JsonInclude]
	[JsonExtensionData]
	internal UnknownFields? Unknown { get; set; }

	public virtual bool Equals(SettingsRecord? other) => other is not null && EqualityContract == other.EqualityContract;

	public override int GetHashCode() => EqualityContract.GetHashCode();
}

/// <summary>
/// 读选项时遇到不认识的值，转换器先放在这里，紧接着的赋值再把它交给所在的那一层。
/// 直接抛异常的话，整份配置都会被当成损坏。
/// </summary>
internal static class UnknownOption
{
	[ThreadStatic]
	static (JsonElement Raw, bool Assigns)? _pending;

	/// <param name="raw">配置里写的值。</param>
	/// <param name="assigns">转换器自己给了代替的值；否则这一项保持没有写时的默认值。</param>
	public static void Report(JsonElement raw, bool assigns = false) => _pending = (raw, assigns);

	public static (JsonElement Raw, bool Assigns)? Take()
	{
		var pending = _pending;
		_pending = null;
		return pending;
	}

	/// <summary>
	/// 让 SettingsNode、SettingsRecord 里的选项保留不认识的值，用在 DefaultJsonTypeInfoResolver 上。
	/// </summary>
	public static void KeepIn(JsonTypeInfo type)
	{
		if (type.Kind != JsonTypeInfoKind.Object || !(type.Type.IsAssignableTo(typeof(SettingsNode)) || type.Type.IsAssignableTo(typeof(SettingsRecord))))
		{
			return;
		}
		foreach (var property in type.Properties)
		{
			if (!(Nullable.GetUnderlyingType(property.PropertyType) ?? property.PropertyType).IsEnum || property.Get is not { } get || property.Set is not { } set)
			{
				continue;
			}
			var name = property.Name;
			property.Set = (target, value) =>
			{
				var unknown = Take();
				if (unknown is not { Assigns: false })
				{
					set(target, value);
				}
				if (unknown is { } found)
				{
					Fields(target, true)!.KeepOption(name, found.Raw, get(target));
				}
			};
			var should = property.ShouldSerialize;
			property.ShouldSerialize = (target, value) => Fields(target)?.WritesOwn(name, value) != false && should?.Invoke(target, value) != false;
		}
	}

	static UnknownFields? Fields(object target, bool create = false)
	{
		if (target is SettingsNode node)
		{
			return create ? node.Unknown ??= [] : node.Unknown;
		}
		var record = (SettingsRecord)target;
		return create ? record.Unknown ??= [] : record.Unknown;
	}
}

/// <summary>
/// 选项按名称读写，和 JsonStringEnumConverter 写出来的一样。不认识的名称、范围以外的数字和类型不对的值交给 UnknownOption。
/// </summary>
internal sealed class OptionConverterFactory : JsonConverterFactory
{
	public override bool CanConvert(Type type) => type.IsEnum;

	public override JsonConverter CreateConverter(Type type, JsonSerializerOptions options) =>
			(JsonConverter)Activator.CreateInstance(typeof(OptionConverter<>).MakeGenericType(type))!;

	sealed class OptionConverter<T> : JsonConverter<T> where T : struct, Enum
	{
		public override bool HandleNull => true;

		public override T Read(ref Utf8JsonReader reader, Type type, JsonSerializerOptions options)
		{
			var raw = JsonElement.ParseValue(ref reader);
			if (raw.ValueKind == JsonValueKind.String && raw.GetString() is { } name && !name.Contains(',') && Enum.TryParse<T>(name, true, out var value) && Enum.IsDefined(value))
			{
				return value;
			}
			if (raw.ValueKind == JsonValueKind.Number && raw.TryGetInt32(out int number) && Enum.IsDefined(typeof(T), number))
			{
				return (T)Enum.ToObject(typeof(T), number);
			}
			UnknownOption.Report(raw);
			return default;
		}

		public override void Write(Utf8JsonWriter writer, T value, JsonSerializerOptions options) => writer.WriteStringValue(value.ToString());
	}
}
