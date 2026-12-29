//! The main row's tiles as the dock shows them: the Slint model (Start + one per app),
//! each tile's enter / exit fade, the glide of its neighbours, and drag to reorder.
//! dock.rs owns the geometry and the magnifier; it asks this for the per-tile extras.
use crate::apps::{AppTile, Apps, Band, SEP_EXTRA};
use crate::ui::{DockUi, Tile};
use slint::{Model, VecModel};

/// Enter / exit seconds.
const FADE: f32 = 0.24;
/// Apps coming out of a folder: each starts this much of a fade after the one before it.
const STAGGER: f32 = 0.18;
/// Px the pointer must travel before a press becomes a drag.
const DRAG_AFTER: f32 = 6.0;

pub struct Tiles {
    /// Row identity, Start = 0. Parallel to the model and to the vectors below.
    ids: Vec<u32>,
    /// Each row's icon as extracted (empty: Start, or not extracted yet); the dock draws it
    /// resampled to the exact size it is shown at (resample.rs).
    pub src: Vec<slint::Image>,
    /// Per row: how much bigger than the tile its icon draws (AppTile `room`: a styled icon's
    /// effects around it), 1 for none.
    pub room: Vec<f32>,
    /// Per row: what the model shows besides geometry (icon revision, dots, active, leaving;
    /// taskbar button state).
    sigs: Vec<(u64, Band)>,
    /// Enter / exit progress now and where it goes.
    a: Vec<f32>,
    want: Vec<f32>,
    /// Px a row still has to glide to its slot (it was somewhere else before the list changed).
    shift: Vec<f32>,
    /// No animation for the first list (startup, monitors rebuilt).
    first: bool,
    start_rev: u32,
    /// Extra px after Start when the separator shows.
    pub sep: f32,
    /// Left button went down on this row id at this x.
    press: Option<(u32, f32)>,
    /// Row id being dragged, and the pointer x (window coords).
    pub drag: Option<u32>,
    drag_x: f32,
}

impl Tiles {
    pub fn new() -> Self {
        Tiles { ids: Vec::new(), src: Vec::new(), room: Vec::new(), sigs: Vec::new(), a: Vec::new(), want: Vec::new(), shift: Vec::new(), first: true, start_rev: u32::MAX, sep: 0.0, press: None, drag: None, drag_x: 0.0 }
    }

    /// The apps changed: bring the model and the animation state up to date. Only what differs is
    /// written to the model (an active-app change touches two rows, a title change one).
    pub fn apply(&mut self, model: &VecModel<Tile>, apps: &Apps, key: &str, start_name: &str, ui: &DockUi, icon: f32, pitch: f32) {
        let list = apps.view(key);
        self.src.clear();
        self.src.push(Default::default());
        self.src.extend(list.iter().map(|t| t.img.clone()));
        self.room.clear();
        self.room.push(1.0);
        self.room.extend(list.iter().map(|t| t.room));
        let n = list.len() + 1;
        let ids = std::iter::once(0).chain(list.iter().map(|t| t.id));
        let same_ids = self.ids.len() == n && self.ids.iter().copied().eq(ids.clone());
        // The dot of the window in front (-1: none of its windows is); past the third dot, the last one.
        let lit = |t: &AppTile| -> i32 { t.wins.iter().position(|w| w.hwnd == apps.active).map_or(-1, |p| p.min(2) as i32) };
        let fold = |t: &AppTile| -> i32 {
            match (&t.folder, &t.inside) {
                (Some(_), _) if t.open => 2,
                (Some(_), _) => 1,
                (None, Some(_)) => 3,
                _ => 0,
            }
        };
        let flags = |t: &AppTile| -> u64 { (t.count.min(1023) as u64) << 42 | (fold(t) as u64) << 40 | (t.rev as u64) << 8 | (t.starting as u64) << 6 | (t.wins.len().min(3) as u64) << 4 | ((lit(t) + 1) as u64) << 1 | t.leaving as u64 };

        // `want` follows `leaving` even when the ids stay the same: a closing app keeps its row
        // until it has shrunk away (apps.rs LEAVE), so this is where its exit starts.
        let want: Vec<f32> = std::iter::once(1.0).chain(list.iter().map(|t| if t.leaving { 0.0 } else { 1.0 })).collect();
        if same_ids {
            for (a, (was, now)) in self.a.iter_mut().zip(self.want.iter().zip(&want)) {
                *a = turned(*a, *was, *now);
            }
            self.want = want;
        } else {
            // An app coming out of an open folder: which row that folder is on (it glides out of it).
            let from: Vec<Option<usize>> = std::iter::once(None)
                .chain(list.iter().map(|t| t.inside.as_ref().and_then(|f| list.iter().position(|o| o.folder.as_ref() == Some(f)).map(|p| p + 1))))
                .collect();
            self.sync(ids.collect(), want, pitch, &from);
        }
        self.first = false;
        self.sep = if apps.start.separator && n > 1 { SEP_EXTRA } else { 0.0 };

        let row = |i: usize, old: Option<Tile>| -> Tile {
            let (x, size, dy) = old.map_or((0.0, icon, 0.0), |o| (o.x, o.size, o.dy));
            match i.checked_sub(1).map(|i| &list[i]) {
                None => Tile { name: start_name.into(), kind: 1, x, size, dy, a: 1.0, active: -1, ..Default::default() },
                Some(t) => Tile {
                    img: t.img.clone(),
                    room: t.room,
                    name: (&*t.name).into(),
                    letter: t.name.chars().next().map(String::from).unwrap_or_default().into(),
                    kind: 0,
                    x,
                    size,
                    dy,
                    a: self.a[i],
                    dots: t.wins.len().min(3) as i32,
                    active: lit(t),
                    glow: glow(&t.img),
                    overlay: t.band.overlay.clone(),
                    badge: t.band.badge,
                    blabel: t.band.label.as_str().into(),
                    pstate: t.band.state as i32,
                    progress: t.band.progress,
                    flash: t.band.flash,
                    fold: fold(t),
                    fcount: t.count as i32,
                    starting: t.starting,
                    ftint: t.tint,
                    ftinted: t.tint.alpha() > 0,
                },
            }
        };
        let sigs: Vec<(u64, Band)> = std::iter::once((0, Band::default())).chain(list.iter().map(|t| (flags(t), t.band.clone()))).collect();
        if same_ids && model.row_count() == n {
            for i in 0..n {
                let want_name = if i == 0 { start_name } else { &*list[i - 1].name };
                let name_changed = model.row_data(i).is_some_and(|r| r.name.as_str() != want_name);
                if sigs[i] != self.sigs[i] || name_changed {
                    model.set_row_data(i, row(i, model.row_data(i)));
                }
            }
        } else {
            model.set_vec((0..n).map(|i| row(i, None)).collect::<Vec<_>>());
        }
        self.sigs = sigs;

        if self.start_rev != apps.start.rev {
            self.start_rev = apps.start.rev;
            ui.set_start_icon(apps.start.icon.as_str().into());
            ui.set_start_image(apps.start.image.clone());
            ui.set_start_color(apps.start.color);
            ui.set_accent(apps.start.accent);
        }
    }

    /// The row list changed: surviving rows keep their fade and glide from where they were, new
    /// ones fade in (not on the very first list).
    /// A row's slot grows and shrinks with its fade (`weight`), so the glide only makes up for a
    /// change of order: where a row was before minus where it is now, in slots.
    /// `from[i]`: new row i comes out of the folder on that row (it opened): it starts on the
    /// folder and glides out, a little after the one before it.
    fn sync(&mut self, new: Vec<u32>, want: Vec<f32>, pitch: f32, from: &[Option<usize>]) {
        let old_at: Vec<f32> = (0..self.ids.len()).map(|j| self.before(j)).collect();
        let mut a = Vec::with_capacity(new.len());
        let mut out = 0.0; // how many came out of a folder so far: each starts a little later
        for (i, &id) in new.iter().enumerate() {
            a.push(match self.ids.iter().position(|&o| o == id) {
                Some(j) => turned(self.a[j], self.want[j], want[i]),
                None if self.first => want[i],
                None if from.get(i).copied().flatten().is_some() => {
                    out += 1.0;
                    -STAGGER * (out - 1.0)
                }
                None => 0.0,
            });
        }
        let old: Vec<(u32, f32, f32)> = self.ids.iter().enumerate().map(|(j, &id)| (id, old_at[j], self.shift[j])).collect();
        (self.ids, self.a, self.want) = (new, a, want);
        self.shift = (0..self.ids.len())
            .map(|i| match old.iter().find(|o| o.0 == self.ids[i]) {
                Some(&(id, at, sh)) if Some(id) != self.drag => sh + (at - self.before(i)) * pitch,
                Some(_) => 0.0,
                // Out of its folder: from the folder's slot to its own.
                None => from.get(i).copied().flatten().map_or(0.0, |f| (self.before(f) - self.before(i)) * pitch),
            })
            .collect();
        if self.drag.is_some_and(|d| !self.ids.contains(&d)) {
            (self.drag, self.press) = (None, None);
        }
    }

    /// How much of its slot row `i` takes (0..1): cubic-out in, and the mirror of it out
    /// (shrink-away's easing). Size, opacity and slot width all follow it.
    pub fn weight(&self, i: usize) -> f32 {
        // Below 0: waiting its turn to come out of a folder.
        let (a, w) = (self.a[i].clamp(0.0, 1.0), self.want[i]);
        if w > 0.0 { 1.0 - (1.0 - a).powi(3) } else { a.powi(3) }
    }

    /// Slots taken by the rows before `i`.
    pub fn before(&self, i: usize) -> f32 {
        (0..i.min(self.ids.len())).map(|k| self.weight(k)).sum()
    }

    /// A row is still growing or shrinking: the slots (and the bar) change every frame.
    pub fn fading(&self) -> bool {
        self.a.iter().zip(&self.want).any(|(a, w)| a != w)
    }

    /// Row `i`'s identity (stable across list changes).
    pub fn id(&self, i: usize) -> u32 {
        self.ids[i]
    }

    /// One animation frame. True while a tile still fades or glides.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for i in 0..self.ids.len() {
            if self.a[i] != self.want[i] {
                let d = dt / FADE;
                self.a[i] = if self.want[i] > self.a[i] { (self.a[i] + d).min(self.want[i]) } else { (self.a[i] - d).max(self.want[i]) };
                moving |= self.a[i] != self.want[i];
            }
            if self.shift[i] != 0.0 {
                self.shift[i] *= (-dt / 0.055).exp();
                if self.shift[i].abs() < 0.3 {
                    self.shift[i] = 0.0;
                } else {
                    moving = true;
                }
            }
        }
        moving
    }

    /// Row `i` as drawn, given its magnified centre `c` and size: (left edge, size, lift, opacity).
    pub fn place(&self, i: usize, c: f32, size: f32) -> (f32, f32, f32, f32) {
        let shown = self.weight(i);
        let size = size * shown;
        if self.drag == Some(self.ids[i]) {
            return (self.drag_x - size / 2.0, size, -6.0, shown * 0.85);
        }
        (c + self.shift[i] - size / 2.0, size, 0.0, shown)
    }

    /// Left button down on row `i`.
    pub fn press(&mut self, i: usize, x: f32) {
        // Start (id 0) is only clicked, never dragged (see `drag_to`).
        self.press = self.ids.get(i).map(|&id| (id, x));
    }

    /// Row `i` is dragged from now on, though it wasn't pressed here (out of a folder's panel).
    pub fn grab(&mut self, i: usize) {
        self.drag = self.ids.get(i).copied();
        self.press = self.drag.map(|id| (id, self.drag_x));
    }

    /// Button up over row `over`: Some(true) if it ended a drag, Some(false) if it completes the
    /// click that began on that row.
    pub fn release(&mut self, over: Option<usize>) -> Option<bool> {
        if self.drag.take().is_some() {
            self.press = None;
            return Some(true);
        }
        let (id, _) = self.press.take()?;
        (over.and_then(|i| self.ids.get(i)) == Some(&id)).then_some(false)
    }

    /// Pointer moved to x with the button down: the id being dragged once it left the dead zone.
    pub fn drag_to(&mut self, x: f32) -> Option<u32> {
        let (id, x0) = self.press?;
        if id == 0 {
            return None;
        }
        if self.drag.is_none() {
            if (x - x0).abs() <= DRAG_AFTER {
                return None;
            }
            self.drag = Some(id);
        }
        self.drag_x = x;
        self.drag
    }

    /// Where row id `id` is now.
    pub fn row_of(&self, id: u32) -> Option<usize> {
        self.ids.iter().position(|&o| o == id)
    }
}

/// Where a row's fade goes on from when it turns round (it wanted to be `was`, now `now`): each way
/// has its own curve (`Tiles::weight`), so the same size is elsewhere on the other. (An app opened
/// again as its tile was leaving jumped to another size.)
fn turned(a: f32, was: f32, now: f32) -> f32 {
    if was == now || a <= 0.0 || a >= 1.0 {
        a
    } else if now > 0.0 {
        1.0 - (1.0 - a.powi(3)).cbrt()
    } else {
        (1.0 - (1.0 - a).powi(3)).cbrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_that_turns_round_keeps_its_size() {
        let mut t = Tiles::new();
        t.sync(vec![0, 1], vec![1.0; 2], 50.0, &[]);
        t.first = false;
        t.sync(vec![0, 1], vec![1.0, 0.0], 50.0, &[]);
        t.step(0.06);
        let was = t.weight(1);
        assert!(was > 0.0 && was < 1.0);
        t.sync(vec![0, 1], vec![1.0; 2], 50.0, &[]);
        assert!((t.weight(1) - was).abs() < 1e-4);
        t.step(0.03);
        let was = t.weight(1);
        t.sync(vec![0, 1], vec![1.0, 0.0], 50.0, &[]);
        assert!((t.weight(1) - was).abs() < 1e-4);
    }

    #[test]
    fn new_tile_fades_in_and_neighbours_glide() {
        let mut t = Tiles::new();
        t.sync(vec![0, 1, 2], vec![1.0; 3], 50.0, &[]); // first list: no animation
        assert_eq!((t.a[2], t.shift[2]), (1.0, 0.0));
        t.first = false;
        t.sync(vec![0, 1, 3, 2], vec![1.0; 4], 50.0, &[]); // app 3 opens before app 2
        assert_eq!((t.a[2], t.shift[3]), (0.0, 0.0)); // 3 fades in from an empty slot: 2 hasn't moved yet
        assert_eq!(t.before(3), 2.0);
        let mut frames = 0;
        while t.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 60);
        }
        assert_eq!((t.a[2], t.shift[3]), (1.0, 0.0));
        t.want = vec![1.0, 1.0, 0.0, 1.0]; // 3 closes (same ids): shrinks away, slot and all
        while t.step(1.0 / 60.0) {}
        assert_eq!((t.place(2, 100.0, 40.0).1, t.before(3)), (0.0, 2.0));
        t.sync(vec![0, 1, 2], vec![1.0; 3], 50.0, &[]); // then it's dropped: 2 is already in place
        assert_eq!(t.shift[2], 0.0);
        t.sync(vec![0, 2, 1], vec![1.0; 3], 50.0, &[]); // a drag swaps them: both glide
        assert_eq!((t.shift[1], t.shift[2]), (50.0, -50.0));
    }

    #[test]
    fn a_folder_opens_its_apps_one_after_another() {
        let mut t = Tiles::new();
        t.sync(vec![0, 1, 9], vec![1.0; 3], 50.0, &[]);
        t.first = false;
        // Folder 1 opens: apps 5 and 6 come out of it, before app 9.
        t.sync(vec![0, 1, 5, 6, 9], vec![1.0; 5], 50.0, &[None, None, Some(1), Some(1), None]);
        assert!(t.a[2] == 0.0 && t.a[3] < 0.0); // the second waits its turn
        assert_eq!(t.weight(3), 0.0);
        assert!(t.shift[2] < 0.0); // starts on the folder
        while t.step(1.0 / 60.0) {}
        assert_eq!((t.a[2], t.a[3], t.shift[2]), (1.0, 1.0, 0.0));
    }
}

/// Windows 7's hot-track colour: the icon's dominant hue, from its opaque pixels weighted by
/// saturation (grey icons glow white), brought to full brightness.
fn glow(img: &slint::Image) -> slint::Color {
    let Some(px) = img.to_rgba8() else { return slint::Color::from_rgb_u8(255, 255, 255) };
    let (mut r, mut g, mut b, mut w) = (0f32, 0f32, 0f32, 0f32);
    for p in px.as_slice().iter().filter(|p| p.a > 128) {
        let (pr, pg, pb) = (p.r as f32, p.g as f32, p.b as f32);
        let sat = pr.max(pg).max(pb) - pr.min(pg).min(pb);
        let k = sat * sat;
        (r, g, b, w) = (r + pr * k, g + pg * k, b + pb * k, w + k);
    }
    if w < 1.0 {
        return slint::Color::from_rgb_u8(255, 255, 255);
    }
    let (r, g, b) = (r / w, g / w, b / w);
    let m = r.max(g).max(b).max(1.0);
    slint::Color::from_rgb_u8((r * 255.0 / m) as u8, (g * 255.0 / m) as u8, (b * 255.0 / m) as u8)
}
