<#
.SYNOPSIS
	编译 WPF 文字描边和 Direct3D 11 液态玻璃着色器，编译产物随仓库提交，平时构建不需要运行。
.DESCRIPTION
	用 Windows 自带的 d3dcompiler_47.dll，不依赖 Windows SDK 的 fxc。修改 .fx 后在仓库根目录运行：
	powershell -ExecutionPolicy Bypass -File src\MyDesktop\Assets\Shaders\Compile-Shaders.ps1
	ps_2_0 是 WPF 软件渲染（关掉硬件加速时）也能运行的着色器版本。
#>
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class ShaderCompiler
{
	[DllImport("d3dcompiler_47.dll", CharSet = CharSet.Ansi)]
	static extern int D3DCompile(byte[] source, UIntPtr size, string name, IntPtr defines, IntPtr include, string entry, string target, uint flags1, uint flags2,
			out IntPtr code, out IntPtr errors);

	[ComImport, Guid("8BA5FB08-5195-40e2-AC58-0D989C3A0102"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
	interface ID3DBlob
	{
		[PreserveSig] IntPtr GetBufferPointer();
		[PreserveSig] UIntPtr GetBufferSize();
	}

	public static byte[] Compile(byte[] source, string name, string entry, string target)
	{
		IntPtr code, errors;
		// 使用标准文件包含器，从源文件所在目录读取共用的晶面计算函数。
		// D3DCOMPILE_OPTIMIZATION_LEVEL3
		int hr = D3DCompile(source, (UIntPtr)source.Length, name, IntPtr.Zero, new IntPtr(1), entry, target, 1u << 15, 0, out code, out errors);
		if (hr < 0)
		{
			string message = errors == IntPtr.Zero ? "" : System.Text.Encoding.ASCII.GetString(Read(errors));
			throw new InvalidOperationException(string.Format("编译 {0} 失败（0x{1:X8}）：{2}", name, hr, message));
		}
		return Read(code);
	}

	static byte[] Read(IntPtr blobPointer)
	{
		var blob = (ID3DBlob)Marshal.GetObjectForIUnknown(blobPointer);
		var bytes = new byte[(int)blob.GetBufferSize()];
		Marshal.Copy(blob.GetBufferPointer(), bytes, 0, bytes.Length);
		Marshal.ReleaseComObject(blob);
		Marshal.Release(blobPointer);
		return bytes;
	}
}
'@
foreach ($source in Get-ChildItem -Path $PSScriptRoot -Filter *.fx)
{
	$output = [IO.Path]::ChangeExtension($source.FullName, '.ps')
	$bytes = [ShaderCompiler]::Compile([IO.File]::ReadAllBytes($source.FullName), $source.FullName, "main", "ps_2_0")
	[IO.File]::WriteAllBytes($output, $bytes)
	Write-Host "已生成 $output（$($bytes.Length) 字节）"
}

foreach ($shader in @(@('Vertex', 'vs', 'LiquidGlass.vs', 'LiquidGlass.hlsl'), @('Pixel', 'ps', 'LiquidGlass.ps', 'LiquidGlass.hlsl'),
		@('Frosted', 'ps', 'Frosted.ps', 'LiquidGlass.hlsl'), @('Layer', 'ps', 'GlassLayer.ps', 'GlassLayer.hlsl')))
{
	$source = Join-Path $PSScriptRoot $shader[3]
	$output = Join-Path $PSScriptRoot $shader[2]
	$bytes = [ShaderCompiler]::Compile([IO.File]::ReadAllBytes($source), $source, $shader[0], ($shader[1] + '_4_0'))
	[IO.File]::WriteAllBytes($output, $bytes)
	Write-Host "已生成 $output（$($bytes.Length) 字节）"
}
