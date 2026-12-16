using System.Formats.Tar;
using System.IO.Compression;

namespace MyDesktop.Core;

internal sealed partial class PreviewArchive
{
	// 系统工具在某些本地代码页会跳过表情等 Unicode 名称。普通 TAR 只读目录头并跳过成员内容。
	// 仅对已有的 GZip 路径尝试有界流式读取。编码不明、特殊变体或超过读取预算时仍交给系统工具。
	static PreviewResult? TryTar(Stream file, bool gzip, long deadline)
	{
		if (file.Length < (gzip ? 2 : 512) || gzip && file.Length > TarIndexStream.Limit)
		{
			return null;
		}
		try
		{
			file.Position = 0;
			using var compressed = gzip ? new GZipStream(file, CompressionMode.Decompress, leaveOpen: true) : null;
			using var input = new TarIndexStream(compressed ?? file, deadline);
			using var reader = new TarReader(input, leaveOpen: true);
			var entries = new List<PreviewEntry>();
			int remaining = MaxListingChars;
			bool partial = false;
			while (reader.GetNextEntry(copyData: false) is { } entry)
			{
				if (entry.EntryType == TarEntryType.GlobalExtendedAttributes)
				{
					continue;
				}
				var name = entry.Name;
				// 对旧代码页文件保留原有路径，不把替换字符当成真实文件名。
				if (name.Contains('\uFFFD') || name.Contains('\0'))
				{
					return null;
				}
				if (entries.Count == PreviewProtocol.MaxRows || (remaining -= name.Length + 2) < 0)
				{
					partial = true;
					break;
				}
				if (name.Length is 0 or > 512)
				{
					partial = true;
					continue;
				}
				entries.Add(new(name.Replace('\r', ' ').Replace('\n', ' '), entry.EntryType == TarEntryType.Directory || name.EndsWith('/'), null));
			}
			return new PreviewResult(PreviewKind.Archive, partial ? PreviewStatus.Partial : PreviewStatus.Complete) { Entries = entries.ToArray() };
		}
		catch (Exception ex) when (ex is IOException or InvalidDataException or NotSupportedException or ArgumentException or OverflowException or FormatException)
		{
			return null;
		}
	}

	// 在 TarReader 分配 PAX 或 GNU 扩展头的缓冲区前核实字段和长度。包内路径永远只作为清单文字。
	sealed class TarIndexStream(Stream source, long deadline) : Stream
	{
		internal const int Limit = 1024 * 1024;
		int _remaining = Limit;
		long _nextHeader;

		public override bool CanRead => true;
		public override bool CanSeek => source.CanSeek;
		public override bool CanWrite => false;
		public override long Length => source.Length;
		public override long Position { get => source.Position; set => source.Position = value; }
		public override long Seek(long offset, SeekOrigin origin) => source.Seek(offset, origin);
		public override void Flush() { }
		public override void SetLength(long value) => throw new NotSupportedException();
		public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
		public override int Read(byte[] buffer, int offset, int count) => Read(buffer.AsSpan(offset, count));

		public override int Read(Span<byte> buffer)
		{
			if (buffer.IsEmpty)
			{
				return 0;
			}
			long offset = CanSeek ? Position : Limit - _remaining;
			if (Environment.TickCount64 >= deadline || buffer.Length > _remaining || offset > _nextHeader
					|| (offset < _nextHeader && buffer.Length > _nextHeader - offset))
			{
				throw new InvalidDataException();
			}
			source.ReadExactly(buffer);
			_remaining -= buffer.Length;
			if (offset == _nextHeader)
			{
				if (buffer.Length != 512)
				{
					throw new InvalidDataException();
				}
				if (!buffer.ContainsAnyExcept((byte)0))
				{
					return buffer.Length;
				}
				// TAR 头为 512 字节，计算校验和时把 148～155 字节当作空格。成员内容向上对齐到下一块。
				long sum = 0;
				for (int i = 0; i < 512; i++)
				{
					sum += i is >= 148 and < 156 ? 32 : buffer[i];
				}
				long size = Octal(buffer.Slice(124, 12));
				_nextHeader = checked(offset + 512 + (size + 511) / 512 * 512);
				bool metadata = buffer[156] is (byte)'x' or (byte)'g' or (byte)'L' or (byte)'K';
				if (sum != Octal(buffer.Slice(148, 8)) || CanSeek && _nextHeader > Length || metadata && size > Math.Min(65536, _remaining))
				{
					throw new InvalidDataException();
				}
			}
			return buffer.Length;
		}

		static long Octal(ReadOnlySpan<byte> field)
		{
			long value = 0;
			foreach (byte digit in field.Trim("\0 "u8))
			{
				if (digit is < (byte)'0' or > (byte)'7')
				{
					throw new InvalidDataException();
				}
				value = value * 8 + (digit - '0');
			}
			return value;
		}
	}
}
