using MyDesktop.Native;
using MyDesktop.Services;

namespace MyDesktop.Core;

internal static partial class L
{
	public static string GlassSaver => T("系统节电时", "Energy saver");
	public static string GlassTransparency => T("跟随 Windows 透明效果", "Follow Windows transparency");
	public static string[] GlassToggle => [T("否", "No"), T("是", "Yes")];
	public static string GlassSystemOff => T("当前系统已关闭透明效果或启用高对比度。", "Transparency is disabled or High Contrast is active.");
	public static string GlassEditor => T("液态玻璃设置", "Glass editor");
	public static string GlassEdit => T("调节液态玻璃…", "Customize liquid glass…");
	public static string GlassLocal => T("只调整这个分区的材质", "Material for this zone");
	public static string GlassGlobal => T("调整跟随全局的液态玻璃分区", "Material for zones using global glass settings");
	public static string GlassProfiles => T("材质预设", "Material presets");
	public static string GlassOriginal => T("对比原设置", "Compare with original");
	public static string GlassRestore => T("恢复预设", "Restore preset");
	public static string GlassStyleName => T("预设名称", "Preset name");
	public static string GlassDuplicate => T("另存副本", "Save a copy");
	public static string GlassRename => T("重命名", "Rename");
	public static string GlassDelete => T("删除", "Delete");
	public static string GlassImport => T("导入…", "Import…");
	public static string GlassExport => T("导出…", "Export…");
	public static string GlassPreview => T("合成壁纸预览 · 移动鼠标或点击试试", "Sample wallpaper · Move the pointer or click");
	public static string GlassBadName => T("名称须为 1～48 个字符，不能重名，最多保存 100 份。", "Use a unique name of 1–48 characters. Up to 100 presets.");
	public static string GlassBadFile => T("文件不可用，请检查格式、版本、参数或访问权限。", "Check file format, version, parameter ranges and file access.");
	public static string GlassCopyInfo => T("预设以副本应用。删除或重命名不会改变其他分区。", "Presets apply as copies. Deleting or renaming will not change other zones.");
	public static string GlassFilter => T("液态玻璃预设 (*.json)|*.json", "Liquid glass preset (*.json)|*.json");
	public static string GlassTabLens => T("透镜", "Lens");
	public static string GlassTabMaterial => T("材质", "Surface");
	public static string GlassTabLight => T("光影", "Lighting");
	public static string GlassTabMotion => T("交互", "Motion");
	public static string GlassTabDevice => T("画质", "Quality");
	public static string GlassTabSource => T("取景", "Source");
	public static string GlassQualityMode => T("画质预设", "Quality preset");
	public static string GlassRenderScale => T("渲染比例", "Render scale");
	public static string GlassRate => T("帧率上限", "Frame rate limit");
	public static string GlassRefresh => T("跟随刷新率", "Match refresh rate");
	public static string GlassAA => T("边缘抗锯齿", "Anti-aliasing");
	public static string GlassSamples => T("柔化采样", "Blur sampling");
	public static string GlassLighting => T("动态光照", "Lighting");
	public static string GlassMotion => T("流体动画", "Motion");
	public static string GlassFullscreen => T("全屏应用运行时", "Full-screen apps");
	public static string GlassDeviceHint => T("画质与取景针对本机上的所有玻璃分区，不随材质导出。高比例会增加显存占用。",
			"Quality and source affect all glass zones on this PC. Exports contain material only. Higher scales use more GPU memory.");
	public static string GlassSourceTitle => T("实时取景", "Live background");
	public static string GlassCurrent => T("静态壁纸或透明反光", "Wallpaper or clear highlights");
	public static string GlassOff => T("未启动实时取景", "Live background off");
	public static string GlassConnect => T("启用动态壁纸折射", "Refract live wallpaper");
	public static string GlassChooseSource => T("选择取景来源…", "Choose source…");
	public static string GlassWallpaperHint => T("检测到动态壁纸。目前只有透明和光影，启用取景后玻璃才能折射动态画面。",
			"Live wallpaper detected. Enable capture to refract the moving image as well as show highlights.");
	public static string GlassEmbedded => T("壁纸嵌在桌面中，无法作为独立窗口取景。可单独授权对应的显示器。",
			"The wallpaper is embedded in the desktop. To refract it, authorize capture of its display separately.");
	public static string GlassChooseDisplay => T("请选择要取景的一台显示器。", "Select one display to capture.");
	public static string GlassAllowDisplay => T("允许此显示器取景", "Allow display capture");
	public static string GlassEmbeddedName => T("嵌入式壁纸", "Embedded wallpaper");
	public static string GlassSourceChanged => T("来源或桌面会话已变化，请刷新来源。", "The source or session changed. Refresh sources.");
	public static string GlassProblem(GlassRenderer.Failure failure)
	{
		string reason = failure.Stage switch
		{
			GlassCaptureStage.Source => GlassSourceChanged,
			GlassCaptureStage.Platform => T("系统取景接口不可用。", "Windows capture is unavailable."),
			GlassCaptureStage.Item when failure.Window => T("系统无法单独捕获此窗口。可另选显示器并确认。", "Windows cannot capture this window. Select and authorize a display."),
			GlassCaptureStage.Item => T("系统无法创建显示器取景项。", "Windows could not capture this display."),
			GlassCaptureStage.Size => T("来源尺寸不匹配，请刷新来源。", "Source size mismatch. Refresh sources."),
			GlassCaptureStage.Device or GlassCaptureStage.Texture => T("图形设备或取景纹理不可用。", "Capture device or texture unavailable."),
			GlassCaptureStage.Pool => T("无法创建帧池，请检查 HDR 选项。", "Could not create the frame pool. Check the HDR option."),
			GlassCaptureStage.Cursor => T("此系统无法排除鼠标指针。", "Windows cannot exclude the pointer."),
			GlassCaptureStage.Exclusion => T("无法确认排除格律窗口，已停止显示器取景。", "Display capture stopped. Could not verify window exclusions."),
			GlassCaptureStage.Session or GlassCaptureStage.Start => T("无法启动取景会话，请检查系统支持和权限。", "Could not start capture. Check support and permissions."),
			GlassCaptureStage.FirstFrame => T("未收到有效首帧，请检查来源或 HDR 设置。", "No valid first frame. Check the source and HDR setting."),
			GlassCaptureStage.Frame => T("取景画面中断，请重新选择来源。", "Capture interrupted. Select the source again."),
		};
		return reason + $" (0x{failure.Code:X8})";
	}
	public static string GlassSessionOnly => T("仅本次运行生效，可从托盘菜单停止。", "For this session only. Stop from the tray menu.");
	public static string GlassStart => T("开始取景…", "Start capture…");
	public static string GlassStop => T("停止取景", "Stop capture");
	public static string GlassRescan => T("刷新来源", "Refresh sources");
	public static string GlassRunning => T("正在取景", "Capturing");
	public static string GlassStarting => T("等待第一帧", "Waiting for a frame");
	public static string GlassPaused => T("暂停取景", "Paused");
	public static string GlassOccluded => T("取景范围内的玻璃分区均被遮挡，移开窗口后自动恢复。", "All glass zones in the capture area are covered. Capture resumes when uncovered.");
	public static string GlassChecking => T("暂时无法核实窗口层级或排除覆盖层，正在重试。", "Checking window order and overlay exclusions. Retrying…");
	public static string GlassFailure => T("取景不可用，已恢复壁纸或反光。检查系统支持、授权或重新选择来源。",
			"Capture unavailable. Using wallpaper or highlights. Check support and permissions or select the source again.");
	public static string GlassStopped => T("取景已停止，需手动重新开启", "Capture stopped. Start again manually.");
	public static string GlassConfirm => T("仅在本机处理，不保存、不上传。Windows 可能询问是否允许隐藏取景边框。拒绝后仍会带边框取景。是否开始？",
			"Frames stay on this PC and are never saved or uploaded. Windows may ask to hide the capture border. If denied, capture continues with a border. Start capture?");
	public static string GlassConsentPending => T("正在等待 Windows 确认是否隐藏取景边框…", "Waiting for Windows to confirm borderless capture…");
	public static string GlassBorderRequired => T(" · 系统保留取景边框", " · System border enabled");
	public static string GlassWarnDisplay => T("将持续读取所选显示器上的画面，可能包含其他应用的内容。", "The selected display will be captured continuously, including any visible apps.");
	public static string GlassWarnWindow => T("将持续读取下方指定的动态壁纸窗口。", "The selected wallpaper window will be captured continuously.");
	public static string GlassUnavailable => T("请先启用硬件加速并显示液态玻璃分区。隐私模式、锁定或会话断开时无法取景。",
			"Enable hardware acceleration and show a liquid glass zone. Capture is unavailable during privacy mode or while locked or disconnected.");
	public static string GlassSourceHelp => T("仅在本次运行期间启用。点击开始或停止会立即生效，取消材质编辑不会恢复取景。也可从托盘菜单停止。",
			"Session only. Start and stop take effect immediately, independently of material edits. Stop from the tray at any time.");
	public static string GlassHdr => T("HDR 来源（以浮点格式取景）", "HDR source (floating point)");
	public static string GlassFailedPreview => T("预览不可用，请检查硬件加速和显卡支持。", "Preview unavailable. Check GPU support and hardware acceleration.");
	public static string GlassDefaultMaterial => T("使用全局材质", "Use global material");
	public static string GlassClose => T("关闭", "Close");
	public static string GlassPick => T("选择来源后再开始。", "Choose a source before starting.");
	public static string GlassResetAll => T("恢复默认", "Reset");
	public static string GlassPresetIntro => T("点击预设，或微调右侧参数。", "Choose a preset or adjust the controls.");
	public static string GlassOnDesktop => T("在分区上预览", "Preview on zones");
	public static string GlassDeviceCard => T("全局画质设置", "Global quality settings");
	public static string GlassSpeedHint => T("滑块设为零可关闭相应特效。", "Set an effect to zero to turn it off.");

	public static string GlassSourceName(bool display, int index, string detail) => display
			? T($"显示器 {index} · {detail}", $"Display {index} · {detail}")
			: T($"壁纸窗口 {index} · {detail}", $"Wallpaper window {index} · {detail}");

	public static string GlassCaptureStatus(GlassRenderer renderer)
	{
		if (renderer.Pending)
		{
			return GlassConsentPending;
		}
		var (status, coverage, borderRequired) = renderer.Progress;
		string border = borderRequired ? GlassBorderRequired : "";
		if (status == GlassFeedStatus.Partial)
		{
			var counts = T($"{coverage.Active}/{coverage.Total} 个分区正在取景", $"Capturing {coverage.Active}/{coverage.Total} zones");
			if (coverage.Partial > 0)
			{
				counts += T($" · {coverage.Partial} 个仅取可见部分", $" · {coverage.Partial} partially visible");
			}
			if (coverage.Covered > 0)
			{
				counts += T($" · {coverage.Covered} 个被遮挡", $" · {coverage.Covered} covered");
			}
			if (coverage.Unknown > 0)
			{
				counts += T($" · {coverage.Unknown} 个待核实", $" · {coverage.Unknown} unverified");
			}
			if (coverage.Waiting > 0)
			{
				counts += T($" · {coverage.Waiting} 个等待新帧", $" · {coverage.Waiting} awaiting fresh frames");
			}
			return counts + border;
		}
		return GlassStatusText(status) + border;
	}

	static string GlassStatusText(GlassFeedStatus status) => status switch
	{
		GlassFeedStatus.Off => GlassOff,
		GlassFeedStatus.Starting => GlassStarting,
		GlassFeedStatus.Running or GlassFeedStatus.Partial => GlassRunning,
		GlassFeedStatus.Checking => GlassChecking,
		GlassFeedStatus.Occluded => GlassOccluded,
		GlassFeedStatus.Unavailable => GlassFailure,
		GlassFeedStatus.Stopped => GlassStopped,
		GlassFeedStatus.Paused => GlassPaused,
	};

	public static string[] GlassScenes =>
	[
		T("海面与日落", "Sunset"), T("网格与直线", "Grid"), T("明暗对比", "Contrast"), T("流动壁纸演示", "Moving wallpaper demo"),
	];

	public static string[] GlassPresets =>
	[
		T("液态玻璃", "Liquid glass"),
		T("极致通透", "Clear"),
		T("柔和磨砂", "Frosted"),
		T("厚重水晶", "Crystal"),
		T("柔软凝胶", "Gel"),
		T("霓虹虹彩", "Iridescent"),
		T("深邃黑晶", "Obsidian"),
		T("极致画质", "Ultra"),
		T("自定义", "Custom"),
		T("染色玻璃", "Tinted"),
		T("冰晶玻璃", "Ice"),
	];

	public static string[] GlassQualityOptions =>
	[
		T("标准", "Standard"),
		T("高", "High"),
		T("极高", "Very high"),
		T("极致", "Ultra"),
		T("自定义", "Custom"),
	];

	public static string[] GlassDetailOptions =>
	[
		T("关闭", "Off"),
		T("基础", "Basic"),
		T("完整", "Full"),
	];

	public static string[] GlassFullscreenOptions =>
	[
		T("保持效果", "Keep effects"),
		T("限制帧率", "Limit to 15 fps"),
		T("暂停", "Pause"),
	];

	public static string[] GlassAAOptions =>
	[
		T("关闭", "Off"),
		T("标准", "Standard"),
		T("高质量", "High quality"),
		T("超采样", "Supersampling"),
	];

	public static string[] GlassSamplesOptions =>
	[
		T("普通", "Normal"),
		T("高精度", "Fine"),
		T("多重采样", "Multiple samples"),
	];

	public static string GlassParameterName(string key) => key switch
	{
		"Refraction" => T("折射强度", "Refraction"),
		"Width" => T("折射带宽", "Lens width"),
		"Thickness" => T("厚度", "Thickness"),
		"Curve" => T("曲面弧度", "Curvature"),
		"Magnify" => T("边缘放大", "Edge magnification"),
		"CenterZoom" => T("中心放大", "Center magnification"),
		"Compress" => T("边缘压缩", "Edge compression"),
		"Double" => T("双重折射", "Secondary refraction"),
		"Caustics" => T("焦散", "Caustics"),
		"Dispersion" => T("色散", "Dispersion"),
		"Radius" => T("圆角（-1 跟随全局）", "Radius (-1 inherits)"),
		"Continuity" => T("连续圆角", "Corner smoothing"),
		"Softness" => T("中央柔化", "Softness"),
		"EdgeBlur" => T("边缘模糊", "Edge blur"),
		"Grain" => T("磨砂颗粒", "Grain"),
		"Ice" => T("冰晶纹理", "Ice texture"),
		"IceScale" => T("冰晶尺度", "Ice scale"),
		"Saturation" => T("饱和度", "Saturation"),
		"Brightness" => T("亮度", "Brightness"),
		"Contrast" => T("对比度", "Contrast"),
		"Tint" => T("染色浓度", "Tint amount"),
		"TintHue" => T("染色色相", "Tint hue"),
		"Iridescence" => T("虹彩", "Iridescence"),
		"Shine" => T("镜面高光", "Highlights"),
		"ShineWidth" => T("高光宽度", "Highlight width"),
		"Angle" => T("光源方向", "Light angle"),
		"LightHue" => T("光源色相", "Light hue"),
		"LightColor" => T("光源颜色浓度", "Light color"),
		"Fill" => T("补光强度", "Fill light"),
		"FillAngle" => T("补光方向", "Fill direction"),
		"FillHue" => T("补光色相", "Fill hue"),
		"FillColor" => T("补光颜色浓度", "Fill color intensity"),
		"Fresnel" => T("菲涅耳反射", "Fresnel"),
		"Reflection" => T("环境反射", "Reflection"),
		"Clarity" => T("反射清晰度", "Reflection clarity"),
		"InnerLight" => T("内侧高光", "Inner light"),
		"Ambient" => T("环境色混合", "Ambient color"),
		"Bloom" => T("彩色光晕", "Bloom"),
		"InnerShadow" => T("内阴影", "Inner shadow"),
		"Shadow" => T("外投影", "Shadow"),
		"Elevation" => T("悬浮高度", "Elevation"),
		"ShadowSoftness" => T("阴影柔度", "Shadow softness"),
		"Occlusion" => T("环境光遮蔽", "Occlusion"),
		"Speed" => T("动画速度", "Speed"),
		"Elasticity" => T("弹性", "Elasticity"),
		"Damping" => T("阻尼", "Damping"),
		"Inertia" => T("惯性", "Inertia"),
		"Deform" => T("形变幅度", "Flex"),
		"Decay" => T("波纹衰减", "Ripple decay"),
		"Pointer" => T("鼠标光源", "Pointer light"),
		"Proximity" => T("靠近亮边", "Proximity"),
		"Lift" => T("悬停浮起", "Hover lift"),
		"HoverSweep" => T("鼠标移入时扫光", "Sweep on pointer entry"),
		"Ripple" => T("点击涟漪", "Click ripples"),
		"Landing" => T("落点涟漪", "Drop ripples"),
		"Fusion" => T("融合与拆分", "Merge and split"),
		"Tab" => T("标签胶囊", "Tab capsule"),
		"Scroll" => T("滚动边缘", "Scroll edges"),
		"Glow" => T("图标光晕", "Icon glow"),
		"Accent" => T("控件与选中高光", "Control highlights"),
		"Readability" => T("文字衬底", "Text contrast"),
		_ => throw new ArgumentOutOfRangeException(nameof(key)),
	};
}
