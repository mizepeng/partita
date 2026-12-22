namespace MyDesktop.Core;

/// <summary>
/// 赞助版：「支持作者」入口和「关于」页激活卡片的文字。
/// </summary>
internal static partial class L
{
	/// <summary>
	/// 设置窗口导航栏底部的入口，点了打开爱发电的赞助版商品页。
	/// </summary>
	public static string SupportAuthor => T("支持作者", "Support the author");

	public static string SupportAuthorTip => T($"赞助版和免费版是同一个程序，功能完全一样。喜欢{ProductName}的话，可以在爱发电购买赞助版支持作者，"
			+ "付款后用私信里的激活码在「关于」页解锁专属的感谢特效。",
			$"The supporter edition is the same app as the free edition, with exactly the same features. If you like {ProductName}, "
			+ "you can support the author by buying it on Afdian, then use the activation code from your Afdian message on the About page "
			+ "to unlock a special thank-you effect.");

	/// <summary>
	/// 托盘菜单里打开爱发电赞助版商品页的一项。
	/// </summary>
	public static string SupportAuthorMenu => T("支持作者（赞助版）…", "Support the author (supporter edition)…");

	public static string SponsorPageOpenFailed(string url) => T($"没能打开浏览器，可以手动打开下面的链接：\n\n{url}", $"Couldn't open the browser. You can open this link yourself:\n\n{url}");

	public static string ActivateSponsorTitle => T("激活赞助版", "Activate supporter edition");

	public static string ActivateSponsorHint => T("在爱发电私信里复制激活码，粘贴到这里。激活不需要联网，不限电脑台数。",
			"Copy the activation code from your Afdian message and paste it here. Activation works offline and on as many PCs as you like.");

	public static string ActivateSponsorPlaceholder => T("粘贴激活码", "Paste activation code");

	public static string ActivateSponsorButton => T("激活", "Activate");

	public static string BuySponsorLink => T("购买赞助版", "Get the supporter edition");

	public static string SponsorActivated => T("激活成功，感谢你的赞助！", "Activated. Thank you for your support!");

	public static string SponsorCodeIncomplete => T("激活码不完整，请从爱发电私信里完整复制。", "This activation code is incomplete. Copy the whole code from your Afdian message.");

	public static string SponsorCodeTooLong => T("粘贴的内容里有多余的字符，请只复制一个激活码。", "There are extra characters. Copy just one activation code.");

	public static string SponsorCodeInvalidCharacters => T("激活码里有无法识别的字符，请从爱发电私信里重新复制。",
			"This activation code contains characters that aren't allowed. Copy it again from your Afdian message.");

	public static string SponsorCodeInvalid => T($"激活码无效。请确认复制的是{ProductName}赞助版的激活码；如果是新发的码，请先把{ProductName}更新到最新版本。",
			$"This activation code isn't valid. Make sure it's a {ProductName} supporter edition code. If you just got it, update {ProductName} to the latest version first.");

	public static string SponsorCodeRevoked => T("这个激活码已停用。如果它是你购买时收到的，请私信作者换一个新码。",
			"This activation code has been disabled. If you got it when you paid, message the author for a new one.");

	public static string SponsorSaveFailed(string reason) => T($"激活码有效，但没能保存：{reason}", $"The activation code is valid, but it couldn't be saved: {reason}");

	/// <summary>
	/// 激活后「关于」页版本号下面的一行：买家反馈问题时能说清是哪个码。
	/// </summary>
	public static string SponsorActivatedLabel(int batch, int serial) => T($"赞助版已激活 · 批次 {batch} · 第 {serial} 号", $"Supporter edition activated · batch {batch} · #{serial}");
}
