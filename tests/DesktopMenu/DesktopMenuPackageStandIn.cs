namespace MyDesktop.Core;

/// <summary>
/// 仅在测试构建中编入，代替真的扩展包：只记下登记着没有，登记成不成功由检查指定。
/// </summary>
internal static class DesktopMenuPackage
{
	public const string PackageName = "MyDesktop.DesktopMenu";

	public static bool CanRegister { get; set; } = true;

	public static bool Registered { get; set; }

	public static bool Register()
	{
		Registered = CanRegister;
		return CanRegister;
	}

	public static void Unregister() => Registered = false;
}
