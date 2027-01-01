using System.Text.Json;
using System.Text.Json.Serialization;

namespace MyDesktop.Models;

/// <summary>
/// 旧版的自动选择和编号换成现在的工具。不认识的当作没有选，原来写的值留着，保存时写回去（见 UnknownOption）。
/// </summary>
internal sealed class PreviewProviderConverter : JsonConverter<PreviewProvider>
{
	public override bool HandleNull => true;

	public override PreviewProvider Read(ref Utf8JsonReader reader, Type type, JsonSerializerOptions options)
	{
		var raw = JsonElement.ParseValue(ref reader);
		var name = raw.ValueKind == JsonValueKind.String ? raw.GetString()?.Trim() : null;
		if (string.Equals(name, "Auto", StringComparison.OrdinalIgnoreCase))
		{
			return PreviewProvider.BuiltIn;
		}
		if (raw.ValueKind == JsonValueKind.Number && raw.TryGetInt32(out int number) && Known((PreviewProvider)number) is { } numbered)
		{
			return numbered;
		}
		if (name != null && !name.Contains(',') && Enum.TryParse<PreviewProvider>(name, true, out var value) && Known(value) is { } named)
		{
			return named;
		}
		UnknownOption.Report(raw, true);
		return PreviewProvider.None;
	}

	static PreviewProvider? Known(PreviewProvider value) => (int)value == 1 ? PreviewProvider.BuiltIn : Enum.IsDefined(value) ? value : null;

	public override void Write(Utf8JsonWriter writer, PreviewProvider value, JsonSerializerOptions options) =>
			writer.WriteStringValue(value.ToString());
}
