using System.Diagnostics;
using System.Numerics;
using MyDesktop.Models;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Native;

internal static partial class GlassChecks
{
	static void VerifyFlights(GlassDevice gpu)
	{
		long tick = Stopwatch.Frequency;
		long At(int ms) => tick + tick * ms / 1000;
		var style = GlassStyle.Standard;
		var flat = new GlassFrame(0, 0, 320, 280, 18, 1, 0.85f, 2, 0.08f, 1, 0, 0, 0, []) { Style = style };
		var goal = new RECT(136, 116, 184, 164);
		var fast = new FlightPath(goal.Offset(-920, -420), goal, tick);
		var slow = new FlightPath(goal.Offset(-42, -21), goal, tick);
		Require(fast.Along(0).Equals(fast.From) && fast.Along(1).Equals(goal) && fast.Along(0.5).Width > goal.Width, "跨屏飞入保持真实起点、弧线放大和落点");
		Require(fast.Energy(1, 1, 100) > slow.Energy(1, 1, 100) && fast.Energy(1, 1, 0) == slow.Energy(1, 1, 0), "速度影响落点力度且可以单独关闭");
		var red = new GlassFlights().Add(fast, Vector3.UnitX);
		var blue = new GlassFlights().Add(fast, Vector3.UnitZ);
		var approaching = flat with { Transition = new GlassTransition { Flights = red } };
		var near = approaching.Resolve(At(450), out bool lit);
		var center = FlightPath.Center(fast.Along(fast.Progress(At(450))));
		int offset = ((int)center.Y * flat.Width + (int)center.X) * 4;
		var warm = gpu.Readback(near);
		var cool = gpu.Readback((flat with { Transition = new GlassTransition { Flights = blue } }).Resolve(At(450), out _));
		Require(lit && warm[offset + 2] > warm[offset] + 20 && cool[offset] > cool[offset + 2] + 20, "飞入光色随图标变化并落在运动轨迹上");
		var quiet = gpu.Readback(flat);
		Require(quiet.SequenceEqual(gpu.Readback(WithStyle(near, style with { FlightLight = 0 })))
				&& quiet.SequenceEqual(gpu.Readback(approaching.Resolve(At(800), out bool active))) && !active, "彩光关闭或图标落定后无残影");
		Span<Vector4> lamps = stackalloc Vector4[GlassFlights.Capacity * 2];
		int count = red.Sample(flat with { Left = -24, Top = -48 }, At(450), style, 2, lamps);
		Require(count == 1 && lamps[0].X == center.X + 24 && lamps[0].Y == center.Y + 48, "负坐标屏幕以物理原点定位飞入光源");
		var neutral = style with { FlightLight = 0, Landing = 0 };
		var landing = new FlightPath(goal, goal, tick);
		var dent = new GlassFlights().Add(landing, Vector3.One, 1);
		var texture = WithStyle(flat with { Screens = [GlassDevice.SampleImage(3)] }, neutral);
		var bounce = texture with { Transition = new GlassTransition { Flights = dent } };
		var pressed = bounce.Resolve(At(55), out _);
		var still = gpu.Readback(texture);
		Require(!still.SequenceEqual(gpu.Readback(pressed)) && still.SequenceEqual(gpu.Readback(WithStyle(pressed, neutral with { ImpactShape = 0 })))
				&& still.SequenceEqual(gpu.Readback(bounce.Resolve(At(600), out _))), "关闭彩光和涟漪仍能独立形变，回弹后还原合成图");
		dent.Sample(flat, At(50), neutral, 2, lamps);
		float first = lamps[1].W;
		dent.Sample(flat with { Left = 133, Top = -92 }, At(50), neutral, 2, lamps);
		Require(lamps[0].X == 160 && lamps[0].Y == 140, "落地后移动分区时形变与涟漪保持对齐");
		dent.Sample(flat, At(160), neutral, 2, lamps);
		Require(first > 0 && lamps[1].W < 0, "落点局部法线随阻尼回弹反向");
		style = style with { Ripple = 0 };
		var left = new Vector2(135, 140);
		var right = new Vector2(185, 140);
		var a = new GlassRipples().Press(left, tick, style, 2, 1, 1);
		var b = new GlassRipples().Press(right, tick, style, 2, 1, 1);
		var both = a.Press(right, tick, style, 2, 1, 1);
		GlassFrame Water(GlassRipples pulses) => WithStyle(flat, style) with { Transition = new GlassTransition { Landings = pulses } };
		var crossed = gpu.Readback(Water(both).Resolve(At(133), out _));
		var fromLeft = gpu.Readback(Water(a).Resolve(At(133), out _));
		var fromRight = gpu.Readback(Water(b).Resolve(At(133), out _));
		int middle = (140 * flat.Width + 160) * 4;
		Require(!crossed.AsSpan(middle - 24, 48).SequenceEqual(fromLeft.AsSpan(middle - 24, 48))
				&& !crossed.AsSpan(middle - 24, 48).SequenceEqual(fromRight.AsSpan(middle - 24, 48)), "点击波关闭时，两个图标落点仍在相交区域产生干涉");
		var full = Water(both) with { Transition = new GlassTransition { Flights = red, Landings = both } };
		var off = full with { Quality = GlassQuality.Standard with { Motion = 0 } };
		Require(gpu.Readback(off.Resolve(At(133), out bool moving)).SequenceEqual(quiet) && !moving, "关闭动效不触发飞入光、水波或形变");
		var burst = new GlassFlights();
		for (int i = 0; i < 59; i++)
		{
			burst = burst.Add(landing, Vector3.UnitY, 1);
			both = both.Press(new Vector2(20 + i % 12 * 20, 40 + i / 12 * 20), tick, style, 2, 1, 1);
		}
		Require(burst.Sample(flat, At(55), style, 2, lamps) == GlassFlights.Capacity && burst.Sample(flat, At(55), style, 1, lamps) == 3
				&& both.Sample(At(55), style, 2, lamps) == GlassRipples.Capacity, "密集落点按画质限制灯光和波源数量");
	}
}
