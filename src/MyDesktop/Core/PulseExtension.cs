using System.Diagnostics;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace MyDesktop.Core;

internal enum PulseExtensionState
{
	Unknown, Installable, Enabled, Disabled, Manual,
}

/// <summary>
/// 只安装格律程序集内固定的扩展。按 Pulse 1.0.62 的本地存储格式做首次安装，
/// 不接管其他包、升级、签名策略或宿主重启。宿主协议变化时保留从文件导入的路径。
/// </summary>
internal static class PulseExtension
{
	public const string FileName = "Partita.PulsePreview.pulse-ext";
	const string Id = "partita.preview";
	const string Library = "Partita.PulsePreview.dll";
	const int RegistryLimit = 64 * 1024;
	static readonly string Store = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Pulse", "extensions");
	static readonly Lazy<Payload> Bundled = new(ReadBundle);
	public static bool Available => typeof(PulseExtension).Assembly.GetManifestResourceInfo(FileName) != null;

	sealed record Payload(string Name, byte[] Manifest, string Revision, byte[] Bytes, string Digest);

	static Stream OpenBundle() => typeof(PulseExtension).Assembly.GetManifestResourceStream(FileName) ?? throw new InvalidDataException();
	static string Hash(byte[] bytes) => Convert.ToHexStringLower(SHA256.HashData(bytes));

	public static void Export(string destination)
	{
		using var source = OpenBundle();
		using var file = new FileStream(destination, FileMode.CreateNew, FileAccess.Write, FileShare.None);
		source.CopyTo(file);
	}

	static Payload ReadBundle()
	{
		using var archive = new ZipArchive(OpenBundle(), ZipArchiveMode.Read);
		byte[] Part(string name, int limit)
		{
			var entry = archive.GetEntry(name) ?? throw new InvalidDataException();
			if (entry.Length <= 0 || entry.Length > limit)
			{
				throw new InvalidDataException();
			}
			using var stream = entry.Open();
			var bytes = new byte[(int)entry.Length];
			stream.ReadExactly(bytes);
			return bytes;
		}
		var metadata = JsonNode.Parse(Part("package.json", 16384))!;
		var manifest = Part("manifest.json", RegistryLimit);
		var spec = JsonNode.Parse(manifest)!;
		var binary = Part(Library, 4 * 1024 * 1024);
		string digest = Hash(binary);
		string revision = Hash(manifest);
		if (archive.Entries.Count != 3 || (string?)metadata["id"] != Id || (string?)metadata["format"] != "pulse-extension-local" ||
				(int?)metadata["formatVersion"] != 2 || revision != (string?)metadata["manifestSha256"] || (string?)spec["id"] != Id ||
				(string?)spec["activation"] != "startup" || spec["resources"] is not JsonArray { Count: 0 } ||
				(string?)spec["native"]?["library"] != Library || (string?)spec["native"]?["architecture"] != "windows-x64" ||
				digest != (string?)spec["native"]?["sha256"] || digest != (string?)metadata["native"]?["sha256"])
		{
			throw new InvalidDataException();
		}
		return new((string)spec["name"]!, manifest, revision, binary, digest);
	}

	public static PulseExtensionState Inspect(string? exe)
	{
		if (!Available || exe == null)
		{
			return PulseExtensionState.Unknown;
		}
		try
		{
			return Supported(exe) ? InspectStore(Store) : PulseExtensionState.Manual;
		}
		catch (Exception)
		{
			return PulseExtensionState.Manual;
		}
	}

	static bool Supported(string exe)
	{
		var info = FileVersionInfo.GetVersionInfo(exe);
		return info is { ProductName: "Pulse", CompanyName: "Pulse Project", ProductVersion: "1.0.62" } && !Environment.IsPrivilegedProcess;
	}

	public static void Install(string exe)
	{
		if (!Supported(exe))
		{
			throw new InvalidOperationException();
		}
		InstallFresh(Store);
	}

	// 仅操作本地普通目录及文件，不跟随重解析点。不把访问失败误判成未安装。
	static bool Exists(string path, bool directory = false)
	{
		try
		{
			var attributes = File.GetAttributes(path);
			if (attributes.HasFlag(FileAttributes.ReparsePoint) || attributes.HasFlag(FileAttributes.Directory) != directory)
			{
				throw new IOException();
			}
			return true;
		}
		catch (Exception ex) when (ex is FileNotFoundException or DirectoryNotFoundException)
		{
			return false;
		}
	}

	static void CheckRoot(string root)
	{
		if (!Path.IsPathFullyQualified(root) || !char.IsAsciiLetter(root[0]) || new DriveInfo(root[..3]).DriveType != DriveType.Fixed)
		{
			throw new IOException();
		}
		for (var current = new DirectoryInfo(root); current != null; current = current.Parent)
		{
			Exists(current.FullName, true);
		}
	}

	static byte[] Read(string path, int limit)
	{
		using var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
		if (file.Length > limit)
		{
			throw new InvalidDataException();
		}
		byte[] data = new byte[(int)file.Length];
		file.ReadExactly(data);
		return data;
	}

	static JsonObject Registry(string root)
	{
		string path = Path.Combine(root, "registry.json");
		if (!Exists(path))
		{
			return new JsonObject { ["formatVersion"] = 1, ["packages"] = new JsonArray() };
		}
		var registry = JsonNode.Parse(Read(path, RegistryLimit), documentOptions: new JsonDocumentOptions { MaxDepth = 4 })!.AsObject();
		if (registry.Count != 2 || (int?)registry["formatVersion"] != 1 || registry["packages"] is not JsonArray { Count: <= 32 } items)
		{
			throw new InvalidDataException();
		}
		var ids = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
		static bool Revision(JsonNode? hash) => (string?)hash is { Length: 64 } value && value.All(char.IsAsciiHexDigit);
		foreach (var item in items)
		{
			if (item is not JsonObject entry || string.IsNullOrEmpty((string?)entry["name"]) || (string?)entry["id"] is not { Length: > 0 } id ||
					!ids.Add(id) || (bool?)entry["enabled"] == null || !Revision(entry["activeRevision"]) ||
					(entry.ContainsKey("previousRevision") && !Revision(entry["previousRevision"])) ||
					entry.Any(kv => kv.Key is not ("name" or "id" or "activeRevision" or "previousRevision" or "enabled")))
			{
				throw new InvalidDataException();
			}
		}
		return registry;
	}

	internal static PulseExtensionState InspectStore(string root)
	{
		CheckRoot(root);
		var package = Bundled.Value;
		var items = Registry(root)["packages"]!.AsArray();
		var entry = items.FirstOrDefault(item => string.Equals((string?)item!["id"], Id, StringComparison.OrdinalIgnoreCase));
		var versions = Path.Combine(root, "versions");
		var binaries = Path.Combine(root, "binaries");
		Exists(versions, true);
		Exists(binaries, true);
		if (entry != null)
		{
			if ((string?)entry["activeRevision"] != package.Revision || (string?)entry["name"] != package.Name ||
					!Matches(versions, package.Revision + ".json", package.Manifest) || !Matches(binaries, package.Digest + ".dll", package.Bytes))
			{
				return PulseExtensionState.Manual;
			}
			return (bool)entry["enabled"]! ? PulseExtensionState.Enabled : PulseExtensionState.Disabled;
		}
		if (items.Count >= 32 || Exists(Path.Combine(root, "signature-policy.json")) || Exists(Path.Combine(versions, package.Revision + ".sig.json")))
		{
			return PulseExtensionState.Manual;
		}
		return PulseExtensionState.Installable;
	}

	static bool Matches(string folder, string name, byte[] data)
	{
		var path = Path.Combine(folder, name);
		return Exists(path) && Read(path, data.Length).AsSpan().SequenceEqual(data);
	}

	// 与宿主共用非阻塞的首字节写锁。先写不可变文件，最后同卷原子发布注册表。
	internal static void InstallFresh(string root)
	{
		if (InspectStore(root) != PulseExtensionState.Installable)
		{
			throw new InvalidOperationException();
		}
		Directory.CreateDirectory(root);
		CheckRoot(root);
		string lockPath = Path.Combine(root, ".registry.lock");
		Exists(lockPath);
		using var gate = new FileStream(lockPath, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.ReadWrite);
		gate.Lock(0, 1);
		if (InspectStore(root) != PulseExtensionState.Installable)
		{
			throw new InvalidOperationException();
		}
		var registry = Registry(root);
		var package = Bundled.Value;
		registry["packages"]!.AsArray().Add(new JsonObject
		{
			["id"] = Id, ["name"] = package.Name, ["enabled"] = true, ["activeRevision"] = package.Revision,
		});
		var bytes = JsonSerializer.SerializeToUtf8Bytes(registry);
		if (bytes.Length > RegistryLimit)
		{
			throw new InvalidDataException();
		}
		Publish(Path.Combine(root, "binaries"), package.Digest + ".dll", package.Bytes);
		Publish(Path.Combine(root, "versions"), package.Revision + ".json", package.Manifest);
		Publish(root, "registry.json", bytes, replace: true);
	}

	static void Publish(string folder, string name, byte[] data, bool replace = false)
	{
		Directory.CreateDirectory(folder);
		Exists(folder, true);
		var target = Path.Combine(folder, name);
		if (Exists(target) && !replace)
		{
			if (!Matches(folder, name, data))
			{
				throw new InvalidDataException();
			}
			return;
		}
		string temp = Path.Combine(folder, Guid.NewGuid().ToString("N") + ".tmp");
		using var output = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None);
		try
		{
			output.Write(data);
			output.Flush(true);
			output.Close();
			File.Move(temp, target, replace);
		}
		finally
		{
			output.Dispose();
			File.Delete(temp);
		}
	}
}
