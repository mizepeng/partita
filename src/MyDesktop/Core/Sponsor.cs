using System.ComponentModel;
using System.Diagnostics;
using MyDesktop.Views;

namespace MyDesktop.Core;

/// <summary>
/// 赞助版身份：商店版（已停售，老用户仍在用）或在「关于」页用爱发电私信里的激活码激活过（见 SponsorLicense）。
/// 两者功能和免费版完全相同，「关于」页换成专属的赞助版卡片，并隐藏「支持作者」入口。
/// </summary>
internal static class Sponsor
{
	/// <summary>
	/// 赞助版在爱发电的商品页，中英文界面都用它，程序里只在这里写一次。
	/// 发布后的旧版本改不了这个网址：商品上架后不能删掉重建，补激活码只在原商品里新建型号；网址变了要发新版。
	/// </summary>
	internal const string PageUrl = "https://ifdian.net/item/30ebd84afd5711f1a25552540083324c";

	public static bool IsActive => StoreEdition.IsStore || SponsorLicense.Current != null;

	/// <summary>
	/// 「支持作者」入口（设置窗口导航栏底部、托盘菜单）和激活卡片的「购买赞助版」：直接打开爱发电的商品页，打不开时把链接显示出来。
	/// </summary>
	public static void OpenPage()
	{
		try
		{
			Process.Start(new ProcessStartInfo(PageUrl) { UseShellExecute = true })?.Dispose();
			Log.Info("已打开爱发电的赞助版商品页");
		}
		catch (Win32Exception ex)
		{
			Log.Warn("打开爱发电的赞助版商品页失败", ex);
			MessageDialog.Show(L.SupportAuthor, L.SponsorPageOpenFailed(PageUrl), L.Ok);
		}
	}
}
