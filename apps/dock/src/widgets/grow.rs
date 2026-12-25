//! A widget's bubble growing into its panel, and back (the Islands design, `Settings::islands`).
//!
//! The panel's window opens behind the bar's at its final size, over the bubble too: what grows is
//! the box drawn in it (mod.slint `WidgetPop`), from the bubble to the panel. The bubble turns into
//! it: its card and its glass, the bar's, fade as the panel's content comes in, over all of the box,
//! and the others make room (bar/layout.rs `part`, bar/dock.rs `Dock::part`). Both windows draw from
//! one progress, [`Grown::t`], a spring that goes a little past and back; nothing runs once it
//! arrives, and the pointer over the panel is then the panel's ([`Layered::hole`]). Where it can't (a panel too big for the room, the
//! flat look, Windows' animations off, an edge-to-edge or vertical bar) the panel opens as usual.
use crate::bar::dock::MELT;
use super::{Anchor, POP_EDGE, POP_PAD_X, POP_PAD_Y, WidgetPop};
use zlagdock_core::settings::Position;
use slint::Color;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT};

/// The panel's corner at most (logical px); the bubble's own if it's less round.
const CORNER: f32 = 18.0;
/// Around the content, besides its padding: the corners are rounder than an ordinary panel's.
pub(crate) const RIM: f32 = 7.0;
/// What the window has around the panel for the spring to go past it: each side, and away from the bar.
pub(super) const SLACK: (f32, f32) = (12.0, 32.0);
/// The springs' (speed, damping: 1 doesn't bounce), opening and closing: across the bar ahead of
/// along it as it opens and after it as it closes, like a drop.
const OPEN: [(f32, f32); 2] = [(20.0, 0.62), (15.5, 0.64)];
const CLOSE: [(f32, f32); 2] = [(18.0, 0.7), (22.0, 0.8)];
/// Something big going past by as much would swing: damped at least this.
const HEAVY: f32 = 0.8;
/// How much rounder it is halfway.
const DROP: f32 = 16.0;
/// The content comes in from this far, towards the bar.
const RISE: f32 = 26.0;

/// The bubble a panel grows out of.
#[derive(Clone, Copy, PartialEq)]
pub struct Origin {
    pub dock: HWND,
    /// Where it rests, screen px.
    pub rect: RECT,
    /// Its corner (logical px).
    pub radius: f32,
    /// The panel's background (glass.rs `surface`).
    pub bg: Color,
}

impl Origin {
    /// Where the content's box starts, down the window (logical px).
    pub(super) fn top(&self, a: &Anchor) -> f32 {
        RIM + if a.edge == Position::Top { 0.0 } else { SLACK.1 }
    }

    /// The box of a panel whose content is `w` x `h` (logical px): over the bubble, centred on it
    /// and towards the inside of the screen, [`POP_EDGE`] from the monitor's sides (or as near as the
    /// bubble is). A wider bubble shrinks to it. None: it doesn't fit.
    pub(super) fn window(&self, a: &Anchor, (w, h): (f32, f32)) -> Option<RECT> {
        let px = |v: f32| (v * a.scale).round() as i32;
        let (b, m, edge) = (self.rect, a.mon, px(POP_EDGE));
        let cx = px(w + 2.0 * (POP_PAD_X + RIM));
        let cy = px(h + 2.0 * (POP_PAD_Y + RIM)).max(b.bottom - b.top);
        let (lo, hi) = (b.left.min(m.left + edge), b.right.max(m.right - edge));
        let (top, bottom) = if a.edge == Position::Top { (b.top, b.top + cy) } else { (b.bottom - cy, b.bottom) };
        let fits = if a.edge == Position::Top { bottom <= m.bottom - edge } else { top >= m.top + edge };
        if cx > hi - lo || !fits {
            return None;
        }
        let left = ((b.left + b.right - cx) / 2).clamp(lo, hi - cx);
        Some(RECT { left, top, right: left + cx, bottom })
    }
}

/// The window for box `r`: [`SLACK`] around it, but on the bar's side; as much more on both sides as
/// a wider bubble (`b`) sticks out.
pub(super) fn slack(r: RECT, b: RECT, a: &Anchor) -> RECT {
    let px = |v: f32| (v * a.scale).round() as i32;
    let (x, y) = (px(SLACK.0) + (r.left - b.left).max(b.right - r.right).max(0), px(SLACK.1));
    let (up, down) = if a.edge == Position::Top { (0, y) } else { (y, 0) };
    RECT { left: r.left - x, top: r.top - up, right: r.right + x, bottom: r.bottom + down }
}

/// Something on its way from 0 to 1 or back, a little past and there.
#[derive(Clone, Copy, Default)]
pub(super) struct Spring {
    at: f32,
    /// /s.
    v: f32,
}

impl Spring {
    fn step(&mut self, to: f32, (w, z): (f32, f32), dt: f32) {
        let n = (dt / 0.001).ceil();
        for _ in 0..n as u32 {
            self.v += (w * w * (to - self.at) - 2.0 * z * w * self.v) * dt / n;
            self.at += self.v * dt / n;
        }
        if (self.at - to).abs() < 0.002 && self.v.abs() < 0.05 {
            *self = Spring { at: to, v: 0.0 };
        }
    }
}

/// A bubble grown into its panel, or on the way.
pub struct Grown {
    pub slot: usize,
    pub dock: HWND,
    /// The panel's left and right on screen.
    pub ends: (i32, i32),
    /// 0 the bubble, 1 the panel: its width, which the others make room for, and its height.
    pub(super) wide: Spring,
    pub(super) tall: Spring,
    pub(super) hz: u32,
    /// The bubble as the bar draws it now, making room for another too (screen px).
    pub(super) bubble: RECT,
    /// Where `t` goes (0 or 1), and when it last moved (None: from the next frame).
    to: f32,
    last: Option<Instant>,
    /// Its window is drawn for the first time, the slowest frame: before starting.
    fresh: bool,
    heavy: bool,
}

impl Grown {
    pub(crate) fn new(slot: usize, o: &Origin, hz: u32) -> Self {
        Grown { slot, dock: o.dock, ends: (o.rect.left, o.rect.right), wide: Spring::default(), tall: Spring::default(), hz, bubble: o.rect, to: 1.0, last: None, fresh: true, heavy: false }
    }

    /// Something big (Start): it hardly bounces.
    pub(crate) fn heavy(self) -> Self {
        Grown { heavy: true, ..self }
    }

    /// Go to `to` (0 or 1) from wherever it is, at the speed it has.
    pub(crate) fn head(&mut self, to: f32) {
        self.to = to;
    }

    pub(crate) fn moving(&self) -> bool {
        self.wide.at != self.to || self.tall.at != self.to
    }

    /// Along the bar.
    pub(crate) fn t(&self) -> f32 {
        self.wide.at
    }

    /// Across it.
    pub(crate) fn tall(&self) -> f32 {
        self.tall.at
    }

    /// The panel is there (it may still be settling): it takes the pointer, not the bar over it.
    pub(super) fn open(&self) -> bool {
        self.to == 1.0 && self.tall.at > 0.95
    }

    /// Back in its bubble: nothing left of it.
    pub(crate) fn gone(&self) -> bool {
        self.to == 0.0 && !self.moving()
    }

    pub(crate) fn step(&mut self, now: Instant) {
        if std::mem::take(&mut self.fresh) || !self.moving() {
            self.last = None;
            return;
        }
        // A frame that came late slows it down instead of making it jump.
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.05));
        let [wide, tall] = if self.to > 0.0 { OPEN } else { CLOSE }.map(|(w, z)| (w, if self.heavy { z.max(HEAVY) } else { z }));
        self.wide.step(self.to, wide, dt);
        self.tall.step(self.to, tall, dt);
    }
}

/// Give `ui` what doesn't change while it grows: the part beside the content, the look.
pub(super) fn dress(ui: &WidgetPop, o: &Origin, a: &Anchor) {
    use slint::ComponentHandle;
    ui.set_grow(true);
    ui.set_shown(true); // no fade of its own
    ui.set_content_y(o.top(a));
    let p = ui.global::<crate::ui::Panel>();
    p.set_bg(o.bg);
    p.set_rim(RIM);
    p.set_radius(0.0); // the box's corners cut what reaches them
}

/// A panel `t` of the way: how much its content shows, how far from its place it is (logical px,
/// towards the bar), and how blurred everything in it is ([`Layered::melt`], px).
pub(crate) fn look(t: f32, scale: f32) -> (f32, f32, f32) {
    (((t - 0.2) / 0.4).clamp(0.0, 1.0), (1.0 - t) * RISE, (1.0 - t).max(0.0) * 1.6 * MELT * scale)
}

/// Draw `ui`, whose panel is `to` in a window at `pos`, as far as `g` is (screen px). What to blur
/// of it ([`Layered::melt`]): its content forms out of what the card melted into.
pub(super) fn shape(ui: &WidgetPop, o: &Origin, a: &Anchor, (pos, to): (POINT, RECT), g: &Grown) -> (RECT, f32) {
    let (t, b) = (g.tall.at, g.bubble);
    // Whole pixels. Back past its bubble only the others are seen to bounce.
    let mix = |from: i32, to: i32, t: f32| (from as f32 + (to - from) as f32 * t.max(0.0)).round() as i32;
    let (l, r) = (mix(b.left, to.left, g.wide.at) - pos.x, mix(b.right, to.right, g.wide.at) - pos.x);
    let (u, d) = (mix(b.top, to.top, t) - pos.y, mix(b.bottom, to.bottom, t) - pos.y);
    ui.set_gx(l as f32 / a.scale);
    ui.set_gy(u as f32 / a.scale);
    ui.set_gw((r - l) as f32 / a.scale);
    ui.set_gh((d - u) as f32 / a.scale);
    let round = o.radius + (o.radius.min(CORNER) - o.radius) * t.clamp(0.0, 1.0) + DROP * (t.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
    ui.set_gr(round.min((r - l).min(d - u) as f32 / a.scale / 2.0));
    let (reveal, rise, blur) = look(t, a.scale);
    ui.set_content_y(o.top(a) + if a.edge == Position::Top { -rise } else { rise });
    ui.set_reveal(reveal);
    (RECT { left: l, top: u, right: r, bottom: d }, blur)
}

#[cfg(test)]
mod tests {
    use super::super::{Entry, Registry, TYPES, WIn, card_key};
    use super::*;
    use crate::bar::dock::{Dock, Monitor};
    use crate::platform::{Button, Msg};
    use zlagdock_core::settings::{Place, Settings, WidgetInstance};
    use slint::ComponentHandle;
    use std::time::Duration;
    use windows::Win32::Foundation::SIZE;

    /// An Islands bar on a `w` x `h` monitor with widgets `kinds` and their sample data, in memory.
    fn bar(kinds: &[&str], (w, h): (i32, i32), scale: f32) -> (Dock, Registry) {
        crate::settings_app::headless::in_memory();
        let mut s = zlagdock_core::presets::apply(&Settings::default(), zlagdock_core::presets::template("islands").unwrap());
        let mut r = Registry { seen: Some(true), accent: crate::widgets::util::accent(&s), ..Default::default() };
        for (rank, &kind) in kinds.iter().enumerate() {
            let inst = WidgetInstance { id: kind.into(), kind: kind.into(), place: Place::Bubble, group: None, opts: Default::default() };
            let mut w = (TYPES.iter().find(|t| t.kind == kind).unwrap().demo)(&inst);
            w.configure(&inst, &s);
            r.list.push(Entry { id: kind.into(), kind: kind.into(), place: Place::Bubble, card: card_key(&inst), rank, pop: true, click: true, sys: None, warned: false, w });
            s.widgets.push(inst);
        }
        r.data.set_vec(r.list.iter().map(|e| r.row(e)).collect::<Vec<_>>());
        r.relay();
        let mon = Monitor { rect: RECT { left: 0, top: 0, right: w, bottom: h }, key: "main".into(), device: String::new(), scale, hz: 144 };
        let mut d = Dock::headless(mon, &s);
        r.apply(&d.ui);
        d.set_widgets(r.layout());
        // Any glass, for what it costs to draw (without this PC's wallpaper).
        let size = d.ui.window().size();
        let mut glass = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(size.width, size.height);
        glass.make_mut_slice().fill(slint::Rgba8Pixel { r: 30, g: 40, b: 80, a: 255 });
        d.ui.set_glass_image(slint::Image::from_rgba8_premultiplied(glass));
        d.ui.set_tint(Color::from_argb_u8(0, 0, 0, 0));
        (d, r)
    }

    /// What app.rs does in a frame.
    fn frame(d: &mut Dock, r: &mut Registry, now: Instant) {
        r.grow(now);
        d.part(r.grown(d.hwnd()));
        d.step(0.007, None);
        r.follow(d);
        slint::platform::update_timers_and_animations();
        r.frame();
        d.render();
    }

    fn click(d: &Dock, r: &mut Registry, slot: usize) {
        for ev in [WIn::Move(20.0, 5.0), WIn::Down(Button::Left, 20.0, 5.0), WIn::Up(Button::Left, 20.0, 5.0)] {
            r.input(d.hwnd(), Some(slot), d.widget_anchor(slot), ev);
        }
    }

    #[test]
    fn a_bubble_grows_the_others_make_room_and_come_back() {
        let (mut d, mut r) = bar(&["clock", "ai", "media"], (1920, 1080), 1.0);
        let t0 = Instant::now();
        let mut n = 0;
        let mut run = |d: &mut Dock, r: &mut Registry, frames: usize| {
            for _ in 0..frames {
                n += 7;
                frame(d, r, t0 + Duration::from_millis(n));
            }
        };
        run(&mut d, &mut r, 60);
        let rest: Vec<_> = (0..3).map(|i| d.bubble(i).unwrap().1).collect();
        let free = |d: &Dock, a: usize, by: (i32, i32)| {
            let b = d.bubble(a).unwrap().0;
            b.right + 8 <= by.0 || b.left >= by.1 + 8
        };
        click(&d, &mut r, 1);
        assert!(r.held() && r.grown_up() && r.animating().is_some());
        run(&mut d, &mut r, 10);
        let g = &r.grown[0];
        assert!(g.t() > 0.0 && g.tall.at < 1.0, "on its way");
        run(&mut d, &mut r, 20);
        assert!(r.grown[0].tall.at > 1.0, "a little past");
        run(&mut d, &mut r, 90);
        let ends = r.grown[0].ends;
        assert!(r.grown[0].t() == 1.0 && ends.1 - ends.0 > rest[1].right - rest[1].left);
        assert!(free(&d, 0, ends) && free(&d, 2, ends) && d.bubble(1).unwrap().0 == rest[1]);
        assert!(r.animating().is_none(), "nothing runs once it's open");
        // Straight to another's: that one opens while this one closes, and only one is left.
        click(&d, &mut r, 2);
        assert!(r.pop.as_ref().is_some_and(|p| p.slot == 2) && r.closing.is_some());
        run(&mut d, &mut r, 110);
        assert!(r.grown.len() == 1 && r.closing.is_none());
        assert!(free(&d, 0, r.grown[0].ends) && free(&d, 1, r.grown[0].ends));
        // Where a click closes it: its bubble's place, but for its controls. (They aren't pressed
        // here: they'd pause what this PC plays.)
        let spots = |r: &Registry| -> (Vec<(i32, i32)>, Vec<(i32, i32)>) {
            let SIZE { cx, cy } = r.pop.as_ref().unwrap().layer.size;
            (0..cy).step_by(6).flat_map(|y| (0..cx).step_by(6).map(move |x| (x, y))).partition(|&(x, y)| r.free(x, y))
        };
        let taken = |r: &Registry, (x, y): (i32, i32)| {
            let (p, (ox, oy)) = (r.pop.as_ref().unwrap(), r.pop.as_ref().unwrap().inset());
            !r.ent(p.slot).w.pop_grab(x as f32 - ox - POP_PAD_X, y as f32 - oy - POP_PAD_Y)
        };
        let (free, not) = spots(&r);
        assert!(free.len() > 20 && not.iter().any(|&s| taken(&r, s)) && !free.iter().any(|&s| taken(&r, s)));
        // The clock's: a click elsewhere on the panel leaves it open, one there closes it. Every
        // bubble is then where it was, nothing left.
        click(&d, &mut r, 0);
        run(&mut d, &mut r, 110);
        let click_at = |r: &mut Registry, x: i32, y: i32| {
            for m in [Msg::Move(x, y), Msg::Down(Button::Left, x, y), Msg::Up(Button::Left, x, y)] {
                r.pop_msg(HWND::default(), m);
            }
        };
        let (free, not) = spots(&r);
        for &(x, y) in not.iter().step_by(7) {
            click_at(&mut r, x, y);
            assert!(r.pop.is_some() && r.held(), "a click at {x}, {y} closed it");
        }
        click_at(&mut r, free[free.len() / 2].0, free[free.len() / 2].1);
        run(&mut d, &mut r, 110);
        assert!(r.pop.is_none() && r.closing.is_none() && r.grown.is_empty() && r.animating().is_none());
        assert!((0..3).all(|i| d.bubble(i).unwrap() == (rest[i], rest[i])));
        // The quick editor: its Widget tab leaves the card on the bar, its Panel tab opens the panel,
        // and it stands in the same place for both. A click on the card changes neither.
        let a = d.widget_anchor(0).unwrap();
        let beside = r.pin(0, a, true);
        click(&d, &mut r, 0);
        run(&mut d, &mut r, 10);
        assert!(r.pop.is_none() && r.grown.is_empty() && beside.left >= rest[0].right);
        assert_eq!(r.pin(0, d.widget_anchor(0).unwrap(), false), beside);
        run(&mut d, &mut r, 110);
        assert!(r.pop.is_some() && r.grown[0].t() == 1.0);
        r.pin(0, d.widget_anchor(0).unwrap(), true);
        run(&mut d, &mut r, 110);
        assert!(r.pop.is_none() && r.grown.is_empty());
        r.unpin();
    }

    /// A tray icon's panel comes out of the tray's island, joined to it, and goes back; the bar stays.
    #[test]
    fn a_tray_icons_panel_pours_out_of_its_island() {
        use crate::popups::pour::Pours;
        let (mut d, mut r) = bar(&["clock", "notifications"], (1920, 1080), 1.0);
        d.set_tray_width(120.0);
        for kind in ["network", "battery"] {
            let inst = WidgetInstance { id: format!("tray-{kind}"), kind: kind.into(), place: Place::Tray, group: None, opts: Default::default() };
            let mut w = (TYPES.iter().find(|t| t.kind == kind).unwrap().demo)(&inst);
            w.configure(&inst, &Settings::default());
            r.hosted.push(Entry { id: inst.id, kind: kind.into(), place: Place::Tray, card: String::new(), rank: usize::MAX, pop: true, click: false, sys: Some("network"), warned: false, w });
        }
        let t0 = Instant::now();
        let mut n = 0;
        let mut run = |d: &mut Dock, r: &mut Registry, frames: usize| {
            for _ in 0..frames {
                n += 7;
                r.pour_step(t0 + Duration::from_millis(n));
                let mut out = vec![];
                r.poured(d.hwnd(), &mut out);
                d.pour(0.0, out);
                frame(d, r, t0 + Duration::from_millis(n));
                r.pour_follow(d);
            }
        };
        run(&mut d, &mut r, 60);
        let shot = |d: &Dock, r: &Registry, name: &str| {
            if let Some(out) = std::env::var_os("ZLAGDOCK_SHOTS") {
                picture(d, r, (1920, 1080), &std::path::PathBuf::from(out).join(format!("tray-{name}.png")));
            }
        };
        let rest: Vec<_> = (0..2).map(|i| d.bubble(i).unwrap()).collect();
        let ctx = d.tray_ctx();
        let icon = |i: usize| ctx.slot(30.0 * i as f32, 28.0);
        let island = d.island_at(icon(0).left).unwrap().1.rect;
        r.open(2, d.tray_anchor(icon(0)));
        assert!(r.pop.as_ref().unwrap().a.pour.is_some());
        run(&mut d, &mut r, 6);
        shot(&d, &r, "coming");
        assert!(r.pouring() && r.animating().is_some());
        run(&mut d, &mut r, 100);
        shot(&d, &r, "open");
        assert!(!r.pouring());
        let p = r.pop.as_ref().unwrap();
        let at = p.rect();
        assert!(p.pour.is_some() && r.animating().is_none(), "nothing runs once it's open");
        assert!(at.bottom < island.top && at.left < island.right && at.right > island.left, "over its island");
        // Its content is where the clicks look for it.
        let (ox, oy) = p.inset();
        assert_eq!((p.layer.pos.x + ox as i32, p.layer.pos.y + oy as i32), (at.left + RIM as i32, at.top + RIM as i32));
        assert!((0..2).all(|i| d.bubble(i).unwrap() == rest[i]), "the others stay");
        // On to the next icon: one goes back while the other comes, then only that one.
        r.close();
        r.open(3, d.tray_anchor(icon(1)));
        run(&mut d, &mut r, 6);
        shot(&d, &r, "next");
        assert!(r.closing.is_some());
        run(&mut d, &mut r, 100);
        assert!(r.closing.is_none() && r.pop.as_ref().is_some_and(|p| p.slot == 3));
        // Back in, and out again before it's there: the same window.
        r.close();
        run(&mut d, &mut r, 6);
        r.open(3, d.tray_anchor(icon(1)));
        assert!(r.closing.is_none());
        run(&mut d, &mut r, 100);
        r.close();
        run(&mut d, &mut r, 100);
        assert!(r.pop.is_none() && r.closing.is_none() && !r.pouring() && r.animating().is_none());
    }

    /// A press by an island's end, off its only card, is the card's; in the tray's, the nearest icon's.
    #[test]
    fn all_of_an_island_is_its_cards() {
        use crate::bar::dock::Action;
        let (mut d, mut r) = bar(&["clock", "notifications"], (1920, 1080), 1.0);
        d.set_tray_width(60.0);
        let t0 = Instant::now();
        (1..40).for_each(|n| frame(&mut d, &mut r, t0 + Duration::from_millis(8 * n)));
        let b = d.bubble(1).unwrap().0;
        let y = (b.top + b.bottom) / 2 - d.layer.pos.y;
        for x in [b.left + 1, (b.left + b.right) / 2, b.right - 2] {
            let m = Msg::Down(Button::Left, x - d.layer.pos.x, y);
            assert!(matches!(d.on_msg(m), Some(Action::Widget(Some(1), _))), "{x} of {}..{}", b.left, b.right);
        }
        let t = d.island(crate::bar::layout::Seg::Tray).unwrap().rect;
        for (x, at) in [(t.left + 1, 0.0), (t.right - 2, 59.0)] {
            let Some(Action::Tray(i)) = d.on_msg(Msg::Down(Button::Left, x - d.layer.pos.x, y)) else { panic!("{x}: not the tray's") };
            assert!((i.x - at).abs() < 1.5, "{} {at}", i.x);
        }
    }

    /// Run by hand, in an optimized build: the time each frame takes to lay out and draw both
    /// windows (sending them to the screen isn't in it, nor are the apps' icons).
    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_frame_takes() {
        for (name, size, scale) in [("1080p", (1920, 1080), 1.0), ("4K", (3840, 2160), 2.0)] {
            std::thread::spawn(move || {
                let kinds = ["clock", "ai", "media", "weather", "system"];
                let (mut d, mut r) = bar(&kinds, size, scale);
                let mut now = Instant::now();
                for (slot, kind) in kinds.iter().enumerate() {
                    let (mut first, mut all) = (vec![], vec![]);
                    for i in 0..40 {
                        let mut t = Instant::now();
                        click(&d, &mut r, slot); // opens, closes
                        for f in 0..32 {
                            now += Duration::from_micros(6944);
                            if f > 0 {
                                t = Instant::now();
                            }
                            frame(&mut d, &mut r, now);
                            let ms = t.elapsed().as_secs_f32() * 1000.0;
                            if f == 0 && i % 2 == 0 {
                                first.push(ms);
                            } else if r.grown.iter().any(|g| g.moving()) {
                                all.push(ms);
                            }
                        }
                    }
                    let p = |v: &mut Vec<f32>, q: f32| {
                        v.sort_by(f32::total_cmp);
                        v[((v.len() - 1) as f32 * q) as usize]
                    };
                    println!("{name} {kind:8} {} frames: median {:.2} ms, 95 % {:.2} ms, worst {:.2} ms; before it moves (its window made and drawn) {:.2} ms", all.len(), p(&mut all, 0.5), p(&mut all, 0.95), p(&mut all, 1.0), p(&mut first, 0.5));
                }
            })
            .join()
            .unwrap();
        }
    }

    /// The bar and its panels on a `w` x `h` monitor, as a PNG.
    fn picture(d: &Dock, r: &Registry, (w, h): (i32, i32), to: &std::path::Path) {
        let mut px = vec![[70u8, 90, 130]; (w * h) as usize];
        for l in r.closing.iter().map(|c| &c.0).chain(&r.pop).map(|p| &p.layer).chain([&d.layer]) {
            for (j, c) in l.pixels().into_iter().enumerate() {
                let (x, y) = (l.pos.x + j as i32 % l.size.cx, l.pos.y + j as i32 / l.size.cx);
                if x >= 0 && x < w && y >= 0 && y < h {
                    let p = &mut px[(y * w + x) as usize];
                    *p = std::array::from_fn(|k| (c[k] as u32 + p[k] as u32 * (255 - c[3] as u32) / 255).min(255) as u8);
                }
            }
        }
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(to).unwrap()), w as u32, h as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(px.as_flattened()).unwrap();
    }

    /// A widget being dragged (to another place, onto another card), and a thin bar (its widgets on one
    /// line), as PNGs in the folder `ZLAGDOCK_SHOTS`.
    #[test]
    #[ignore = "pictures to look at"]
    fn bar_shots() {
        use crate::platform::Msg;
        let out = std::path::PathBuf::from(std::env::var_os("ZLAGDOCK_SHOTS").expect("ZLAGDOCK_SHOTS: where the pictures go"));
        let size = (2600, 120);
        let kinds: Vec<&str> = ["clock", "ai", "media", "system"].into_iter().chain(TYPES.iter().map(|t| t.kind).filter(|k| !["clock", "ai", "media", "system"].contains(k))).collect();
        let (mut d, mut r) = bar(&kinds, size, 1.0);
        let t0 = Instant::now();
        let mut n = 0;
        let mut run = |d: &mut Dock, r: &mut Registry| {
            for _ in 0..40 {
                n += 8;
                frame(d, r, t0 + Duration::from_millis(n));
            }
        };
        run(&mut d, &mut r);
        let mut s = zlagdock_core::presets::apply(&Settings::default(), zlagdock_core::presets::template("islands").unwrap());
        s.widgets = kinds.iter().map(|k| WidgetInstance { id: (*k).into(), kind: (*k).into(), place: Place::Bubble, group: None, opts: Default::default() }).collect();
        d.saved = Some(s);
        let mid = |d: &Dock, i: usize| {
            let b = d.bubble(i).unwrap().0;
            ((b.left + b.right) / 2 - d.layer.pos.x, (b.top + b.bottom) / 2 - d.layer.pos.y)
        };
        let ((x, y), onto, past) = (mid(&d, 0), mid(&d, 1).0, mid(&d, 2).0);
        d.on_msg(Msg::Down(Button::Left, x, y));
        d.on_msg(Msg::Move(x + 9, y));
        for (name, to) in [("onto", onto), ("past", past + 60)] {
            d.on_msg(Msg::Move(to, y - 6));
            run(&mut d, &mut r);
            picture(&d, &r, size, &out.join(format!("bar-drag-{name}.png")));
        }
        d.arr_cancel();
        let mut s = zlagdock_core::presets::apply(&Settings::default(), zlagdock_core::presets::template("islands").unwrap());
        (s.icon_size, s.bar_size) = (18.0, 26.0);
        for (i, kind) in kinds.iter().enumerate() {
            let inst = WidgetInstance { id: (*kind).into(), kind: (*kind).into(), place: Place::Bubble, group: None, opts: Default::default() };
            r.list[i].w.configure(&inst, &s);
            slint::Model::set_row_data(&*r.data, i, r.row(&r.list[i]));
        }
        d.configure(&s);
        r.relay();
        r.apply(&d.ui);
        d.set_widgets(r.layout());
        run(&mut d, &mut r);
        picture(&d, &r, size, &out.join("bar-thin.png"));
        // The Islands templates, each on a thread of its own: Slint is set up once in each.
        let out = &out;
        for th in zlagdock_core::presets::THEMES.iter().filter(|t| t.section == zlagdock_core::presets::Section::Islands) {
            let draw = move || {
            let s = zlagdock_core::presets::apply_theme(&Settings::default(), th, None, &|k| crate::popups::quick::defaults(k).unwrap_or_default());
            let kinds: Vec<&str> = s.widgets.iter().map(|w| w.kind.as_str()).collect();
            let (mut d, mut r) = bar(&kinds, size, 1.0);
            for (i, inst) in s.widgets.iter().enumerate() {
                r.list[i].w.configure(inst, &s);
                slint::Model::set_row_data(&*r.data, i, r.row(&r.list[i]));
            }
            d.configure(&s);
            r.relay();
            r.apply(&d.ui);
            d.set_widgets(r.layout());
            let t0 = Instant::now();
            (1..40).for_each(|n| frame(&mut d, &mut r, t0 + Duration::from_millis(8 * n)));
            picture(&d, &r, size, &out.join(format!("bar-{}.png", th.id)));
            };
            std::thread::scope(|t| _ = t.spawn(draw).join().unwrap());
        }
    }

    /// A bubble turning into its panel as PNGs in the folder `ZLAGDOCK_SHOTS`, to look at a change.
    #[test]
    #[ignore = "pictures to look at"]
    fn grow_shots() {
        let out = std::path::PathBuf::from(std::env::var_os("ZLAGDOCK_SHOTS").expect("ZLAGDOCK_SHOTS: where the pictures go"));
        let (w, h) = (1500, 640);
        let out = &out;
        let draw = move |edge: Position| {
            let mut n = 0;
            let t0 = Instant::now();
            let (mut d, mut r) = bar(&["clock", "ai", "media", "system"], (w, h), 1.0);
            let mut s = zlagdock_core::presets::apply(&Settings::default(), zlagdock_core::presets::template("islands").unwrap());
            s.position = edge;
            // One wider than its panel.
            let inst = WidgetInstance { id: "system".into(), kind: "system".into(), place: Place::Bubble, group: None, opts: serde_json::json!({ "show": ["cpu", "cores", "ram", "gpu", "gpuTemp", "gpuMem", "disk", "net", "battery"] }) };
            r.list[3].w.configure(&inst, &s);
            slint::Model::set_row_data(&*r.data, 3, r.row(&r.list[3]));
            r.relay();
            r.apply(&d.ui);
            d.configure(&s);
            d.set_widgets(r.layout());
            if edge == Position::Top {
                let inst = WidgetInstance { id: "ai".into(), kind: "ai".into(), place: Place::Bubble, group: None, opts: serde_json::json!({ "sources": ["claude_cli", "codex_local", "cursor", "openai_admin"], "hover": { "style": "rings" } }) };
                r.list[1].w.configure(&inst, &s);
            }
            for slot in [0, 2, 1, 3] {
                click(&d, &mut r, slot);
                for i in 0..70 {
                    n += 8;
                    frame(&mut d, &mut r, t0 + Duration::from_millis(n));
                    if ![1, 4, 7, 11, 16, 22, 69].contains(&i) {
                        continue;
                    }
                    let edge = if edge == Position::Top { "top" } else { "bottom" };
                    picture(&d, &r, (w, h), &out.join(format!("grow-{edge}-{slot}-{i:02}.png")));
                }
            }
        };
        // Slint's platform goes by thread.
        std::thread::scope(|s| [Position::Top, Position::Bottom].map(|e| s.spawn(move || draw(e))).map(|t| t.join().unwrap()));
    }

    fn at(left: i32, w: i32, edge: Position) -> (Origin, Anchor) {
        let (top, bottom) = if edge == Position::Top { (10, 62) } else { (1018, 1070) };
        let rect = RECT { left, top, right: left + w, bottom };
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        (Origin { dock: HWND::default(), rect, radius: 22.0, bg: Color::default() }, Anchor { card: rect, mon, scale: 1.0, edge, hz: 60, grow: None, pour: None })
    }

    #[test]
    fn the_panel_covers_its_bubble_and_stays_on_the_monitor() {
        let win = |left, w, edge, size| {
            let (o, a) = at(left, w, edge);
            o.window(&a, size).map(|r| (r.left, r.top, r.right, r.bottom))
        };
        // Centred on its bubble, up from a bar at the bottom, down from one at the top.
        let size = (272.0, 293.0);
        assert_eq!(win(900, 100, Position::Bottom, size), Some((800, 1070 - 319, 1100, 1070)));
        assert_eq!(win(900, 100, Position::Top, size), Some((800, 10, 1100, 329)));
        // Near a side: 8 px from it, the bubble inside.
        assert_eq!(win(1800, 100, Position::Bottom, size).map(|r| (r.0, r.2)), Some((1612, 1912)));
        assert_eq!(win(2, 100, Position::Bottom, size).map(|r| (r.0, r.2)), Some((2, 302)));
        // A bubble wider than its panel shrinks to it; the window still holds all of it.
        assert_eq!(win(700, 500, Position::Bottom, size).map(|r| (r.0, r.2)), Some((800, 1100)));
        let (o, a) = at(700, 500, Position::Bottom);
        let r = slack(o.window(&a, size).unwrap(), o.rect, &a);
        assert_eq!((r.left, r.right), (688, 1212));
        // Taller or wider than the screen: an ordinary panel.
        assert!(win(900, 100, Position::Bottom, (272.0, 1100.0)).is_none() && win(900, 100, Position::Top, (1950.0, 300.0)).is_none());
    }

    #[test]
    fn it_turns_back_halfway_without_a_jump() {
        let (o, _) = at(900, 100, Position::Bottom);
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut g = Grown::new(0, &o, 60);
        g.step(ms(0)); // its window's first frame: at rest
        g.step(ms(50));
        assert!(g.t() == 0.0 && g.moving() && !g.gone());
        g.step(ms(110));
        let half = g.t();
        assert!(half > 0.2 && half < 1.0);
        // From frame to frame: never far, whichever way it turns.
        let go = |g: &mut Grown, to: f32, from: u64, n: u64| {
            g.head(to);
            (from..from + n).step_by(5).fold((f32::MAX, f32::MIN), |(lo, hi), at| {
                let was = g.t();
                g.step(ms(at));
                assert!((g.t() - was).abs() < 0.1);
                (lo.min(g.t()), hi.max(g.t()))
            })
        };
        go(&mut g, 0.0, 115, 130);
        assert!(!g.gone());
        assert!(g.t() < half);
        // Opened again: a little past the panel (the window has room for it) and there.
        let (_, hi) = go(&mut g, 1.0, 245, 850);
        assert!(hi > 1.03 && hi < 1.09 && g.t() == 1.0 && g.open() && !g.moving());
        let (lo, _) = go(&mut g, 0.0, 1100, 900);
        assert!(lo < -0.01 && lo > -0.06 && g.gone() && !g.moving());
    }
}
