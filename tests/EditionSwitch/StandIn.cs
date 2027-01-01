using System;
using System.IO;
using System.Reflection;

// 代替安装包的小程序，由 Test-EditionSwitch.ps1 用系统自带的 csc 编译，只能用 C# 5 的写法。产品名称和版本写在脚本生成的另一个文件里。
internal static class StandIn
{
	/// <summary>
	/// 记下启动参数，用同一个文件夹里 exit-code 写的退出码结束，没有这个文件时是 0。
	/// </summary>
	static int Main()
	{
		var self = Assembly.GetExecutingAssembly().Location;
		var line = Environment.CommandLine;
		File.AppendAllText(self + ".log", line.Substring(line.IndexOf(".exe", StringComparison.OrdinalIgnoreCase) + 4).TrimStart('"', ' ') + "\n");
		var code = Path.Combine(Path.GetDirectoryName(self), "exit-code");
		return File.Exists(code) ? int.Parse(File.ReadAllText(code)) : 0;
	}
}
