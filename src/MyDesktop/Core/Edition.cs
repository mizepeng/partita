namespace MyDesktop.Core;

/// <summary>
/// 格律的两个版本：经典版（本程序，WPF）和 Rust 版。装在同一个位置，同时只有一个，共用配置。
/// 名称、版本号、交接步骤等约定见 docs/dev/requirements/20270101-rust-release/contract.md，两边要一起改。
/// </summary>
internal enum Edition
{
	Classic,
	Rust,
}

/// <summary>
/// 两个版本的编号和名称规则。
/// </summary>
internal static class Editions
{
	/// <summary>
	/// 本程序是哪一版。
	/// </summary>
	public const Edition Mine = Edition.Classic;

	/// <summary>
	/// 主版本号就能分出是哪一版：1 是经典版，2 和以上是 Rust 版。
	/// </summary>
	public static Edition Of(Version version) => version.Major < 2 ? Edition.Classic : Edition.Rust;

	/// <summary>
	/// 写在 switch.json 里的代号。
	/// </summary>
	public static string Code(Edition edition) => edition switch
	{
		Edition.Classic => "classic",
		Edition.Rust => "rust",
	};

	public static Edition? FromCode(string? code) => Enum.GetValues<Edition>().Cast<Edition?>().FirstOrDefault(edition => Code(edition!.Value) == code);

	/// <summary>
	/// 安装包版本信息里的产品名称，防止同一张证书签的另一版冒充。
	/// </summary>
	public static string ProductName(Edition edition) => edition switch
	{
		Edition.Classic => "Partita",
		Edition.Rust => "Partita Rust",
	};

	/// <summary>
	/// 在线安装包的文件名。
	/// </summary>
	public static string InstallerName(Edition edition, Version version) => InstallerPrefix(edition) + version.ToString(3) + ".exe";

	public static string InstallerPrefix(Edition edition) => edition switch
	{
		Edition.Classic => "Partita-Setup-",
		Edition.Rust => "Partita-Rust-Setup-",
	};

	/// <summary>
	/// 只认三段、没有多余的零的版本号，其他写法返回 null。
	/// </summary>
	public static Version? ParseNumber(string? text) => Version.TryParse(text, out var version) && version.Build >= 0 && version.ToString(3) == text ? version : null;
}
