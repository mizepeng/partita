using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using MyDesktop.Native;

namespace MyDesktop.Core;

// 限制解码器和解压库的实际提交量，输出像素预算本身不能阻止内部展开整张原图。
internal sealed class PreviewBudget : IDisposable
{
	const int Limit = 256 * 1024 * 1024;
	readonly SafeFileHandle _job = CreateJobObject(IntPtr.Zero, null);
	readonly Timer? _monitor;

	[StructLayout(LayoutKind.Sequential)]
	struct Limits
	{
		public long PerProcessUserTime;
		public long PerJobUserTime;
		public uint Flags;
		public nuint MinimumWorkingSet;
		public nuint MaximumWorkingSet;
		public uint ActiveProcessLimit;
		public nuint Affinity;
		public uint PriorityClass;
		public uint SchedulingClass;
		public ulong ReadOperations;
		public ulong WriteOperations;
		public ulong OtherOperations;
		public ulong ReadBytes;
		public ulong WriteBytes;
		public ulong OtherBytes;
		public nuint ProcessMemory;
		public nuint JobMemory;
		public nuint PeakProcessMemory;
		public nuint PeakJobMemory;
	}

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern SafeFileHandle CreateJobObject(IntPtr attributes, string? name);

	[DllImport("kernel32.dll")]
	static extern bool SetInformationJobObject(SafeFileHandle job, int type, ref Limits limits, int length);

	[DllImport("kernel32.dll")]
	static extern bool AssignProcessToJobObject(SafeFileHandle job, SafeProcessHandle process);

	public PreviewBudget()
	{
		const uint processMemory = 0x100;
		var limits = new Limits { Flags = processMemory, ProcessMemory = Limit };
		using var process = Process.GetCurrentProcess();
		if (_job.IsInvalid || !SetInformationJobObject(_job, NativeMethods.JobObjectExtendedLimitInformation, ref limits, Marshal.SizeOf<Limits>())
				|| !AssignProcessToJobObject(_job, process.SafeHandle))
		{
			// 某些宿主作业不允许嵌套，改为定时检查本进程，不影响格律主进程。
			_monitor = new Timer(_ =>
			{
				using var current = Process.GetCurrentProcess();
				if (current.PrivateMemorySize64 > Limit)
				{
					Environment.Exit(1);
				}
			}, null, 200, 200);
		}
	}

	public void Dispose()
	{
		_monitor?.Dispose();
		_job.Dispose();
	}
}
