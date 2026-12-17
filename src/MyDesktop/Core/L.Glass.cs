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
	public static string GlassDraftPending => T("请先应用或取消当前调节，再编辑其他分区或全局材质。", "Apply or cancel the current changes before editing another zone or the global material.");
	public static string GlassLegacyPreset(string name) => T($"{name}（旧版）", $"{name} (legacy)");
	public static string GlassCustomPreset(string name) => T($"自定义 · {name}", $"Custom · {name}");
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
	public static string GlassDeviceHint => T("画质与取景适用于本机所有玻璃分区，不随材质导出。主预览按所选比例渲染，缩略图固定为 100%。"
			+ "极致档为 150%，可手动调至 200%。比例越高，显存占用越大。",
			"Quality and source apply to all glass zones on this PC and are excluded from exports. The main preview uses your render scale. Thumbnails use 100%. "
			+ "Ultra uses 150%. You can set up to 200% manually. Higher scales use more GPU memory.");
	public static string GlassSourceTitle => T("屏幕实时取景", "Live display capture");
	public static string GlassOff => T("未启动屏幕取景", "Display capture off");
	public static string GlassChooseSource => T("手动指定显示器", "Choose displays manually");
	public static string GlassSourceChanged => T("显示器或桌面会话已变化，请刷新显示器列表。", "Display or session changed. Refresh the display list.");
	public static string GlassAuto => T("自动跟随分区和预览窗口取景", "Automatically follow zones and previews");
	public static string GlassConnect => T("开启自动取景", "Enable auto capture");
	public static string GlassWaiting => T("已开启自动取景，等待可用的玻璃分区和桌面。", "Auto capture is on. Waiting for an available glass zone and desktop.");
	public static string GlassProblem(GlassRenderer.Failure failure)
	{
		string reason = failure.Stage switch
		{
			GlassCaptureStage.Source => GlassSourceChanged,
			GlassCaptureStage.Platform => T("系统取景接口不可用。", "Windows capture is unavailable."),
			GlassCaptureStage.Item => T("系统无法创建显示器取景项。", "Windows could not capture this display."),
			GlassCaptureStage.Size => T("显示器尺寸不匹配，请刷新显示器列表。", "Display size mismatch. Refresh the display list."),
			GlassCaptureStage.Device or GlassCaptureStage.Texture => T("图形设备或取景纹理不可用。", "Capture device or texture unavailable."),
			GlassCaptureStage.Pool => T("无法创建帧池，请检查 HDR 选项。", "Could not create the frame pool. Check the HDR option."),
			GlassCaptureStage.Cursor => T("此系统无法排除鼠标指针。", "Windows cannot exclude the pointer."),
			GlassCaptureStage.Exclusion => T("无法核实防止重复取景的窗口排除名单，已停止显示器取景。", "Display capture stopped. Could not verify window exclusions."),
			GlassCaptureStage.Session or GlassCaptureStage.Start => T("无法启动取景会话，请检查系统支持和权限。", "Could not start capture. Check support and permissions."),
			GlassCaptureStage.FirstFrame => T("未收到有效首帧，请检查显示器或 HDR 设置。", "No valid first frame. Check the display and HDR setting."),
			GlassCaptureStage.Frame => T("取景画面中断，请重新选择显示器。", "Capture interrupted. Select the display again."),
		};
		return reason + $" (0x{failure.Code:X8})";
	}
	public static string GlassStart => T("使用所选显示器", "Use selected displays");
	public static string GlassStop => T("停止取景", "Stop capture");
	public static string GlassRescan => T("刷新显示器", "Refresh displays");
	public static string GlassRunning => T("正在取景", "Capturing");
	public static string GlassStarting => T("等待第一帧", "Waiting for a frame");
	public static string GlassPaused => T("暂停取景", "Paused");
	public static string GlassOccluded => T("取景范围内的玻璃分区均被遮挡，移开窗口后自动恢复。", "All glass zones in the capture area are covered. Capture resumes when uncovered.");
	public static string GlassChecking => T("暂时无法核实窗口层级或排除覆盖层，正在重试。", "Checking window order and overlay exclusions. Retrying…");
	public static string GlassFailure => T("屏幕取景不可用。请检查系统支持和授权，或重新选择显示器。",
			"Display capture unavailable. Check support and permissions or select the display again.");
	public static string GlassStopped => T("取景已停止，需手动重新开启", "Capture stopped. Start again manually.");
	public static string GlassConsentPending => T("正在等待 Windows 确认是否隐藏取景边框…", "Waiting for Windows to confirm borderless capture…");
	public static string GlassBorderRequired => T(" · 系统保留取景边框", " · System border enabled");
	public static string GlassPreviewSource => T("打开玻璃预览时，会自动跟随窗口所在的显示器取景。", "Capture automatically follows glass previews when opened.");
	public static string GlassPreviewReady => T("已就绪，玻璃预览打开时取景", "Ready to capture while a glass preview is open");
	public static string GlassPreviewUnavailable => T("预览使用系统背景。实时预览需要允许显示器无边框取景。",
			"Previews use the system backdrop. Live previews require borderless display capture.");
	public static string GlassUnavailable => T("请启用硬件加速并显示液态玻璃分区，或为玻璃预览选择显示器。隐私模式、锁定或会话断开时无法取景。",
			"Enable acceleration and show a glass zone or choose a display for glass previews. Capture is unavailable in privacy mode or while locked or disconnected.");
	public static string GlassSourceHelp => T("仅在分区或预览所在的屏幕取景，跨屏时分别显示两侧画面。画面可能包含其他应用，仅在本机处理，不保存、不上传。若系统要求显示边框，预览使用系统背景。",
			"Only displays with zones or previews are captured. A window spanning displays uses the image from each display. "
			+ "Frames may include other apps and stay local without being saved or uploaded. Previews use the system backdrop if a border is required.");
	public static string GlassManualHint => T("可多选。应用后关闭自动取景，仅本次运行使用勾选的屏幕。停止取景后保持关闭。取消材质编辑不会撤销取景更改。",
			"Select one or more displays. Applying disables auto capture and limits capture to your selection for this session. "
			+ "Stopping keeps capture off. Canceling material edits does not undo capture changes.");
	public static string GlassHdr => T("HDR 显示器（以浮点格式取景）", "HDR display (floating point)");
	public static string GlassFailedPreview => T("预览不可用，请检查硬件加速和显卡支持。", "Preview unavailable. Check GPU support and hardware acceleration.");
	public static string GlassDefaultMaterial => T("使用全局材质", "Use global material");
	public static string GlassClose => T("关闭", "Close");
	public static string GlassPick => T("请先选择要取景的显示器。", "Select a display to capture first.");
	public static string GlassResetAll => T("恢复默认", "Reset");
	public static string GlassPresetIntro => T("预设只改材质。全局画质可在「画质」页单独设置。",
			"Presets change the material only. Set global quality on the Quality tab.");
	public static string GlassOnDesktop => T("在分区上预览", "Preview on zones");
	public static string GlassDeviceCard => T("全局画质设置", "Global quality settings");
	public static string GlassSpeedHint => T("滑块设为零可关闭相应特效。", "Set an effect to zero to turn it off.");

	public static string GlassSourceName(int index, string detail) => T($"显示器 {index} · {detail}", $"Display {index} · {detail}");
	public static string GlassDisplayStatus(GlassDisplayState display) => display.Failure != null ? GlassProblem(display.Failure)
			: display.Status == GlassFeedStatus.Partial ? T("部分区域取景", "Capturing visible regions") : GlassStatusText(display.Status);

	public static string GlassCaptureStatus(GlassRenderer renderer, bool automatic = false)
	{
		if (renderer.Pending)
		{
			return GlassConsentPending;
		}
		var (status, coverage, borderRequired) = renderer.Progress;
		if (automatic && status is GlassFeedStatus.Off or GlassFeedStatus.Stopped)
		{
			return GlassWaiting;
		}
		string border = borderRequired ? GlassBorderRequired : "";
		var displays = renderer.Displays;
		if (displays.Length > 1)
		{
			int active = displays.Count(s => s.Status is GlassFeedStatus.Running or GlassFeedStatus.Partial);
			return T($"{active}/{displays.Length} 台显示器正在取景", $"Capturing on {active}/{displays.Length} displays") + border;
		}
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
		GlassFeedStatus.PreviewReady => GlassPreviewReady,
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
		T("光学玻璃", "Optical glass"),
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
		"FlightLight" => T("飞入图标彩光", "Fly-in icon glow"),
		"ImpactShape" => T("落点形变", "Landing deformation"),
		"VelocityResponse" => T("速度对光效和冲击的影响", "Speed response"),
		"Fusion" => T("融合与拆分", "Merge and split"),
		"Tab" => T("标签胶囊", "Tab capsule"),
		"Scroll" => T("滚动边缘", "Scroll edges"),
		"Glow" => T("图标光晕", "Icon glow"),
		"Accent" => T("控件与选中高光", "Control highlights"),
		"Readability" => T("文字衬底", "Text contrast"),
		_ => throw new ArgumentOutOfRangeException(nameof(key)),
	};
}
