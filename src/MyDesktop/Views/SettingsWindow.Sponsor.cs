using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;

namespace MyDesktop.Views;

/// <summary>
/// 「关于」页里和赞助版有关的部分：「支持作者」入口、激活卡片，以及激活后把普通卡片换成赞助版卡片（SponsorCard）。
/// </summary>
internal partial class SettingsWindow
{
	/// <summary>
	/// 已是赞助版时换上赞助版卡片、收起「支持作者」；否则显示「支持作者」和「关于」页的激活卡片，等用户激活。
	/// </summary>
	void InitSponsor()
	{
		if (Sponsor.IsActive)
		{
			ActivateCard.Visibility = Visibility.Collapsed;
			AboutCard.Visibility = Visibility.Collapsed;
			ShowSponsorCard();
			return;
		}
		SupportAuthorButton.Visibility = Visibility.Visible;
		ActivateCard.Visibility = Visibility.Visible;
		SponsorLicense.Changed += OnSponsorLicenseChanged;
		Closed += (_, _) => SponsorLicense.Changed -= OnSponsorLicenseChanged;
	}

	void ShowSponsorCard()
	{
		SupportAuthorButton.Visibility = Visibility.Collapsed;
		SponsorCard.ShowNumber(SponsorLicense.Current);
		SponsorCard.Visibility = Visibility.Visible;
	}

	/// <summary>
	/// 刚激活：「支持作者」收起，普通卡片换成赞助版卡片并播一遍动效。激活卡片留到窗口关闭，只收起输入框、显示激活成功，下次打开就不再显示。
	/// </summary>
	void OnSponsorLicenseChanged()
	{
		if (SponsorLicense.Current == null)
		{
			return;
		}
		SponsorLicense.Changed -= OnSponsorLicenseChanged;
		ActivateInputPanel.Visibility = Visibility.Collapsed;
		ShowActivateStatus(L.SponsorActivated, error: false);
		bool animate = AboutCard.IsVisible && SystemParameters.ClientAreaAnimation;
		double height = AboutCard.ActualHeight;
		ShowSponsorCard();
		if (!animate)
		{
			AboutCard.Visibility = Visibility.Collapsed;
			return;
		}
		// 普通卡片盖在上面淡出，赞助版卡片在下面从同样的高度长出来
		SponsorCard.GrowFrom(height);
		AboutCard.IsHitTestVisible = false;
		var fade = new DoubleAnimation(0, TimeSpan.FromSeconds(0.15));
		fade.Completed += (_, _) => AboutCard.Visibility = Visibility.Collapsed;
		AboutCard.BeginAnimation(OpacityProperty, fade);
	}

	void Activate_Click(object sender, RoutedEventArgs e) => TryActivate();

	/// <summary>
	/// 回车直接激活；Shift+回车照常换行。
	/// </summary>
	void ActivateCodeBox_PreviewKeyDown(object sender, KeyEventArgs e)
	{
		if (e.Key == Key.Enter && (Keyboard.Modifiers & ModifierKeys.Shift) == 0)
		{
			e.Handled = true;
			TryActivate();
		}
	}

	void ActivateCodeBox_TextChanged(object sender, TextChangedEventArgs e)
	{
		bool empty = string.IsNullOrWhiteSpace(ActivateCodeBox.Text);
		ActivateCodePlaceholder.Visibility = ActivateCodeBox.Text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
		ActivateButton.IsEnabled = !empty;
		// 改了输入就收起上一次的提示，免得对着新内容显示旧的错误
		ActivateStatusText.Visibility = Visibility.Collapsed;
	}

	void TryActivate()
	{
		var text = ActivateCodeBox.Text;
		if (string.IsNullOrWhiteSpace(text))
		{
			return;
		}
		var result = SponsorLicense.Activate(text);
		if (result.Status == SponsorCodeStatus.Valid && result.SaveError == null)
		{
			// 成功时由 SponsorLicense.Changed 收起输入框、换上赞助版卡片
			return;
		}
		var message = result.SaveError is { } reason ? L.SponsorSaveFailed(reason) : result.Status switch
		{
			SponsorCodeStatus.Valid => L.SponsorActivated,
			SponsorCodeStatus.Empty => L.SponsorCodeIncomplete,
			SponsorCodeStatus.Incomplete => L.SponsorCodeIncomplete,
			SponsorCodeStatus.TooLong => L.SponsorCodeTooLong,
			SponsorCodeStatus.InvalidCharacters => L.SponsorCodeInvalidCharacters,
			SponsorCodeStatus.Invalid => L.SponsorCodeInvalid,
			SponsorCodeStatus.Revoked => L.SponsorCodeRevoked,
		};
		ShowActivateStatus(message, error: true);
	}

	void ShowActivateStatus(string message, bool error)
	{
		ActivateStatusText.Text = message;
		if (error)
		{
			ActivateStatusText.SetResourceReference(TextBlock.ForegroundProperty, "SystemFillColorCriticalBrush");
		}
		else
		{
			ActivateStatusText.ClearValue(TextBlock.ForegroundProperty);
		}
		ActivateStatusText.Visibility = Visibility.Visible;
	}

	void BuySponsor_Click(object sender, RoutedEventArgs e) => Sponsor.OpenPage();

	void SupportAuthor_Click(object sender, RoutedEventArgs e) => Sponsor.OpenPage();

	/// <summary>
	/// 系统切换深浅色（ImmersiveColorSet）或高对比度主题（WM_THEMECHANGED）时，赞助版卡片跟着换。
	/// 等系统接连发来的几条消息都处理完再换，那时 WPF 缓存的系统颜色已经更新。
	/// </summary>
	void OnSponsorThemeMessage(int msg, IntPtr lParam)
	{
		if (msg == NativeMethods.WM_THEMECHANGED || (msg == NativeMethods.WM_SETTINGCHANGE && lParam != IntPtr.Zero && Marshal.PtrToStringUni(lParam) == "ImmersiveColorSet"))
		{
			Dispatcher.BeginInvoke(DispatcherPriority.ApplicationIdle, () => SponsorCard.ApplyAppearance(SystemTheme.IsDark(), SystemParameters.HighContrast));
		}
	}
}
