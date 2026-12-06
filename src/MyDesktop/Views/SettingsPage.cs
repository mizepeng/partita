namespace MyDesktop.Views;

/// <summary>
/// 设置窗口的各页，用来切页、恢复某一页的默认值；不再用导航里显示的名字当标识（英文界面下名字不同）。
/// 数值是导航列表里的序号，顺序要和 SettingsWindow.xaml 的 NavList、NavList_SelectionChanged 里的页面数组一致。
/// </summary>
internal enum SettingsPage
{
	General = 0,
	Desktop = 1,
	Fences = 2,
	Appearance = 3,
	Privacy = 4,
	Overlays = 5,
	Rules = 6,
	Backup = 7,
	ResetDefaults = 8,
	Help = 9,
	Thanks = 10,
	About = 11,
}
