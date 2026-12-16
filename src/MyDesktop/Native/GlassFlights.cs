using System.Diagnostics;
using System.Numerics;
using MyDesktop.Models;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Native;

/// <summary>
/// 图标与投射到玻璃的光照使用同一个起点、时钟和弧线。只传递值，不在渲染线程读窗口和图像。
/// </summary>
internal readonly record struct FlightPath(RECT From, RECT To, long Start)
{
	public static readonly TimeSpan Duration = TimeSpan.FromMilliseconds(520);

	public double Progress(long now) => Math.Max(0, Stopwatch.GetElapsedTime(Start, now) / Duration);

	public static Vector2 Center(RECT r) => new((r.Left + r.Right) * 0.5f, (r.Top + r.Bottom) * 0.5f);

	/// <summary>
	/// 飞行进度 u（0～1）时图像所在的范围：先快后慢地从 from 移到 to，路径向上拱起，中途放大一点。
	/// </summary>
	public RECT Along(double u)
	{
		var from = From;
		var to = To;
		double eased = u < 0.5 ? 4 * u * u * u : 1 - Math.Pow(-2 * u + 2, 3) / 2;
		double arc = Math.Sin(Math.PI * u);
		double fromX = (from.Left + from.Right) / 2.0;
		double fromY = (from.Top + from.Bottom) / 2.0;
		double toX = (to.Left + to.Right) / 2.0;
		double toY = (to.Top + to.Bottom) / 2.0;
		double distance = Math.Sqrt((toX - fromX) * (toX - fromX) + (toY - fromY) * (toY - fromY));
		double lift = Math.Min(distance * 0.25, from.Height * 2.5) * arc;
		double x = fromX + (toX - fromX) * eased;
		double y = fromY + (toY - fromY) * eased - lift;
		double width = (from.Width + (to.Width - from.Width) * eased) * (1 + 0.15 * arc);
		double height = (from.Height + (to.Height - from.Height) * eased) * (1 + 0.15 * arc);
		return new RECT((int)Math.Round(x - width / 2), (int)Math.Round(y - height / 2), (int)Math.Round(x + width / 2), (int)Math.Round(y + height / 2));
	}

	// 使用接触前一段弧线的平均速度。缓动终点的水平瞬时速度为零，不能单独代表冲击。
	public float Energy(double progress, float scale, int response)
	{
		if (response == 0)
		{
			return 1;
		}
		double previous = Math.Max(0, progress - 0.22);
		float distance = Vector2.Distance(Center(Along(previous)), Center(Along(progress)));
		float speed = distance / (float)Math.Max(1, scale * (progress - previous) * Duration.TotalMilliseconds);
		return 1 + (Math.Clamp(MathF.Sqrt(speed), 0.45f, 1.65f) - 1) * (response * 0.01f);
	}
}

internal readonly record struct GlassFlights
{
	// 最多向着色器提交八处亮斑。临近图标多时优先保留最亮的，避免新起飞的图标挤掉正在落地的光。
	public const int Capacity = 8;
	readonly record struct Light(FlightPath Path, Vector3 Color, float Impact);
	readonly Light[]? _lights;

	GlassFlights(Light[] lights) => _lights = lights;

	public GlassFlights Add(FlightPath path, Vector3 color, float impact = 0)
	{
		var old = _lights.AsSpan();
		int kept = Math.Min(old.Length, 31);
		var next = new Light[kept + 1];
		next[0] = new(path, color, impact);
		old[..kept].CopyTo(next.AsSpan(1));
		return new GlassFlights(next);
	}

	public bool Active(long now) => _lights is { Length: > 0 } && now - _lights[0].Path.Start < Stopwatch.Frequency * FlightPath.Duration.TotalSeconds;

	public int Sample(in GlassFrame frame, long now, GlassStyle style, int motion, Span<Vector4> lamps)
	{
		if (_lights == null || motion == 0 || style.FlightLight == 0 && style.ImpactShape == 0)
		{
			return 0;
		}
		int limit = motion == 1 ? 3 : Capacity;
		int count = 0;
		float scale = frame.Scale;
		foreach (var light in _lights)
		{
			var path = light.Path;
			float t = (float)path.Progress(now);
			if (t >= 1)
			{
				continue;
			}
			float gain, dent;
			RECT rect;
			if (light.Impact > 0)
			{
				rect = path.To;
				float fall = (1 - t) * (1 - t) * MathF.Exp(-3 * t);
				gain = light.Impact * fall;
				dent = gain * MathF.Sin(t * 15) * (style.ImpactShape * 0.01f);
			}
			else
			{
				if (style.FlightLight == 0 || t <= 0.18f)
				{
					continue;
				}
				rect = path.Along(t);
				float u = (t - 0.18f) / 0.82f;
				gain = u * u * (3 - 2 * u) * path.Energy(t, scale, style.VelocityResponse);
				dent = 0;
			}
			float radius = Math.Max(24 * scale, rect.Width) * 1.14f;
			// 空中的光源跟随屏幕轨迹，落地后与涟漪一起固定在分区内。
			var point = FlightPath.Center(rect);
			if (light.Impact <= 0)
			{
				point -= new Vector2(frame.Left, frame.Top);
			}
			float range = 2 * radius;
			if (point.X < -range || point.X > frame.Width + range || point.Y < -range || point.Y > frame.Height + range)
			{
				continue;
			}
			float glow = gain * style.FlightLight * (motion == 1 ? 0.004f : 0.007f);
			if (motion == 1)
			{
				dent *= 0.5f;
			}
			int index = count;
			if (count == limit)
			{
				float least = glow + Math.Abs(dent);
				for (int i = 0; i < count; i++)
				{
					float score = lamps[i * 2].W + Math.Abs(lamps[i * 2 + 1].W);
					if (score < least)
					{
						index = i;
						least = score;
					}
				}
				if (index == count)
				{
					continue;
				}
			}
			else
			{
				count++;
			}
			lamps[index * 2] = new Vector4(point, radius, glow);
			lamps[index * 2 + 1] = new Vector4(light.Color, dent);
		}
		return count;
	}
}
