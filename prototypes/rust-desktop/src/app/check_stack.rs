//! 在隔离桌面上检查画面里谁盖着谁，从下到上是：散放图标、亚克力、删掉的分区留下的空壳、分区、飞行的图标、选框和提示线。
//!
//! 画面都从系统合成好的窗口里读。程序自己另外叠一张的话，次序是照着想要的样子写的，看不出图层放反了。

use super::check::*;
use super::check_fences::*;
use super::*;
use crate::align::Guide;
use crate::settings::BackgroundEffect;

/// 一个显示器的两层窗口这一刻合成出来的样子，像素见 [`snapshot::grab`]。
#[derive(Default)]
struct Shot {
	/// 散放图标那一层。
	icons: Vec<u8>,
	/// 分区那一层。
	zones: Vec<u8>,
}

thread_local! {
	static BEFORE: RefCell<Shot> = RefCell::default();
	/// 放在分区上面的东西占着的屏幕范围。
	static SPOT: std::cell::Cell<Rect> = std::cell::Cell::default();
}

/// 离圆角和边框远一点，里面都是不透明的玻璃。
const INSET: i32 = -24;

/// 「工作」和「映射」用液态玻璃，不透明，能看出下面的东西露没露出来。另一组用亚克力。
pub fn prepare_stack(root: &Path) -> Result<Takeover> {
	prepare_with(root, true, |settings| {
		for index in [0, 1] {
			settings.fences[index].set_effect(Some(BackgroundEffect::LiquidGlass));
		}
	})
}

fn grab(app: &App, window: HWND) -> Result<Vec<u8>> {
	snapshot::grab(window, app.screens[0].area.width(), app.screens[0].area.height())
}

fn shoot(app: &App) -> Result<Shot> {
	let s = &app.screens[0];
	Ok(Shot { icons: grab(app, s.ground)?, zones: grab(app, s.canvas)? })
}

fn remember(app: &App) -> Result<()> {
	BEFORE.set(shoot(app)?);
	Ok(())
}

fn pixel(app: &App, pixels: &[u8], point: Point) -> [i32; 4] {
	let area = app.screens[0].area;
	let at = ((point.y - area.top) * area.width() + point.x - area.left) as usize * 4;
	[0, 1, 2, 3].map(|i| i32::from(pixels[at + i]))
}

/// 两张画面在这一块里颜色最多差多少。
fn gap(app: &App, one: &[u8], other: &[u8], area: Rect) -> i32 {
	let points = (area.top..area.bottom).flat_map(|y| (area.left..area.right).map(move |x| Point { x, y }));
	points.map(|p| (0..3).map(|i| (pixel(app, one, p)[i] - pixel(app, other, p)[i]).abs()).max().expect("有三种颜色")).max().unwrap_or(0)
}

/// 颜色是 `color`、不透明度是 `alpha` 的东西盖在记下的画面上，`point` 这里是不是正好是那样。
fn laid(app: &App, pixels: &[u8], before: &[u8], point: Point, color: [u8; 3], alpha: u8) -> bool {
	let (now, under, alpha) = (pixel(app, pixels, point), pixel(app, before, point), f64::from(alpha) / 255.0);
	// 读回来的是蓝绿红。
	(0..3).all(|i| (f64::from(now[i]) - (f64::from(color[2 - i]) * alpha + f64::from(under[i]) * (1.0 - alpha))).abs() < 4.0)
}

/// 被这个分区整个盖住的散放图标。
fn covered(app: &App, title: &str) -> Option<usize> {
	let area = fence(app, title).visible();
	(0..app.screens[0].loose.icons().len()).find(|&i| area.encloses(app.screens[0].loose.picture(i)))
}

/// 没有被任何分区挨着的散放图标。
fn exposed(app: &App) -> Option<usize> {
	let s = &app.screens[0];
	(0..s.loose.icons().len()).find(|&i| !s.visible().iter().any(|f| f.intersect(s.loose.icons()[i].painted()).is_some()))
}

fn glass(app: &App) -> [Rect; 2] {
	["工作", "映射"].map(|t| fence(app, t).visible().inflate(INSET))
}

/// 把分区搬到 `to`，不经过拖动，旁边的图标不会让开。
fn put(app: &mut App, title: &str, to: Point) {
	let index = index(app, title);
	let (s, painter) = (&mut app.screens[0], &app.painter);
	let bounds = s.fences[index].bounds;
	s.place(painter, index, bounds.offset(to.x - bounds.left, to.y - bounds.top), None);
	app.dirty = true;
}

/// 要求存图时，把两层窗口叠在一起存下来。读回来的画面没有透明度，分区里只取分区那一层，亚克力分区也当成不透明的。
fn picture(app: &App, name: &str) -> Result<()> {
	let Some(folder) = &app.sketches else {
		return Ok(());
	};
	let (Shot { icons, zones }, area) = (shoot(app)?, app.screens[0].area);
	let mut all = zones;
	let fences = app.screens[0].visible();
	for (i, (to, from)) in all.as_chunks_mut::<4>().0.iter_mut().zip(icons.as_chunks::<4>().0).enumerate() {
		let point = Point { x: area.left + i as i32 % area.width(), y: area.top + i as i32 / area.width() };
		if !fences.iter().any(|f| f.contains(point)) {
			(0..3).for_each(|i| to[i] = to[i].max(from[i]));
		}
		to[3] = 255;
	}
	snapshot::encode(&all, area.width() as u32, area.height() as u32, &folder.join(name).with_extension("png"))
}

/// 藏起或者露出散放图标，分区不动。
fn fade(app: &mut App, hidden: bool) -> Result<()> {
	app.screens[0].loose.fade(&app.gpu, hidden)?;
	app.dirty = true;
	Ok(())
}

/// 散放图标都藏起来了，分区里面的画面和没藏的时候一样，外面的确实没了。亚克力分区自己是透明的，图标也不能和它画在一起。
fn zones_cover_icons(app: &App) -> bool {
	let Ok(now) = shoot(app) else {
		return false;
	};
	let outside = app.screens[0].loose.picture(exposed(app).expect("刚看过"));
	BEFORE.with_borrow(|before| gap(app, &before.icons, &now.icons, outside) > 60 && ["工作", "映射", "前一个"].into_iter().all(|t| gap(app, &before.zones, &now.zones, fence(app, t).visible().inflate(INSET)) == 0))
}

/// 一个图标停在 `title` 正中，等很久才起飞。
fn wait_to_fly(app: &mut App, title: &str) -> Result<()> {
	let (size, center) = (app.screens[0].loose.icon_size(), middle(fence(app, title).visible()));
	let from = Rect::new(center.x - size / 2, center.y - size / 2, size, size);
	let place = app.screens[0].loose.icons().iter().find_map(|i| i.item.icon).expect("图标都取到了");
	SPOT.set(from);
	app.launch("检查".to_owned(), None, &crate::flight::Flight::new(from, from.offset(200, 100), 60.0), (place, size))
}

/// 那个图标画在分区上面。
fn flier_shown(app: &App) -> bool {
	shoot(app).is_ok_and(|now| BEFORE.with_borrow(|before| gap(app, &before.zones, &now.zones, SPOT.get()) > 60))
}

/// 选框盖住的范围：围着 [`SPOT`]，还在分区里面。
fn banded() -> Rect {
	SPOT.get().inflate(40)
}

/// 选框的边盖在分区上，底盖在分区和飞行的图标上。
fn marquee_on_top(app: &App, pixels: &[u8], before: &[u8]) -> bool {
	let (area, spot) = (banded(), SPOT.get());
	let edge = Point { x: middle(area).x, y: area.top };
	laid(app, pixels, before, edge, [0x60, 0xA5, 0xFA], 0xCC) && [Point { x: area.left + 20, y: area.top + 20 }, middle(spot)].into_iter().all(|p| laid(app, pixels, before, p, [0x3B, 0x82, 0xF6], 0x33))
}

/// 标间距的线，横着，从短竖里侧到另一头，盖住描边。
fn guide() -> Guide {
	let area = banded();
	Guide { horizontal: true, from: area.left, to: area.right, at: middle(area).y, gap: true }
}

fn guide_on_top(app: &App) -> bool {
	let g = guide();
	let Ok(now) = grab(app, app.screens[0].canvas) else {
		return false;
	};
	// 一整条都是金色，包括和描边交叉的地方。
	(g.from..g.to).all(|x| laid(app, &now, &now, Point { x, y: g.at }, [0xFF, 0xCE, 0x55], 0xFF))
}

/// 两个叠着的玻璃分区和程序照次序另外叠的一张一样。
fn in_order(app: &App, top: &str) -> bool {
	let s = &app.screens[0];
	let wanted = s.compose(&app.gpu, &app.painter).and_then(|l| snapshot::read(&app.gpu, &l));
	let (Ok(wanted), Ok(now)) = (wanted, grab(app, s.canvas)) else {
		return false;
	};
	s.order.iter().rev().find(|&&i| ["工作", "映射"].contains(&s.fences[i].tab().group.title.as_str())) == Some(&index(app, top)) && glass(app).iter().all(|&r| gap(app, &wanted, &now, r) <= 3)
}

fn raise(app: &mut App, title: &str) -> Result<()> {
	let index = index(app, title);
	app.dirty = true;
	app.screens[0].bring_to_front(index)
}

/// 鼠标在被盖住的图标上，落到的是分区。
fn falls_on_the_fence(app: &App) -> bool {
	let point = middle(app.screens[0].loose.picture(covered(app, "映射").expect("刚看过")));
	let input = app.screens[0].input;
	ours(app, point) && app.hit(input, point).is_some_and(|(_, hit)| hit.fence() == Some(index(app, "映射"))) && app.item_under(input, point).is_none_or(|at| at.home != Home::Desktop)
}

fn calm(app: &App) -> bool {
	!app.animating() && !app.flying() && !app.dirty && !app.loading()
}

pub fn stacking() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件，动效都做完了", |a| names(a, "映射").len() == 4 && calm(a), 8.0),
		act("「映射」搬到散放图标上，压住「工作」的下边，「前一个」也搬到图标上", |a| {
			put(a, "映射", Point { x: 0, y: 560 });
			put(a, "前一个", Point { x: 0, y: 1150 });
			raise(a, "映射")
		}),
		check("有图标被它们盖住，也有没被盖住的", |a| calm(a) && covered(a, "映射").is_some() && covered(a, "前一个").is_some() && exposed(a).is_some(), 3.0),
		Step::Wait(0.3),
		act("记下画面", |a| {
			picture(a, "散放图标和分区重叠")?;
			remember(a)
		}),
		act("藏起散放图标", |a| fade(a, true)),
		Step::Wait(0.4),
		check("分区盖在散放图标上面，藏不藏图标分区里都一样", zones_cover_icons, 0.5),
		act("露出散放图标", |a| fade(a, false)),
		check("重叠的地方点到的是分区", falls_on_the_fence, 0.5),
		// 两个分区谁在上面。
		check("后放的分区盖住先放的", |a| in_order(a, "映射"), 1.0),
		act("「工作」提到最前", |a| raise(a, "工作")),
		check("「工作」盖住「映射」", |a| calm(a) && in_order(a, "工作"), 1.0),
		act("「映射」提回最前", |a| raise(a, "映射")),
		check("「映射」盖住「工作」", |a| calm(a) && in_order(a, "映射"), 1.0),
		// 飞行的图标、选框和提示线。
		act("记下画面", |a| remember(a)),
		act("一个图标停在「映射」上等着起飞", |a| wait_to_fly(a, "映射")),
		check("飞行的图标在分区上面", flier_shown, 0.5),
		act("记下画面，拉出选框", |a| {
			picture(a, "飞行的图标停在分区上")?;
			remember(a)?;
			a.screens[0].show_marquee(&a.gpu, None, Some(banded()))?;
			a.dirty = true;
			Ok(())
		}),
		check("选框在分区和飞行的图标上面", |a| grab(a, a.screens[0].canvas).is_ok_and(|now| BEFORE.with_borrow(|before| marquee_on_top(a, &now, &before.zones))), 0.5),
		act("换成提示线", |a| {
			picture(a, "选框压着飞行的图标")?;
			a.screens[0].show_marquee(&a.gpu, None, None)?;
			let fence = index(a, "工作");
			a.screens[0].show_guides(&a.gpu, fence, vec![guide()])?;
			a.dirty = true;
			Ok(())
		}),
		check("提示线在最上面，线盖住自己的描边", guide_on_top, 0.5),
		act("都收起来", |a| {
			picture(a, "提示线")?;
			a.screens[0].hide_guides();
			a.flying.clear();
			a.dirty = true;
			Ok(())
		}),
		// 盖住应用的那一层窗口。
		act("「映射」搬到盖住应用的窗口里", |a| {
			let index = index(a, "映射");
			a.dirty = true;
			a.screens[0].lift(&a.gpu, index)
		}),
		Step::Wait(0.3),
		act("记下画面，在里面拉出选框", |a| {
			let index = index(a, "映射");
			BEFORE.set(Shot { icons: Vec::new(), zones: grab(a, a.screens[0].windows()[2])? });
			a.screens[0].show_marquee(&a.gpu, Some(index), Some(banded()))?;
			a.dirty = true;
			Ok(())
		}),
		check("选框也在分区上面", |a| grab(a, a.screens[0].windows()[2]).is_ok_and(|now| BEFORE.with_borrow(|before| marquee_on_top(a, &now, &before.zones))), 0.5),
		act("收起选框，分区放回来", |a| {
			let index = index(a, "映射");
			a.screens[0].show_marquee(&a.gpu, None, None)?;
			a.dirty = true;
			a.screens[0].lower(index)
		}),
		check("放回来还盖着「工作」", |a| calm(a) && in_order(a, "映射"), 1.0),
		// 删掉的分区留下的空壳。
		act("「映射」让开", |a| {
			SPOT.set(fence(a, "映射").visible());
			put(a, "映射", Point { x: 1700, y: 200 });
			Ok(())
		}),
		check("停下来", calm, 1.0),
		Step::Wait(0.3),
		act("记下画面，它原来的地方留下空壳，先不缩小", |a| {
			remember(a)?;
			let index = index(a, "映射");
			let was = a.screens[0].fences[index].bounds;
			let spot = SPOT.get();
			put(a, "映射", Point { x: spot.left, y: spot.top });
			a.screens[0].leave_shell(&a.gpu, index, now() + 1.5)?;
			put(a, "映射", Point { x: was.left, y: was.top });
			Ok(())
		}),
		Step::Wait(0.3),
		check("空壳在别的分区下面", |a| {
			let _ = picture(a, "删掉的分区留下空壳");
			let Ok(now) = shoot(a) else {
				return false;
			};
			let over = fence(a, "工作").visible().inflate(INSET);
			let free = Rect { top: over.bottom + 60, ..SPOT.get() }.inflate(INSET);
			a.screens[0].wisping() && BEFORE.with_borrow(|before| gap(a, &before.zones, &now.zones, free) > 20 && gap(a, &before.zones, &now.zones, over) == 0)
		}, 0.0),
		check("空壳消失", calm, 3.0),
		Step::Quit,
	]);
	steps
}
