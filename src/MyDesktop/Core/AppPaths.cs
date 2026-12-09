namespace MyDesktop.Core;

internal static class AppPaths
{
	public const string SettingsFileName = "settings.json";

	/// <summary>
	/// 免费版的配置目录 %APPDATA%\MyDesktop；商店版也用它，1.17、1.18 时放在 LocalState 的除外（见 StoreEdition.ChooseDataDir）。
	/// </summary>
	public static readonly string SharedDataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "MyDesktop");

	static readonly string DefaultDataDir = StoreEdition.IsStore ? StoreEdition.ChooseDataDir(SharedDataDir) : SharedDataDir;

	/// <summary>
	/// 配置与日志所在目录，可通过命令行 --data 指定（便于测试或便携使用）。
	/// </summary>
	public static string DataDir { get; private set; } = DefaultDataDir;

	public static bool IsCustomDataDir => !PathUtil.AreEqual(DataDir, DefaultDataDir);

	public static string SettingsFile => Path.Combine(DataDir, SettingsFileName);

	public static string Desktop => Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);

	public static string CommonDesktop => Environment.GetFolderPath(Environment.SpecialFolder.CommonDesktopDirectory);

	public static void UseDataDir(string directory)
	{
		DataDir = Path.GetFullPath(directory);
	}
}
