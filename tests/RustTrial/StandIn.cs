using System;
using System.IO;
using System.Reflection;
using System.Threading;

// 代替 Rust 预览版的小程序，由 Test-RustTrial.ps1 用系统自带的 csc 编译，只能用 C# 5 的写法。
#if OTHER
[assembly: AssemblyProduct("别的程序")]
#else
[assembly: AssemblyProduct("Rust 预览版")]
#endif
[assembly: AssemblyVersion("0.1.0.0")]
[assembly: AssemblyInformationalVersion("0.1.0")]

internal static class StandIn
{
	static int Main(string[] args)
	{
		var self = Assembly.GetExecutingAssembly().Location;
		File.AppendAllText(self + ".log", string.Join("|", args) + "\n");
		if (args.Length == 1 && args[0] == "--wait")
		{
			Thread.Sleep(30000);
			return 0;
		}
		if (args.Length == 2 && args[0] == "--trial-check")
		{
			bool refuse = File.Exists(Path.Combine(Path.GetDirectoryName(self), "refuse"));
			return args[1] == "1" && !refuse ? 0 : 3;
		}
		return 0;
	}
}
