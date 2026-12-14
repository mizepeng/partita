using System.Text.Json;
using System.Text.Json.Serialization;

namespace MyDesktop.Models;

internal sealed class PreviewProviderConverter : JsonConverter<PreviewProvider>
{
	public override PreviewProvider Read(ref Utf8JsonReader reader, Type type, JsonSerializerOptions options)
	{
		if (reader.TokenType is JsonTokenType.StartArray or JsonTokenType.StartObject)
		{
			reader.Skip();
		}
		var name = reader.TokenType == JsonTokenType.String ? reader.GetString()?.Trim() : null;
		if (string.Equals(name, "Pulse", StringComparison.OrdinalIgnoreCase))
		{
			return PreviewProvider.BuiltIn;
		}
		if (reader.TokenType == JsonTokenType.Number && reader.TryGetInt32(out var number))
		{
			return Normalize((PreviewProvider)number);
		}
		return name != null && !name.Contains(',') && Enum.TryParse<PreviewProvider>(name, true, out var value)
				? Normalize(value) : PreviewProvider.None;
	}

	static PreviewProvider Normalize(PreviewProvider value) =>
			(int)value == 6 ? PreviewProvider.BuiltIn : Enum.IsDefined(value) ? value : PreviewProvider.None;

	public override void Write(Utf8JsonWriter writer, PreviewProvider value, JsonSerializerOptions options) =>
			writer.WriteStringValue(value.ToString());
}
