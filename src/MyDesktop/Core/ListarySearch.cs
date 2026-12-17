using System.Buffers.Binary;
using System.Net;
using System.Net.Http;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace MyDesktop.Core;

/// <summary>
/// Listary V7 本机 HTTP API。按已验证的进程识别端口，不猜默认端口，不修改客户端选项。
/// </summary>
internal static class ListarySearch
{
	const int Loopback = 0x0100007f;
	const int Listeners = 3;
	const int Connections = 4;
	const int Established = 5;

	[DllImport("iphlpapi.dll")]
	static extern uint GetExtendedTcpTable([Out] byte[]? table, ref int size, bool sort, int family, int tableClass, uint reserved);

	// MIB_TCPTABLE_OWNER_PID 中的两个端口使用网络字节序。连接建立后再核对服务端四元组，消除端口被复用的窗口。
	internal static int ListeningPort(int pid, int remotePort = 0)
	{
		int size = 0;
		for (int retry = 0; retry < 3; retry++)
		{
			if (size is < 0 or > 16777216)
			{
				return 0;
			}
			var table = size == 0 ? null : new byte[size];
			uint status = GetExtendedTcpTable(table, ref size, false, 2, remotePort == 0 ? Listeners : Connections, 0);
			if (status == 122)
			{
				continue;
			}
			if (status != 0 || table == null || size < 4)
			{
				return 0;
			}
			int found = 0;
			int count = BitConverter.ToInt32(table);
			for (int i = 0, p = 4; i < count && p <= size - 24; i++, p += 24)
			{
				if (BitConverter.ToInt32(table, p + 20) != pid || BitConverter.ToInt32(table, p + 4) != Loopback
						|| remotePort != 0 && BitConverter.ToInt32(table, p) != Established)
				{
					continue;
				}
				if (remotePort != 0 && (BitConverter.ToInt32(table, p + 12) != Loopback || BinaryPrimitives.ReadUInt16BigEndian(table.AsSpan(p + 16)) != remotePort))
				{
					continue;
				}
				int port = BinaryPrimitives.ReadUInt16BigEndian(table.AsSpan(p + 8));
				if (found != 0 && port != found)
				{
					return 0;
				}
				found = port;
			}
			return found;
		}
		return 0;
	}

	public static async Task<SearchBatch> QueryAsync(SearchEndpoint endpoint, string query, CancellationToken token)
	{
		using var handler = new SocketsHttpHandler
		{
			UseProxy = false,
			AllowAutoRedirect = false,
			UseCookies = false,
			MaxResponseHeadersLength = 16,
			ConnectCallback = async (_, ct) =>
			{
				var socket = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp);
				try
				{
					await socket.ConnectAsync(IPAddress.Loopback, endpoint.Port, ct);
					if (socket.LocalEndPoint is not IPEndPoint local || ListeningPort(endpoint.Pid, local.Port) != endpoint.Port || !endpoint.Alive())
					{
						throw new IOException();
					}
					token.ThrowIfCancellationRequested();
					return new NetworkStream(socket, ownsSocket: true);
				}
				catch
				{
					socket.Dispose();
					throw;
				}
			},
		};
		using var client = new HttpClient(handler) { MaxResponseContentBufferSize = FileSearch.MaxBytes };
		using var content = new ByteArrayContent(JsonSerializer.SerializeToUtf8Bytes(new { query, limit = FileSearch.Limit, offset = 0, types = new[] { "file" } }));
		content.Headers.ContentType = new("application/json");
		using var request = new HttpRequestMessage(HttpMethod.Post, $"http://127.0.0.1:{endpoint.Port}/api/v1/search") { Content = content };
		request.Headers.ConnectionClose = true;
		using var response = await client.SendAsync(request, token);
		if (response.StatusCode != HttpStatusCode.OK || !string.Equals(response.Content.Headers.ContentType?.MediaType, "application/json", StringComparison.OrdinalIgnoreCase))
		{
			throw new InvalidDataException();
		}
		return Decode(await response.Content.ReadAsByteArrayAsync(token), query);
	}

	internal static SearchBatch Decode(byte[] bytes, string query)
	{
		using var json = JsonDocument.Parse(bytes, new() { MaxDepth = 12 });
		var root = json.RootElement;
		if (!root.GetProperty("ok").GetBoolean())
		{
			throw new InvalidDataException();
		}
		var data = root.GetProperty("data");
		var results = data.GetProperty("results");
		int count = results.GetArrayLength();
		int total = data.GetProperty("total").GetInt32();
		if (count > FileSearch.Limit || total < count || data.GetProperty("query").GetString() != query || data.GetProperty("offset").GetInt32() != 0)
		{
			throw new InvalidDataException();
		}
		var batch = new SearchBatch([], total > count);
		foreach (var row in results.EnumerateArray())
		{
			if (row.GetProperty("type").GetString() != "file" || row.GetProperty("path").GetString() is not string path
					|| !string.Equals(row.GetProperty("name").GetString(), Path.GetFileName(path), StringComparison.OrdinalIgnoreCase))
			{
				continue;
			}
			DateTime? modified = row.TryGetProperty("modified_at", out var value) && value.ValueKind == JsonValueKind.String && value.TryGetDateTimeOffset(out var time)
					? time.UtcDateTime : null;
			batch.Files.Add(new(path, modified));
		}
		return batch;
	}
}
