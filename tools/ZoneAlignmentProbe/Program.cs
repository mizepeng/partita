using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;
using static MyDesktop.Core.ZoneSnap;
using Zone = MyDesktop.Core.ZoneArrangement.Zone;

// 只给生产算法喂物理像素矩形，不创建窗口、接管桌面或读写配置。
int checks = 0;
void Check(bool ok, string name)
{
	if (!ok)
	{
		throw new InvalidOperationException(name);
	}
	checks++;
}

var work = new RECT(0, 0, 1200, 900);
var options = new Options(work, 1, 8, 0, true, true, true);
var snap = new ZoneSnap();
static RECT Box(int x, int y, int width = 160, int height = 100) => new(x, y, x + width, y + height);
static Neighbor Visible(RECT rect) => new(rect, true);
Result Move(RECT raw, List<Neighbor> others, Options? settings = null, Func<RECT, bool>? group = null)
		=> snap.Resolve(raw, raw, 0, 120, 32, settings ?? options, others, ([], []), false, group);
Result Resize(RECT start, RECT raw, int edge, List<Neighbor> others, Options? settings = null, List<int>? widths = null, bool rolled = false)
		=> snap.Resolve(start, raw, edge, 120, 32, settings ?? options, others, (widths ?? [], []), rolled);

var origin = Box(80, 90);
var moved = Proposed(origin, Box(302, 180, 240, 150), 0, 17, -28, 120, 32);
Check(moved.Equals(Box(97, 62, 240, 150)), "移动按绝对位移并保留系统换屏后的尺寸");
for (int edge = WMSZ_LEFT; edge <= WMSZ_BOTTOMRIGHT; edge++)
{
	var resized = Proposed(origin, origin, edge, 1000, -1000, 120, 32);
	Check(resized.Width >= 120 && resized.Height >= 32, "八种缩放均保留最小尺寸");
	Check((resized.Left == origin.Left || resized.Right == origin.Right) && (resized.Top == origin.Top || resized.Bottom == origin.Bottom), "固定对边");
}

var targets = new List<Neighbor> { Visible(Box(100, 50)), Visible(Box(115, 650)) };
var first = Move(Box(104, 270), targets);
Check(first.Bounds.Left == 100 && first.Guides.Any(g => !g.Horizontal && g.At == 100), "同侧边和线一致");
targets.Reverse();
Check(Move(Box(116, 270), targets).Bounds.Left == 100, "越过更近的目标也保留已吸住的线");
Check(Move(Box(119, 270), targets).Bounds.Left == 115, "明显移开后才切换");
var pause = options with { Edges = false, Grid = false, Gap = 0 };
var free = Move(Box(117, 270), targets, pause);
Check(free.Bounds.Left == 117 && free.Guides.Count == 0, "临时解除");
Check(Move(Box(103, 270), targets).Bounds.Left == 100, "解除后重新捕获");
snap.Clear();
var same = new List<Neighbor> { Visible(Box(125, 50)), Visible(Box(115, 650)) };
var tie = Move(Box(120, 270), same);
same.Reverse();
snap.Clear();
Check(tie.Bounds.Equals(Move(Box(120, 270), same).Bounds), "同距不随层级变化");
snap.Clear();
var center = Move(Box(517, 356, 161, 180), []);
Check(center.Bounds.Left == 520 && center.Bounds.Top == 360 && center.Guides.Count == 2, "工作区双轴中心");
var otherCenter = Move(Box(315, 216), [Visible(Box(300, 600, 200))]);
Check(otherCenter.Bounds.Left == 320 && otherCenter.Guides.Any(g => g.At == 400), "异宽分区中心");
var hidden = Move(Box(312, 216), [new(Box(300, 600), false)]);
Check(hidden.Bounds.Left == 312 && hidden.Guides.Count == 0, "隐藏项不出线");
var collision = Move(Box(105, 220), [Visible(Box(100, 220))]);
Check(collision.Bounds.Left == 105 && collision.Guides.Count == 0, "压住邻区时不显示假落点");
var group = Move(Box(105, 220), targets, group: _ => false);
Check(group.Bounds.Left == 105 && group.Guides.Count == 0, "同伴无法随行时不吸附");

var negative = new RECT(-1920, -400, 0, 640);
foreach (double scale in new[] { 1, 1.25, 1.5, 2 })
{
	snap.Clear();
	var opt = options with { Scale = scale, Work = negative, Margin = 32 };
	int margin = (int)(32 * scale);
	var a = Move(Box(-1920, -400), [], opt);
	var b = Move(Box(-160, 540), [], opt);
	Check(a.Bounds.Left == negative.Left + margin && a.Bounds.Top == negative.Top + margin, "负坐标左上留白");
	Check(b.Bounds.Right == -margin && b.Bounds.Bottom == negative.Bottom - margin, "右下避开任务栏");
	var c = Move(Box(-1418 + (int)(scale * 8), -100), [Visible(Box(-1580, -100))], opt);
	Check(c.Bounds.Left == -1420 + (int)(scale * 8) && c.Guides.Any(g => g.Gap && g.To - g.From == 8 * scale), "邻距独立换算");
}
snap.Clear();
var corner = Move(Box(1034, 794), []);
Check(corner.Bounds.Right == work.Right && corner.Bounds.Bottom == work.Bottom && corner.Guides.Count == 2, "默认零留白");
var neighbors = new List<Neighbor> { Visible(Box(30, 120)), Visible(Box(430, 120)) };
var mid = Move(Box(231, 120), neighbors);
Check(mid.Bounds.Left == 230 && mid.Guides.Count(g => g.Gap && g.To - g.From == 40) == 2, "均分两侧");
var extend = Move(Box(826, 120), neighbors);
Check(extend.Bounds.Left == 830 && extend.Guides.Count(g => g.Gap && g.To - g.From == 240) == 2, "延续已有间距");
var vertical = Move(Box(800, 235), [Visible(Box(800, 80)), Visible(Box(800, 380))]);
Check(vertical.Bounds.Top == 230 && vertical.Guides.Count(g => g.Gap && !g.Horizontal && g.To - g.From == 50) == 2, "纵向均分");
var size = Resize(Box(230, 120, 130), Box(230, 120, 157), WMSZ_RIGHT, neighbors);
Check(size.Bounds.Right == 390 && size.Guides.Count(g => g.Gap) == 2, "固定左侧缩放均分");
snap.Clear();
var grid = Resize(origin, Box(80, 90, 213), WMSZ_RIGHT, [], widths: [216]);
Check(grid.Bounds.Right == 296 && grid.Guides.Count == 0, "图标网格用原行列提示");
var held = Resize(origin, Box(80, 90, 225), WMSZ_RIGHT, [Visible(Box(145, 420))], widths: [216]);
Check(held.Bounds.Right == 296 && held.Guides.Count == 0, "网格已吸住时不争抢");
var bypass = Resize(origin, Box(80, 90, 217), WMSZ_RIGHT, [], pause, [216]);
Check(bypass.Bounds.Right == 297, "暂停网格");
var limit = Resize(origin, Box(80, 90, 254), WMSZ_RIGHT, [Visible(Box(300, 90))], widths: [255]);
Check(limit.Bounds.Right == 292 && !limit.Guides.Any(g => !g.Horizontal && g.At != 292), "避让后不画过期目标");
var hard = Resize(origin, Box(80, 90, 254), WMSZ_RIGHT, [Visible(Box(300, 90))], pause);
Check(hard.Bounds.Right == 300 && hard.Guides.Count == 0, "暂停磁吸仍保留防重叠，允许紧贴");
var off = options with { Edges = false, Grid = false };
Check(Resize(origin, Box(80, 90, 254), WMSZ_RIGHT, [Visible(Box(300, 90))], off).Bounds.Right == 292, "关闭磁吸时沿用旧避让间距");
var rolled = Resize(origin, Box(80, 90, 254), WMSZ_RIGHT, [Visible(Box(300, 90))], pause, rolled: true);
Check(rolled.Bounds.Right == 334, "卷起时沿用松手检查占位");
var shrink = Resize(origin, Box(80, 90, 158), WMSZ_RIGHT, [Visible(Box(241, 90))], off);
Check(shrink.Bounds.Right == 238, "旧缝隙小于设置时仍可向内缩小");
var cross = Resize(origin, Box(80, 90, 248, 162), WMSZ_BOTTOMRIGHT, [Visible(Box(300, 250))], off);
Check(cross.Bounds.Right == 328 && cross.Bounds.Bottom == 242, "斜角选择退回较少的一边");

var beyond = LimitSizing(new RECT(-12, -20, 900, 710), WMSZ_TOPLEFT, work, 120, 32);
Check(beyond.Left == 0 && beyond.Top == 0, "左上任务栏");
beyond = LimitSizing(new RECT(30, 30, 1220, 955), WMSZ_BOTTOMRIGHT, work, 120, 32);
var task = Resize(origin, beyond, WMSZ_BOTTOMRIGHT, [], options with { Margin = 28 });
Check(task.Bounds.Right == work.Right - 28 && task.Bounds.Bottom == work.Bottom - 28, "拖到右下任务栏预留边距");
snap.Clear();
var wideGap = Move(Box(262, 200), [Visible(Box(100, 200))], options with { Gap = 24 });
Check(wideGap.Bounds.Left == 284 && wideGap.Guides.Any(g => g.Gap && g.To - g.From == 24), "较大间距时贴近邻区仍可捕获");
var competing = new List<Neighbor> { Visible(Box(179, 210)), Visible(Box(184, 580)) };
snap.Clear();
Check(Move(Box(2, 210), competing).Bounds.Left == 0, "屏幕与邻区同时接近");
Check(Move(Box(12, 210), competing).Bounds.Left == 0, "临近邻区不抢已贴住的屏幕边缘");
Check(Move(Box(20, 210), competing).Bounds.Left == 11, "脱离屏幕边缘后吸住邻区");
snap.Clear();
var both = Move(Box(3, 4), [Visible(Box(160, 5))], options with { Margin = 12 });
Check(!both.Bounds.IntersectsWith(Box(160, 5)) || both.Guides.Count == 0, "屏幕留白冲突不能引入重叠并出线");
var gridOnly = Resize(origin, Box(80, 90, 213), WMSZ_RIGHT, [], options with { Edges = false }, [216]);
Check(gridOnly.Bounds.Right == 296 && gridOnly.Guides.Count == 0, "单独开启网格");
var oldOverlap = Resize(origin, Box(80, 90, 169), WMSZ_RIGHT, [Visible(Box(200, 90)), Visible(Box(92, 400))]);
Check(oldOverlap.Guides.Count == 0, "存量重叠时不报虚假吸附");
Check(limit.Guides.Any(g => !g.Horizontal && g.At == 292) && limit.Guides.Any(g => g.Gap && g.To - g.From == 8), "避让后只画真实邻距");

static Zone Z(int x, int y, int w = 160, int h = 100, bool locked = false) => new(Box(x, y, w, h), locked);
RECT[] Plan(ZoneCommand command, Zone[] selected, ArrangementError expected = ArrangementError.None, params RECT[] obstacles)
{
	var error = ZoneArrangement.Plan(command, selected, work, obstacles, out var result);
	Check(error == expected && result.Length == (expected == ArrangementError.None ? selected.Length : 0), $"{command} 预期 {expected}，得到 {error}");
	return result;
}

foreach (var cmd in Enum.GetValues<ZoneCommand>())
{
	Plan(cmd, [Z(0, 0)], ArrangementError.Selection);
}
Zone[] column = [Z(80, 100), Z(148, 300, 240)];
Zone[] row = [Z(80, 100, 160, 32), Z(430, 180, 160, 120)];
Check(Plan(ZoneCommand.Left, column)[1].Left == 80, "左对齐");
Check(Plan(ZoneCommand.Right, column)[0].Right == 388, "右对齐");
Check(Plan(ZoneCommand.CenterX, column).All(r => r.Left + r.Right == 468), "水平居中");
Check(Plan(ZoneCommand.Top, row)[1].Top == 100, "顶对齐");
Check(Plan(ZoneCommand.Bottom, row)[0].Bottom == 300, "底对齐");
Check(Plan(ZoneCommand.CenterY, row).All(r => r.Top + r.Bottom == 400), "垂直居中含卷起条");
Check(Plan(ZoneCommand.Left, [Z(30, 30), Z(90, 200, locked: true)])[0].Left == 90, "锁定项作锚点");
Plan(ZoneCommand.Left, [Z(30, 30, locked: true), Z(90, 200, locked: true)], ArrangementError.Locked);
Plan(ZoneCommand.CenterX, [Z(0, 0, 120, locked: true), Z(200, 200, 300)], ArrangementError.NoSpace);
Plan(ZoneCommand.DistributeX, row, ArrangementError.Selection);
Plan(ZoneCommand.DistributeY, column, ArrangementError.Selection);
Plan(ZoneCommand.DistributeX, [Z(10, 10), Z(40, 260), Z(100, 500)], ArrangementError.NoSpace);
Plan(ZoneCommand.DistributeX, [Z(10, 10), Z(240, 260, locked: true), Z(810, 500)], ArrangementError.Locked);
Plan(ZoneCommand.Left, [Z(-800, 10), Z(500, 200)], ArrangementError.WorkArea);
Plan(ZoneCommand.Top, [Z(20, 100), Z(1100, 210)], ArrangementError.WorkArea);
Plan(ZoneCommand.Left, row, ArrangementError.None);
Plan(ZoneCommand.Left, [Z(30, 100), Z(400, 120)], ArrangementError.Overlap);
Plan(ZoneCommand.Left, column, ArrangementError.Overlap, Box(0, 300, 120));
var dist = Plan(ZoneCommand.DistributeX, [Z(820, 50, locked: true), Z(20, 50, 150), Z(430, 50, 231)]);
Check(dist[0].Left == 820 && dist[1].Left == 20 && Math.Abs((dist[2].Left - 170) - (820 - dist[2].Right)) == 1, "异宽、奇数净空、乱序、锁定首尾");
var v = Plan(ZoneCommand.DistributeY, [Z(60, 40, 160, 32), Z(60, 120, 160, 148), Z(60, 700)]);
Check(v[0].Top == 40 && v[2].Bottom == 800 && v[1].Top - 72 == 700 - v[1].Bottom, "异高垂直分布");

snap.Clear();
var aligned = Move(Box(198, 120), [Visible(Box(30, 120)), Visible(Box(366, 120))]);
Check(aligned.Guides.Count(g => g.Gap && g.To - g.From == 8) == 2, "固定间距也满足均分时展示两段");
var missing = Move(origin, [], options with { Work = default });
Check(missing.Bounds.Equals(origin) && missing.Guides.Count == 0, "工作区切换失败时取消辅助线");

// 关掉对齐以后只剩基础吸附：屏幕边缘、相邻分区的留缝，以及挨着的分区的边。
var basic = options with { Align = false };
Result Basic(RECT raw, List<Neighbor> others, Options? settings = null)
{
	snap.Clear();
	return Move(raw, others, settings ?? basic);
}
Check(Basic(Box(517, 356, 161, 180), []).Bounds.Equals(Box(517, 356, 161, 180)), "基础吸附不吸工作区中心");
Check(Basic(Box(315, 216), [Visible(Box(300, 600, 200))]).Bounds.Left == 315, "基础吸附不吸远处分区的中心");
Check(Basic(Box(104, 270), targets).Bounds.Left == 104, "基础吸附不吸远处分区的边");
Check(Basic(Box(231, 120), neighbors).Bounds.Left == 231, "基础吸附不均分两侧");
Check(Basic(Box(826, 120), neighbors).Bounds.Left == 826, "基础吸附不延续间距");
Check(Basic(Box(5, 270), []).Bounds.Left == 0, "基础吸附仍吸屏幕边缘");
Check(Basic(Box(20, 270), [], basic with { Margin = 28 }).Bounds.Left == 28, "基础吸附仍有屏幕留白");
Check(Basic(Box(273, 130), [Visible(Box(100, 120))]).Bounds.Left == 268, "基础吸附仍贴邻区并留缝");
var stacked = Basic(Box(105, 233), [Visible(Box(100, 120))]);
Check(stacked.Bounds.Left == 100 && stacked.Bounds.Top == 228, "上下挨着时左右边仍对齐");
stacked = Basic(Box(105, 245), [Visible(Box(100, 120))], basic with { Gap = 24 });
Check(stacked.Bounds.Left == 100 && stacked.Bounds.Top == 244, "留缝较大时仍算挨着");
Check(Basic(Box(105, 270), [Visible(Box(100, 120))]).Bounds.Left == 105, "离开邻区后不再对齐");
snap.Clear();
Check(Resize(origin, Box(80, 90, 317), WMSZ_RIGHT, [Visible(Box(240, 600))], basic).Bounds.Right == 397, "基础吸附缩放时不吸远处分区");
Check(Resize(origin, Box(80, 90, 213), WMSZ_RIGHT, [], basic, [216]).Bounds.Right == 296, "基础吸附不影响图标网格");
Check(Basic(Box(5, 270), [], basic with { Edges = false }).Bounds.Left == 5 && Basic(Box(315, 216), [Visible(Box(300, 600, 200))], options with { Edges = false }).Bounds.Left == 315, "吸附总开关关掉时对齐也不起作用");
Console.WriteLine($"通过 {checks} 项分区对齐检查。");

// 固定种子，重复拖过拥挤的多目标场景。所有出线帧都必须能按最终占位落下。
var random = new Random(20261226);
const int frames = 4000;

// 不用生产代码的判断，直接按几何关系核对这一轴的落点有没有正当来源。
bool Explained(bool x, RECT rect, RECT raw, Options opt, List<Neighbor> others)
{
	static (int Start, int End, int Low, int High) On(RECT r, bool x) => x ? (r.Left, r.Right, r.Top, r.Bottom) : (r.Top, r.Bottom, r.Left, r.Right);
	var (start, end, _, _) = On(rect, x);
	var (_, _, low, high) = On(raw, x);
	var area = On(opt.Work, x);
	int margin = (int)Math.Round(opt.Margin * opt.Scale);
	int gap = (int)Math.Round(opt.Gap * opt.Scale);
	int reach = gap + (int)Math.Round(18 * opt.Scale);
	return start == area.Start + margin || end == area.End - margin || others.Any(o =>
	{
		var n = On(o.Bounds, x);
		return low - reach <= n.High && high + reach >= n.Low && (start == n.End + gap || end == n.Start - gap || start == n.Start || end == n.End);
	});
}

foreach (bool align in new[] { true, false })
{
	random = new Random(20261226);
	snap.Clear();
	for (int i = 0; i < frames; i++)
	{
		var opt = options with { Align = align, Scale = 1 + (i % 5) * 0.25, Gap = random.Next(25), Margin = random.Next(49) };
		var others = Enumerable.Range(0, 10).Select(_ => Visible(Box(random.Next(1000), random.Next(700), random.Next(120, 300), random.Next(50, 150)))).ToList();
		int edge = i % 9;
		var raw = Proposed(origin, origin, edge, random.Next(-100, 950), random.Next(-110, 682), 120, 32);
		var r = snap.Resolve(origin, raw, edge, 120, 32, opt, others, ([190, 260, 330, 400], [180, 260, 340]), false);
		var rect = r.Bounds;
		Check(rect.Width >= 120 && rect.Height >= 32, "随机缩放不小于下限");
		Check(edge != 0 || (rect.Width == raw.Width && rect.Height == raw.Height), "随机移动不改变尺寸");
		Check(r.Guides.Count == 0 || !others.Any(o => o.Bounds.IntersectsWith(rect)), "出线帧不与障碍重叠");
		foreach (var g in r.Guides)
		{
			int low = g.Horizontal ? rect.Top : rect.Left;
			int high = g.Horizontal ? rect.Bottom : rect.Right;
			int lastPixel = (g.Horizontal ? work.Bottom : work.Right) - 1;
			Check(g.To > g.From && (g.Gap || g.At == low || g.At == Math.Min(high, lastPixel) || g.At == low + (high - low) / 2), "辅助线在最终边缘或中心");
		}
		if (edge == 0 && !align)
		{
			Check((rect.Left == raw.Left || Explained(true, rect, raw, opt, others)) && (rect.Top == raw.Top || Explained(false, rect, raw, opt, others)), "基础吸附只落在屏幕边缘和挨着的分区上");
		}
	}
}

const int batches = 500;
for (int i = 0; i < batches; i++)
{
	int count = random.Next(3, 9);
	var zones = Enumerable.Range(0, count).Select(n => Z(10 + n * 140, 80, random.Next(70, 138))).ToArray();
	var result = Plan(ZoneCommand.DistributeX, zones);
	var gaps = result.Zip(result.Skip(1), (a, b) => b.Left - a.Right).ToArray();
	Check(result[0].Left == zones[0].Bounds.Left && result[^1].Right == zones[^1].Bounds.Right, "随机分布保持首尾");
	Check(gaps.Min() >= 0 && gaps.Max() - gaps.Min() <= 1, "随机分布间距误差不超过一个物理像素");
}
Console.WriteLine($"两种吸附各通过 {frames} 组拖动与缩放，另有 {batches} 组异宽分布，累计 {checks} 项断言。");
