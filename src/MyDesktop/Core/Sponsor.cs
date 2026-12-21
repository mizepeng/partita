using System.ComponentModel;
using System.Diagnostics;
using MyDesktop.Views;

namespace MyDesktop.Core;

/// <summary>
/// 赞助版身份：商店版（已停售，老用户仍在用）或在「关于」页用爱发电私信里的激活码激活过（见 SponsorLicense）。
/// 两者功能和免费版完全相同，只多「关于」页的感谢特效，并隐藏「支持作者」入口。
/// </summary>
internal static class Sponsor
{
	/// <summary>
	/// 官网的赞助版卡片。程序里的「支持作者」只指向官网，由官网链到爱发电，以后换渠道只改官网。
	/// </summary>
	static string PageUrl => L.Current == UiLanguage.Chinese ? "https://mizepeng.github.io/partita/#sponsor" : "https://mizepeng.github.io/partita/en/#sponsor";

	public static bool IsActive => StoreEdition.IsStore || SponsorLicense.Current != null;

	/// <summary>
	/// 「支持作者」入口（设置窗口导航栏底部、托盘菜单）和激活卡片的「购买赞助版」：打开官网的赞助版卡片，打不开时把链接显示出来。
	/// </summary>
	public static void OpenPage()
	{
		var url = PageUrl;
		try
		{
			Process.Start(new ProcessStartInfo(url) { UseShellExecute = true })?.Dispose();
			Log.Info("已打开官网的赞助版介绍");
		}
		catch (Win32Exception ex)
		{
			Log.Warn("打开官网的赞助版介绍失败", ex);
			MessageDialog.Show(L.SupportAuthor, L.SponsorPageOpenFailed(url), L.Ok);
		}
	}
}
