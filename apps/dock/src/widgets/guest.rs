//! Widgets' panels as blocks of Start (popups/start/bento.rs): what each holds, live, and its input.
//! A type on the bar lends its own widget (its options, its data); one that isn't gets one with no
//! card, kept after the tray's (`Registry::hosted`) for the next time Start opens.
use super::*;

/// What a block's panel needs from the registry while Start shows it.
pub(super) struct Guest {
    kind: String,
    room: Room,
    /// Its block's content, and the width its panel has by itself (None: not known yet).
    size: (f32, f32),
    least: Option<f32>,
    /// It has something new to draw.
    fresh: bool,
}

/// The widget of type `kind` as Start shows it: the bar's, or one with the type's own options (a
/// tray icon's: the icon's).
pub fn guest_inst(kind: &str, s: &Settings) -> WidgetInstance {
    let icon = HOSTED.iter().find(|(_, k)| *k == kind).map(|(n, _)| (*n, s.tray_system.get(*n).cloned().unwrap_or_default()));
    if let Some((name, c)) = icon {
        return hosted_inst(name, kind, c);
    }
    let own = || WidgetInstance { id: String::new(), kind: kind.into(), place: Place::Tray, group: None, opts: crate::popups::quick::defaults(kind).unwrap_or_default() };
    s.widgets.iter().find(|w| w.kind == kind).cloned().unwrap_or_else(own)
}

impl Registry {
    /// The slot of the widget whose panel stands for type `kind`.
    fn guest_slot(&self, kind: &str) -> Option<usize> {
        self.list.iter().chain(&self.hosted).position(|e| e.kind == kind)
    }

    /// The types Start shows now (none: it closed). Those that come start reading, as when their
    /// panel is open; those that go stop.
    pub fn set_guests(&mut self, kinds: &[&str], s: &Settings) {
        if self.guests.iter().map(|g| g.kind.as_str()).eq(kinds.iter().copied()) {
            return;
        }
        let old = std::mem::take(&mut self.guests);
        for g in old.iter().filter(|g| !kinds.contains(&g.kind.as_str())) {
            self.guest_shown(&g.kind, false);
        }
        let mut old: Vec<Option<Guest>> = old.into_iter().map(Some).collect();
        for &kind in kinds {
            if let Some(g) = old.iter_mut().find(|g| g.as_ref().is_some_and(|g| g.kind == kind)).and_then(Option::take) {
                self.guests.push(g);
                continue;
            }
            if self.guest_slot(kind).is_none() {
                let inst = WidgetInstance { id: format!("{START}{kind}"), ..guest_inst(kind, s) };
                let Some(mut w) = create(&inst, self.demo) else { continue };
                w.configure(&inst, s);
                self.hosted.push(Entry { id: inst.id, kind: kind.into(), place: Place::Tray, card: String::new(), rank: usize::MAX, pop: true, click: false, sys: None, warned: false, w });
            }
            self.guest_shown(kind, true);
            self.guests.push(Guest { kind: kind.into(), room: Room::default(), size: (0.0, 0.0), least: None, fresh: true });
        }
    }

    /// The panel of type `kind` has `size` to fill in Start.
    pub fn size_guest(&mut self, kind: &str, size: (f32, f32)) {
        if let Some(g) = self.guests.iter_mut().find(|g| g.kind == kind && g.size != size) {
            (g.size, g.fresh) = (size, true);
        }
    }

    /// `f` on slot `i`, laid out as Start shows it.
    fn on_guest(&mut self, i: usize, f: impl FnOnce(&mut dyn Widget) -> bool) {
        let size = self.guests.iter().find(|g| self.ent(i).kind == g.kind.as_str()).map(|g| g.size);
        let w = &mut *self.ent_mut(i).w;
        if size.is_some_and(|s| within(s, || f(w))) {
            self.refresh(i);
        }
    }

    /// Type `kind`'s panel is on screen in Start, or no longer is.
    fn guest_shown(&mut self, kind: &str, on: bool) {
        let Some(i) = self.guest_slot(kind) else { return };
        let floats = self.floating(i);
        let e = self.ent_mut(i);
        if e.id.starts_with(START) {
            e.w.seen(on);
        }
        e.w.set_float(on || floats);
        // The ones that read for their panel do it while their card is pointed at.
        let reads = kind == "display" || HOSTED.iter().any(|(_, k)| *k == kind);
        if !on {
            e.w.pop_input(WIn::Leave);
        }
        if reads {
            e.w.input(if on { WIn::Move(-1.0, -1.0) } else { WIn::Leave });
        }
        self.refresh(i);
    }

    /// After a settings change (`sync_hosted`): Start's own widgets go on, but the ones the bar has now.
    pub(super) fn sync_guests(&mut self, old: Vec<Option<Entry>>, s: &Settings) {
        for mut e in old.into_iter().flatten().filter(|e| e.id.starts_with(START)) {
            if self.guest_slot(&e.kind).is_none() {
                e.w.configure(&guest_inst(&e.kind, s), s);
                self.hosted.push(e);
            }
        }
        self.guests.iter_mut().for_each(|g| (g.fresh, g.least) = (true, None));
    }

    /// Slot `i` changed: Start draws its panel again.
    pub(super) fn guest_changed(&mut self, i: usize) {
        let kind = self.ent(i).kind.clone();
        self.guests.iter_mut().filter(|g| kind == g.kind.as_str()).for_each(|g| g.fresh = true);
    }

    /// The pointer on type `kind`'s panel in Start (px of its content box).
    pub fn guest_input(&mut self, kind: &str, ev: WIn) {
        if let Some(i) = self.guest_slot(kind) {
            self.on_guest(i, |w| w.pop_input(ev));
        }
    }

    /// A Slint `action` of that panel. (Start's stays where it is: nothing to detach.)
    pub fn guest_action(&mut self, kind: &str, act: &str, v: f32) {
        if let Some(i) = self.guest_slot(kind).filter(|_| !act.starts_with("float:")) {
            self.on_guest(i, |w| w.pop_action(act, v));
        }
    }

    /// The panels with something new to draw: their type, what they hold (None: nothing now) and how
    /// wide it is by itself, how often they want to be drawn when they move by themselves.
    pub fn take_guests(&mut self) -> Vec<(String, Option<(PopView, f32)>, Option<u32>)> {
        let fresh: Vec<usize> = (0..self.guests.len()).filter(|&g| std::mem::take(&mut self.guests[g].fresh)).collect();
        let mut out = Vec::new();
        for g in fresh {
            let Some(i) = self.guest_slot(&self.guests[g].kind) else { continue };
            let (e, g) = (self.ent(i), &self.guests[g]);
            let least = g.least.or_else(|| e.w.pop(&Room::default()).map(|p| p.w));
            let pv = within(g.size, || e.w.pop(&g.room)).map(|p| (PopView { d: WData { kind: e.kind.clone(), ..p.d }, ..p }, least.unwrap_or(0.0)));
            out.push((g.kind.clone(), pv, e.w.pop_fps()));
            if let Some(g) = self.guests.iter_mut().find(|g| Some(&g.kind) == out.last().map(|o| &o.0)) {
                g.least = least;
            }
        }
        out
    }
}

/// How the ids of Start's own widgets begin.
const START: &str = "start:";

#[cfg(test)]
mod tests {
    use super::*;

    /// Every type's panel is as wide as its block, no taller than by itself when that fits, and as
    /// it was on the bar afterwards.
    #[test]
    fn panels_fill_their_block() {
        crate::settings_app::headless::in_memory();
        let s = Settings::default();
        for t in TYPES.iter().filter(|t| crate::popups::quick::has_panel(t.kind)) {
            let mut x = Sample::new(&guest_inst(t.kind, &s), &s, scale(&s)).unwrap();
            let Some(p) = x.panel() else { continue };
            for size in [(p.w, p.h), (p.w + 60.0, p.h + 90.0), (2.0 * p.w + 40.0, p.h + 90.0), (p.w + 20.0, 180.0)] {
                let q = x.panel_in(size).unwrap();
                assert!((q.w - size.0).abs() < 1.0, "{}: {} in {size:?}", t.kind, q.w);
                assert!(q.h <= p.h.max(size.1) + 1.0, "{}: {} in {size:?}, {} by itself", t.kind, q.h, p.h);
            }
        }
    }
}
