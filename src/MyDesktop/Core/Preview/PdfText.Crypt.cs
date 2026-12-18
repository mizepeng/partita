using System.Security.Cryptography;

namespace MyDesktop.Core;

/// <summary>
/// 标准安全处理器，只支持空的用户密码：需要密码才能打开的文件系统渲染器本来就打不开。
/// 覆盖 RC4（R2～R4）、AES-128（AESV2）和 AES-256（R5、R6）。
/// </summary>
internal sealed class PdfCrypt
{
	enum Method
	{
		None, Rc4, Aes128, Aes256,
	}

	static readonly byte[] Padding =
	[
		0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
		0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
	];

	readonly byte[] _key;
	readonly Method _streams;
	readonly Method _strings;

	PdfCrypt(byte[] key, Method streams, Method strings)
	{
		_key = key;
		_streams = streams;
		_strings = strings;
	}

	public static PdfCrypt? Create(PdfDict encrypt, PdfArray? ids, PdfFile file)
	{
		if (file.Name(encrypt.Get("Filter")) != "Standard")
		{
			return null;
		}
		int version = (int)(file.Number(encrypt.Get("V")) ?? 0);
		int revision = (int)(file.Number(encrypt.Get("R")) ?? 2);
		byte[] owner = (file.Resolve(encrypt.Get("O")) as PdfString)?.Bytes ?? [];
		byte[] user = (file.Resolve(encrypt.Get("U")) as PdfString)?.Bytes ?? [];
		int permissions = unchecked((int)(long)(file.Number(encrypt.Get("P")) ?? 0));
		int bits = (int)(file.Number(encrypt.Get("Length")) ?? (version >= 4 ? 128 : 40));
		// 少数生成器把长度写成字节数。
		if (bits is > 0 and <= 16)
		{
			bits *= 8;
		}
		bool metadata = file.Resolve(encrypt.Get("EncryptMetadata")) is not false;
		byte[] id = (ids is { Count: > 0 } ? file.Resolve(ids[0]) as PdfString : null)?.Bytes ?? [];
		Method Filter(string key)
		{
			if (version < 4)
			{
				return Method.Rc4;
			}
			string name = file.Name(encrypt.Get(key)) ?? "Identity";
			if (name == "Identity")
			{
				return Method.None;
			}
			var filter = file.Dict(file.Dict(encrypt.Get("CF"))?.Get(name));
			return file.Name(filter?.Get("CFM")) switch
			{
				"V2" => Method.Rc4,
				"AESV2" => Method.Aes128,
				"AESV3" => Method.Aes256,
				_ => Method.None,
			};
		}
		var streams = Filter("StmF");
		var strings = Filter("StrF");
		if (revision >= 5)
		{
			if (user.Length < 48 || (file.Resolve(encrypt.Get("UE")) as PdfString)?.Bytes is not { Length: >= 32 } wrapped)
			{
				return null;
			}
			var check = user.AsSpan(32, 8).ToArray();
			byte[] expected = revision == 5 ? SHA256.HashData(check) : Hardened([], check, []);
			if (!expected.AsSpan().SequenceEqual(user.AsSpan(0, 32)))
			{
				return null;
			}
			var salt = user.AsSpan(40, 8).ToArray();
			byte[] hash = revision == 5 ? SHA256.HashData(salt) : Hardened([], salt, []);
			using var aes = Aes.Create();
			aes.Key = hash;
			return new PdfCrypt(aes.DecryptCbc(wrapped.AsSpan(0, 32), new byte[16], PaddingMode.None), streams, strings);
		}
		int length = revision == 2 ? 5 : Math.Clamp(bits / 8, 5, 16);
		var input = new List<byte>(Padding);
		input.AddRange(owner.Take(32));
		input.AddRange(BitConverter.GetBytes(permissions));
		input.AddRange(id);
		if (revision >= 4 && !metadata)
		{
			input.AddRange([0xFF, 0xFF, 0xFF, 0xFF]);
		}
		byte[] digest = MD5.HashData(input.ToArray());
		if (revision >= 3)
		{
			for (int i = 0; i < 50; i++)
			{
				digest = MD5.HashData(digest.AsSpan(0, length));
			}
		}
		var key = digest.AsSpan(0, length).ToArray();
		return UserMatches(key, user, revision, id) ? new PdfCrypt(key, streams, strings) : null;
	}

	// 用空密码算出的密钥核对 U 值（ISO 32000-1 算法 6），对不上说明设了打开密码。
	static bool UserMatches(byte[] key, byte[] user, int revision, byte[] id)
	{
		if (revision == 2)
		{
			return user.Length >= 32 && Rc4(key, Padding).AsSpan().SequenceEqual(user.AsSpan(0, 32));
		}
		var value = Rc4(key, MD5.HashData([.. Padding, .. id]));
		for (byte round = 1; round <= 19; round++)
		{
			value = Rc4(key.Select(k => (byte)(k ^ round)).ToArray(), value);
		}
		return user.Length >= 16 && value.AsSpan(0, 16).SequenceEqual(user.AsSpan(0, 16));
	}

	// R6 的密钥派生（ISO 32000-2 算法 2.B）。
	static byte[] Hardened(byte[] password, byte[] salt, byte[] extra)
	{
		byte[] key = SHA256.HashData([.. password, .. salt, .. extra]);
		using var aes = Aes.Create();
		byte[] last = [];
		for (int round = 0; round < 64 || last[^1] > round - 32; round++)
		{
			var block = new List<byte>();
			for (int i = 0; i < 64; i++)
			{
				block.AddRange(password);
				block.AddRange(key);
				block.AddRange(extra);
			}
			aes.Key = key.AsSpan(0, 16).ToArray();
			last = aes.EncryptCbc(block.ToArray(), key.AsSpan(16, 16), PaddingMode.None);
			int sum = 0;
			for (int i = 0; i < 16; i++)
			{
				sum += last[i];
			}
			key = (sum % 3) switch
			{
				0 => SHA256.HashData(last),
				1 => SHA384.HashData(last),
				_ => SHA512.HashData(last),
			};
		}
		return key.AsSpan(0, 32).ToArray();
	}

	public byte[] Decrypt(byte[] data, PdfRef owner, bool identity) => identity ? data : Apply(_streams, data, owner);

	public void DecryptStrings(object? value, PdfRef owner, int depth)
	{
		if (_strings == Method.None || depth > 32)
		{
			return;
		}
		switch (value)
		{
			case PdfString text:
				text.Bytes = Apply(_strings, text.Bytes, owner);
				break;
			case PdfDict dict:
				foreach (var item in dict.Values)
				{
					DecryptStrings(item, owner, depth + 1);
				}
				break;
			case PdfArray array:
				foreach (var item in array)
				{
					DecryptStrings(item, owner, depth + 1);
				}
				break;
		}
	}

	byte[] Apply(Method method, byte[] data, PdfRef owner)
	{
		if (method == Method.None)
		{
			return data;
		}
		byte[] key = _key;
		if (method != Method.Aes256)
		{
			byte[] salted = [.. _key, (byte)owner.Number, (byte)(owner.Number >> 8), (byte)(owner.Number >> 16), (byte)owner.Generation,
					(byte)(owner.Generation >> 8), .. (method == Method.Aes128 ? "sAlT"u8.ToArray() : [])];
			key = MD5.HashData(salted).AsSpan(0, Math.Min(_key.Length + 5, 16)).ToArray();
		}
		if (method == Method.Rc4)
		{
			return Rc4(key, data);
		}
		if (data.Length < 32)
		{
			return [];
		}
		using var aes = Aes.Create();
		aes.Key = key;
		int length = (data.Length - 16) / 16 * 16;
		var plain = aes.DecryptCbc(data.AsSpan(16, length), data.AsSpan(0, 16), PaddingMode.None);
		int pad = plain.Length > 0 ? plain[^1] : 0;
		return pad is >= 1 and <= 16 && pad <= plain.Length ? plain.AsSpan(0, plain.Length - pad).ToArray() : plain;
	}

	static byte[] Rc4(byte[] key, byte[] data)
	{
		var state = new byte[256];
		for (int i = 0; i < 256; i++)
		{
			state[i] = (byte)i;
		}
		for (int i = 0, j = 0; i < 256; i++)
		{
			j = (j + state[i] + key[i % key.Length]) & 255;
			(state[i], state[j]) = (state[j], state[i]);
		}
		var output = new byte[data.Length];
		for (int n = 0, i = 0, j = 0; n < data.Length; n++)
		{
			i = (i + 1) & 255;
			j = (j + state[i]) & 255;
			(state[i], state[j]) = (state[j], state[i]);
			output[n] = (byte)(data[n] ^ state[(state[i] + state[j]) & 255]);
		}
		return output;
	}
}
