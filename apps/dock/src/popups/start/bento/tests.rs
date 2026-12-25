use super::*;

/// Some to move about.
fn some() -> Vec<StartBlock> {
    vec![b("pins", 0, 0, 8, 5), b("clock", 8, 0, 4, 8), b("places", 0, 5, 8, 3), b("files", 0, 8, 4, 5), b("used", 4, 8, 4, 5), b("media", 8, 8, 4, 5)]
}

fn b(kind: &str, x: i32, y: i32, w: i32, h: i32) -> StartBlock {
    StartBlock { kind: kind.into(), x, y, w, h }
}

/// For the pictures (start/tests.rs).
impl Bento {
    /// The widgets' panels, with their invented samples, in their blocks.
    pub(in super::super) fn demo(&mut self, s: &Settings, grid: &Grid) {
        for (kind, l) in self.blocks.iter().zip(&grid.laid).filter(|(k, _)| !own(&k.kind)).map(|(k, l)| (k.kind.clone(), l)) {
            let inst = settings::WidgetInstance { opts: quick::defaults(&kind).unwrap_or_default(), ..widgets::guest_inst(&kind, s) };
            let mut x = Sample::new(&inst, s, widgets::scale(s)).unwrap();
            let least = x.panel().map_or(0.0, |p| p.w);
            self.panels.insert(kind, (x.panel_in(inner(l)), 0.0, platform::tick_ms(), least));
        }
    }

    /// Being edited; block `i` (its corner) held, if it's to move by `by`.
    pub(in super::super) fn hold(&mut self, i: usize, corner: bool, by: (f32, f32)) {
        let mut e = Edit { was: self.blocks.clone(), ..Default::default() };
        if by.0 != 0.0 {
            let k = self.blocks.remove(i);
            self.blocks.push(k.clone());
            e.drag = Some(Drag { kind: k.kind, corner, from: (0.0, 0.0), rect: [0.0; 4], now: [0.0; 4], base: self.blocks.clone(), pitch: ROW });
        }
        self.edit = Some(e);
    }

    /// The one held, from where it was laid out.
    pub(in super::super) fn grab_at(&mut self, g: &Grid) {
        let d = self.edit.as_mut().unwrap().drag.as_mut().unwrap();
        let k = self.blocks.last().unwrap();
        let px = g.pitch.0;
        d.rect = [B_PAD + k.x as f32 * px, G_TOP + k.y as f32 * ROW, k.w as f32 * px - B_GAP, k.h as f32 * ROW - B_GAP];
    }
}

/// None over another, all inside, each one resting on another or the top.
fn sound(all: &[StartBlock]) {
    for (i, a) in all.iter().enumerate() {
        assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= COLS && a.w >= LEAST.0 && a.h >= LEAST.1, "{a:?}");
        let cols = |o: &StartBlock| a.x < o.x + o.w && o.x < a.x + a.w;
        for o in &all[i + 1..] {
            assert!(!cols(o) || a.y >= o.y + o.h || o.y >= a.y + a.h, "{a:?} over {o:?}");
        }
        assert!(a.y == 0 || all.iter().any(|o| cols(o) && o.y + o.h == a.y), "{a:?} hangs");
    }
    assert!(rows(all) <= MAX_ROWS);
}

#[test]
fn blocks_make_room_and_never_overlap() {
    let at = |all: &[StartBlock], k: &str| all.iter().find(|b| b.kind == k).map(|b| (b.x, b.y)).unwrap();
    let base = some();
    let mut all = base.clone();
    settle(&mut all, None);
    assert_eq!(all, base);
    sound(&base);
    // The clock taken over the pins, by its top: they go under it.
    let to = |x, y| {
        let mut all = base.clone();
        let c = all.iter_mut().find(|b| b.kind == "clock").unwrap();
        (c.x, c.y) = (x, y);
        settle(&mut all, Some("clock"));
        sound(&all);
        all
    };
    let all = to(0, 2);
    assert_eq!((at(&all, "clock"), at(&all, "pins"), at(&all, "media")), ((0, 0), (0, 8), (8, 0)));
    // Not past their middle yet: it goes under them.
    assert_eq!(at(&to(0, 5), "clock"), (0, 5));
    // Anywhere: all of it holds.
    for x in 0..=8 {
        for y in 0..15 {
            to(x, y);
        }
    }
    // Bigger, over all the columns: the others go down.
    let mut all = base.clone();
    all[1] = b("clock", 0, 0, 12, 4);
    settle(&mut all, Some("clock"));
    sound(&all);
    assert_eq!(at(&all, "pins"), (0, 4));
    // Another one goes where there's most room; none once it's full.
    let mut all = with(&base, "weather", (4, 3)).unwrap();
    sound(&all);
    assert!(all.last().unwrap().y == 13);
    // Wider: the ones beside it are narrower, or under it when they can't be.
    let wider = |least: i32| {
        let mut all = base.clone();
        all[0].w = 9;
        squeeze(&mut all, "pins", 8, |_| least);
        settle(&mut all, Some("pins"));
        sound(&all);
        all[1].clone()
    };
    assert_eq!(wider(3), b("clock", 9, 0, 3, 8));
    assert_eq!(wider(4), b("clock", 8, 5, 4, 8));
    while let Some(more) = with(&all, &format!("x{}", all.len()), (6, 4)) {
        sound(&more);
        all = more;
    }
    assert!(rows(&all) > MAX_ROWS - 4);
}

/// Each holds, ends level at the bottom, and shows the weather only with a city.
#[test]
fn the_arrangements_are_whole() {
    let mut s = Settings::default();
    assert!(!factory(&s).iter().any(|b| b.kind == "weather"));
    s.widgets = vec![settings::WidgetInstance { opts: serde_json::json!({"place": {"name": "x", "lat": 1.0, "lon": 1.0}}), ..widgets::guest_inst("weather", &s) }];
    assert!(factory(&s).iter().any(|b| b.kind == "weather"));
    for i in 0..STYLES.len() {
        let all = style(i, true);
        sound(&all);
        assert!(all.iter().all(|b| about(&b.kind, false).is_some()));
        // No holes: they take every cell.
        assert_eq!(all.iter().map(|b| b.w * b.h).sum::<i32>(), COLS * rows(&all), "{}", STYLES[i].0);
    }
}

#[test]
fn broken_blocks_load() {
    let load = |blocks: Vec<StartBlock>| load(&Settings { start_blocks: blocks, ..Default::default() });
    let factory = || factory(&Settings::default());
    assert_eq!(load(vec![]), factory());
    assert_eq!(load(vec![b("nonsense", 0, 0, 4, 4)]), factory());
    let all = load(vec![b("pins", -4, -9, 99, 0), b("clock", 11, 0, 5, 900), b("clock", 0, 0, 4, 4), b("media", 3, i32::MAX / 2, 1, 4), b("???", 0, 0, 1, 1)]);
    sound(&all);
    assert_eq!(all.iter().map(|b| b.kind.as_str()).collect::<Vec<_>>(), ["pins"]); // (no room for a clock that tall, nor under it)
    // Every kind there is has a name and an icon.
    for k in OWN.iter().map(|o| o.0).chain(OFFERED) {
        let (name, icon) = about(k, true).unwrap();
        assert!(!name.is_empty() && icon.starts_with('M'), "{k}");
    }
}

#[test]
fn everything_is_inside_the_box() {
    let prog = |i: usize| Prog { name: format!("App {i}"), key: format!("k{i}") };
    let (pins, freq): (Vec<Prog>, Vec<Prog>) = ((0..30).map(prog).collect(), (20..40).map(prog).collect());
    let l = Lists { pins: &pins, freq: &freq, files: &freq[..8], names: [""; 3] };
    let every: Vec<StartBlock> = vec![b("pins", 0, 0, 6, 5), b("used", 6, 0, 6, 3), b("files", 0, 5, 4, 5), b("apps", 4, 5, 4, 7), b("places", 8, 3, 3, 5), b("clock", 8, 8, 4, 5)];
    for (w, h) in [(1904.0, 1000.0), (1350.0, 700.0), (944.0, 470.0)] {
        for blocks in [some(), every.clone()] {
            for editing in [false, true] {
                let me = Bento { blocks: blocks.clone(), edit: editing.then(Edit::default), ..Default::default() };
                let btns: Vec<Btn> = if editing {
                    [(Act::Undo, 120.0), (Act::Done, 90.0)].into_iter().chain((0..STYLES.len()).map(|i| (Act::Style(i, i == 0), 0.0))).chain((0..14).map(|i| (Act::Add(i.to_string()), 130.0))).map(|(a, w)| (a, String::new(), "", w)).collect()
                } else {
                    vec![(Act::Edit, String::new(), "", 36.0)]
                };
                let g = Geo::of(Kind::Bento, w, h, 80.0);
                let (g, c, grid) = arrange(&g, Show::Home, &l, 120.0, &me, btns);
                assert!(g.h <= h && g.w <= w);
                let inside = |[x, y, w, h]: [f32; 4], r: [f32; 4]| x >= r[0] - 0.5 && y >= r[1] - 0.5 && x + w <= r[0] + r[2] + 0.5 && y + h <= r[1] + r[3] + 0.5;
                for (hot, r) in &c.controls {
                    assert!(inside(*r, [0.0, 0.0, g.w, g.h]), "{hot:?} {r:?} {} {}", g.w, g.h);
                }
                for l in &grid.laid {
                    assert!(l.rows.2 == 0 || l.rows.1 == 0 || l.tiles.len() > 0, "{l:?}");
                    assert!(c.tiles[l.tiles.clone()].iter().all(|t| inside([t.x, t.y, t.w, t.h], l.rect)));
                }
                // The blocks end over the buttons that add one, and those don't touch the blocks.
                let low = grid.laid.iter().map(|l| l.rect[1] + l.rect[3]).fold(0.0, f32::max);
                assert!(!editing || low <= grid.style_y, "{low} {}", grid.style_y);
                assert!(g.search[2] > 100.0);
            }
        }
    }
}

/// The keys: through the blocks, moving and resizing the one marked, taking it out and back.
#[test]
fn edited_by_keys_and_pointer() {
    crate::settings_app::headless::in_memory();
    let mut apps = Apps::new(64);
    let s = Settings { start_menu: "bento".into(), search_index: false, ..settings::parse(None) };
    let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    let mut st = Start::default();
    st.build(&mut apps, RECT { top: 1032, ..mon }, None, 600, &menu::At { dock: "main".into(), mon, scale: 1.0, hz: 60, up: true, edge: Position::Bottom }, &s);
    let blocks = |st: &Start| st.open.as_ref().unwrap().bento.blocks.clone();
    let click = |st: &mut Start, apps: &mut Apps, h: Hot| {
        let o = st.open.as_ref().unwrap();
        let [x, y, w, h] = o.cells.at(h);
        assert!(w > 0.0);
        let (x, y) = ((x + w / 2.0 + o.g.pad) as i32, (y + h / 2.0 + o.g.pad_y) as i32);
        _ = st.msg(Msg::Move(x, y), apps);
        _ = st.msg(Msg::Down(Button::Left, x, y), apps);
        _ = st.msg(Msg::Up(Button::Left, x, y), apps);
        (x, y)
    };
    click(&mut st, &mut apps, Hot::Btn(0)); // the pencil
    assert!(st.open.as_ref().unwrap().bento.edit.is_some());
    // The pins: wider, then shorter, then out; what's typed goes nowhere.
    _ = st.msg(Msg::Char('a' as u32), &mut apps);
    let pins = |st: &Start| blocks(st).iter().position(|b| b.kind == "pins");
    let hold = |st: &mut Start| st.open.as_mut().unwrap().hot = pins(st).map(Hot::Block);
    hold(&mut st);
    st.edit_with(VK_RIGHT, false, true);
    let k = blocks(&st)[pins(&st).unwrap()].clone();
    assert_eq!((k.w, k.h), (9, 5));
    sound(&blocks(&st));
    st.edit_with(VK_UP, false, true);
    assert_eq!(blocks(&st)[pins(&st).unwrap()].h, 4);
    st.edit_with(VK_DELETE, false, false);
    assert!(pins(&st).is_none());
    st.blocks_changed(&mut apps);
    // Its button is there now: back in.
    let add = st.open.as_ref().unwrap().grid.buttons.iter().position(|b| b.0 == Act::Add("pins".into())).unwrap();
    click(&mut st, &mut apps, Hot::Btn(add));
    assert!(pins(&st).is_some());
    sound(&blocks(&st));
    // By the pointer: the clock to the left edge.
    let o = st.open.as_ref().unwrap();
    let i = o.bento.blocks.iter().position(|b| b.kind == "clock").unwrap();
    let ([x, y, ..], pad) = (o.grid.laid[i].rect, (o.g.pad, o.g.pad_y));
    let from = ((x + 40.0 + pad.0) as i32, (y + 40.0 + pad.1) as i32);
    _ = st.msg(Msg::Down(Button::Left, from.0, from.1), &mut apps);
    _ = st.msg(Msg::Move(60, from.1), &mut apps);
    let o = st.open.as_ref().unwrap();
    assert!(o.bento.model.iter().filter(|b| b.held).map(|b| b.kind).eq(["clock"]));
    _ = st.msg(Msg::Up(Button::Left, 60, from.1), &mut apps);
    assert_eq!(blocks(&st).iter().find(|b| b.kind == "clock").unwrap().x, 0);
    sound(&blocks(&st));
    // An arrangement, another, back to its own, and done.
    let before = blocks(&st);
    let press = |st: &mut Start, apps: &mut Apps, a: fn(&Act) -> bool| {
        let i = st.open.as_ref().unwrap().grid.buttons.iter().position(|b| a(&b.0)).unwrap();
        click(st, apps, Hot::Btn(i));
    };
    press(&mut st, &mut apps, |a| *a == Act::Style(2, false));
    assert!(same(&blocks(&st), &style(2, city(&s))));
    press(&mut st, &mut apps, |a| *a == Act::Style(1, false));
    assert!(same(&blocks(&st), &style(1, city(&s))));
    press(&mut st, &mut apps, |a| *a == Act::Undo);
    assert_eq!(blocks(&st), before);
    // Saved, in the tests' own folder.
    assert!(!settings::path().starts_with(std::env::var_os("APPDATA").unwrap()));
    press(&mut st, &mut apps, |a| *a == Act::Done);
    assert!(st.open.as_ref().unwrap().bento.edit.is_none());
    assert!(same(&settings::load().start_blocks, &before));
}
