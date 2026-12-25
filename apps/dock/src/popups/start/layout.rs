//! Start's geometry: every kind's measures, `Geo` and its hit tests, where the window goes.
use super::*;

/* ---------------- layout (logical px, box coords) ---------------- */

/// Transparent margin around the box, for its shadow (not on the full one).
pub(super) const PAD: f32 = 14.0;

/* Classic (Windows 7). Metrics after Open-Shell's Win7Aero skin (Src/Skins/Win7Aero7/
SkinDescription.txt, MIT; values only), at 96 DPI with Segoe UI 9 pt (12 px, ~16 px a line). */
pub(super) const BOX_W: f32 = 412.0;
pub(super) const BOX_H: f32 = 535.0;
/// The white pane: x, y, width, height. Under it, on the glass: the search line, shut down.
pub(super) const PANE: [f32; 4] = [6.0, 6.0, 250.0, BOX_H - 48.0];
/// Main_padding=10,10,3,8: the list 10 px in from the box's left and top, 8 px left under it.
pub(super) const LIST_X: f32 = 10.0; // start.slint draws "All Programs" there too
pub(super) const LIST_Y: f32 = 10.0;
pub(super) const CELL_W: f32 = 238.0;
/// Home rows (Main_large_icons=1): 32 px icons 3 px in, 38 tall; the name 1 px past (Main_text_padding=1,3,8,4).
pub(super) const ROW_H: f32 = 38.0;
pub(super) const ROWS: usize = 11;
/// All Programs and search results: 16 px icons 2 px in (Programs_icon_padding=2,2,2,2), 20 tall.
pub(super) const TREE_H: f32 = 20.0;
pub(super) const TREE_ROWS: usize = 22;
/// "All Programs" / "Back" / "See more results": 26 tall (Programs_button_text_padding=1,5,8,5),
/// 4 px over the pane's bottom; its line 4 px over it.
pub(super) const MORE_H: f32 = 26.0;
pub(super) const MORE_Y: f32 = PANE[1] + PANE[3] - 4.0 - MORE_H;
pub(super) const RIGHT_X: f32 = PANE[0] + PANE[2];
/// The user's picture frame: Windows 7's is 56 square, a 4 px glass edge around the 48 px
/// picture, standing 26 px over the box's top edge.
pub(super) const FRAME: [f32; 2] = [RIGHT_X + (BOX_W - RIGHT_X - 56.0) / 2.0, -26.0];
/// Main2_padding=3,10,4,8; rows 30 tall (Main2_text_padding=1,7,8,7).
pub(super) const PLACE_X: f32 = RIGHT_X + 3.0;
pub(super) const PLACE_W: f32 = BOX_W - 4.0 - PLACE_X;
pub(super) const PLACES_Y: f32 = 52.0;
pub(super) const PLACE_H: f32 = 30.0;
/// Places from these on sit 10 px lower, past a line (Windows 7's groups: you; libraries |
/// Computer | settings).
pub(super) const PLACE_SEPS: [usize; 2] = [4, 5];
/// The search line and shut down's split button, 24 tall, Main_padding's 8 px off the bottom.
pub(super) const SHUT_X: f32 = RIGHT_X + 10.0;
pub(super) const SHUT_Y: f32 = BOX_H - 8.0 - 24.0;
/// The arrow segment: Shutdown_arrow_padding=7,9 around a 5 px arrow.
pub(super) const ARROW_W: f32 = 21.0;
/// The arrow's submenu (white, WHITE_SUBMENUS=1), over the button, right-aligned with it: rows
/// 22 tall 3 px in, a 7 px line after the third (Windows 7's: Lock | Restart).
pub(super) const SUB_W: f32 = 160.0;
pub(super) const SUB_ROW: f32 = 22.0;
pub(super) const SUB_SEP: usize = 3;

/// The power row: 5 buttons 32 wide, 34 apart.
pub(super) const POWER_W: f32 = 4.0 * 34.0 + 32.0;
/* Windows 10 (`Kind::Tiles`). Measured on a 150 % capture (docs/win10-research/MEASURED.md): medium
tile 100, gap 4, 48 px rail, 36 px list rows, 24 px icons, group heading + gap 40 between groups.
The box size is a default (the user's real one is resizable): (incierto). */
pub(super) const T_W: f32 = 648.0;
pub(super) const T_H: f32 = 600.0;
pub(super) const T_RAIL: f32 = 48.0;
pub(super) const T_LIST_X: f32 = T_RAIL;
/// The strip over the list holds the search field (typing searches, as the taskbar's box does).
pub(super) const T_LIST_Y: f32 = 40.0;
pub(super) const T_CELL_W: f32 = 272.0;
pub(super) const T_ROW: f32 = 36.0;
pub(super) const T_ROWS: usize = ((T_H - T_LIST_Y) / T_ROW) as usize;
pub(super) const T_TILE: f32 = 100.0;
pub(super) const T_GAP: f32 = 4.0;
pub(super) const T_COLS: usize = 3;
pub(super) const T_X: f32 = 324.0;
/// Top of the first group's heading; its tiles are 36 under it.
pub(super) const T_Y: f32 = 14.0;
pub(super) const T_HEAD: f32 = 36.0;
/// Power flyout (Sleep, Shut down, Restart): rows 40 tall, 192 wide, over the power button.
pub(super) const T_SUB_W: f32 = 192.0;
pub(super) const T_SUB_ROW: f32 = 40.0;
pub(super) const TSUB: [(&str, &str, &str, &str); 3] = [
    ("Sleep", "Suspender", "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z", "sleep"),
    ("Shut down", "Apagar", icon::POWER, "shutdown"),
    ("Restart", "Reiniciar", "M4 12a8 8 0 1 0 2.3-5.6M4 4v4h4", "restart"),
];
/// The rail's launchers under the user (documents, pictures, settings): (en, es, glyph, target).
pub(super) const RAIL: [(&str, &str, &str, &str); 3] = [
    ("Documents", "Documentos", "M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z M14 3v5h5", "shell:Personal"),
    ("Pictures", "Imágenes", "M5.5 4h13A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-13A1.5 1.5 0 0 1 5.5 4z M4 16l5-5 4 4 2-2 5 5 M14.5 8.5a1 1 0 1 0 2 0a1 1 0 1 0-2 0", "shell:My Pictures"),
    ("Settings", "Configuración", icon::SLIDERS, "ms-settings:"),
];
/// Rail row `k` from the top of the rail group (0 user ... 4 power), 48 tall each, bottom-aligned.
pub(super) fn rail_y(k: usize) -> f32 {
    T_H - 48.0 * (5 - k) as f32
}

/// Moves `model` (its rows' keys in `keys`) to `new`, keeping each key's row: one that stays
/// changes in place (start.slint glides it to its new place), a new one is added faded out and
/// listed in `reveal` (`Start::frame` fades it in once drawn), one no longer there fades out
/// (`gone`) until `Open::purge` drops it. True if something started fading out. Icons are kept.
pub(super) fn keep(model: &VecModel<StartTile>, keys: &mut Vec<String>, reveal: &mut Vec<String>, new: Vec<(String, StartTile)>) -> bool {
    let mut new: Vec<Option<(String, StartTile)>> = new.into_iter().map(Some).collect();
    let mut fading = false;
    for (i, k) in keys.iter().enumerate() {
        let old = model.row_data(i).unwrap();
        let row = match new.iter_mut().find(|n| n.as_ref().is_some_and(|n| n.0 == *k)).and_then(Option::take) {
            Some((_, t)) => StartTile { img: old.img.clone(), bg: old.bg, tinted: old.tinted, gone: old.gone && reveal.contains(k), ..t },
            None if old.gone => continue,
            None => {
                fading = true;
                StartTile { gone: true, ..old.clone() }
            }
        };
        if row != old {
            model.set_row_data(i, row);
        }
    }
    for (k, t) in new.into_iter().flatten() {
        reveal.push(k.clone());
        keys.push(k);
        model.push(StartTile { gone: true, ..t });
    }
    fading
}

/// A pinned tile: where and how big (box coords), what it launches.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tile {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) key: String,
    pub(super) name: String,
}

/// Where a layout's tiles go: the first one's corner, columns, a cell's size, the gap between
/// cells, a group heading's height (the tiles start that far under it), the lowest a tile may reach,
/// how many of the most used it shows at most.
pub(super) struct TileGeo {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) cols: usize,
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) gap: f32,
    pub(super) head: f32,
    pub(super) bottom: f32,
    pub(super) most: usize,
}

pub(super) const T_GEO: TileGeo = TileGeo { x: T_X, y: T_Y, cols: T_COLS, w: T_TILE, h: T_TILE, gap: T_GAP, head: T_HEAD, bottom: T_H - 8.0, most: 6 };

/// Tiles in groups: the pins, then the most used ones that aren't pinned; each group under a
/// heading (y, label). Whatever doesn't fit is left out.
// ponytail: no scrolling, resizing, folders or small / wide / large sizes: one size of tile.
pub(super) fn tile_cells(tg: &TileGeo, pins: &[Prog], freq: &[Prog], pinned: &str, used: &str) -> (Vec<Tile>, Vec<(f32, String)>) {
    let rest: Vec<&Prog> = freq.iter().filter(|f| !pins.iter().any(|p| p.key.eq_ignore_ascii_case(&f.key))).take(tg.most).collect();
    let groups = [(pinned, pins.iter().collect::<Vec<_>>()), (used, rest)];
    let (mut tiles, mut heads, mut y) = (Vec::new(), Vec::new(), tg.y);
    for (label, g) in groups.iter().filter(|(_, g)| !g.is_empty()) {
        heads.push((y, label.to_string()));
        let top = y + tg.head;
        let mut n = 0;
        for (i, p) in g.iter().enumerate() {
            let ty = top + (i / tg.cols) as f32 * (tg.h + tg.gap);
            if ty + tg.h > tg.bottom {
                break;
            }
            tiles.push(Tile { x: tg.x + (i % tg.cols) as f32 * (tg.w + tg.gap), y: ty, w: tg.w, h: tg.h, key: p.key.clone(), name: p.name.clone() });
            n = i + 1;
        }
        y = top + n.div_ceil(tg.cols) as f32 * (tg.h + tg.gap) + 4.0;
        if y + tg.head + tg.h > tg.bottom {
            break;
        }
    }
    (tiles, heads)
}

/* Windows 8.1 (`Kind::Win8`), at 100 % (docs/win81-research/startscreen): a small tile is 70, a
medium 150 (2 × 2 smalls), a wide 310 × 150, a large 310 × 310, 10 apart: so a grid "unit" is 80.
The first column starts at x = 120 and the first row at y = 185; groups 70 apart; rows 160 a step. */
pub(super) const W8_UNIT: f32 = 80.0;
pub(super) const W8_GAP: f32 = 10.0;
pub(super) const W8_LEFT: f32 = 120.0;
pub(super) const W8_TOP: f32 = 185.0;
/// Between a group's last unit and the next group's first: 70 visible, less the gap a unit has.
pub(super) const W8_GROUPS: f32 = 60.0;
/// A group's title sits this far over its tiles.
pub(super) const W8_HEAD: f32 = 40.0;
/// How far a wheel notch (or Left / Right) scrolls, px.
pub(super) const W8_NOTCH: f32 = 240.0;
/// The Apps view: columns of rows 48 tall, 250 wide, 20 apart, with 30 px icons (Microsoft's "tiny"
/// list icon); the sort button under the title; the search box top right.
pub(super) const W8_APP_W: f32 = 250.0;
pub(super) const W8_APP_GAP: f32 = 20.0;
pub(super) const W8_APP_H: f32 = 48.0;
pub(super) const W8_APP_ICON: f32 = 30.0;
pub(super) const W8_SORT_Y: f32 = 124.0; // start.slint draws it there, 190 wide, 30 tall
pub(super) const W8_SORT_W: f32 = 190.0;
pub(super) const W8_SEARCH_W: f32 = 280.0;
/// The round arrow (Start ↔ Apps) at the bottom left: 32 across, 40 over the screen's bottom.
pub(super) const W8_ARROW: f32 = 32.0;
pub(super) const W8_ARROW_UP: f32 = 40.0;
/// 8.1 Update's power and search buttons right of the user's picture, 40 square: their left
/// edges this far from the screen's right edge (its Start screen at 1366 × 768: the picture ends
/// at 1200, the buttons' centres at 1240 and 1298).
pub(super) const W8_BTN: f32 = 40.0;
pub(super) const W8_POWER_R: f32 = 146.0;
pub(super) const W8_FIND_R: f32 = 88.0;
/// The power button's menu (Sleep, Shut down, Restart: `TSUB`): white, rows 40 tall, 8 px of
/// margin above and under them, centred under the button.
pub(super) const W8_SUB_W: f32 = 160.0;
pub(super) const W8_SUB_ROW: f32 = 40.0;
/// A tile's logo: on a small one, on the others (the icon's own size caps it).
pub(super) const W8_ICON_S: f32 = 32.0;
pub(super) const W8_ICON: f32 = 64.0;

/// A tile size's footprint in units: (columns, rows).
pub(super) fn w8_span(size: &str) -> (usize, usize) {
    match size {
        "small" => (1, 1),
        "wide" => (4, 2),
        "large" => (4, 4),
        _ => (2, 2),
    }
}

/// Rows of medium tiles under the header: Microsoft's rule (215 px of margins, 160 a row, 6 at
/// most), and at least 2 so a large tile always fits. `h`: the window's height, logical px.
pub(super) fn w8_rows(h: f32) -> usize {
    (((h - 215.0) / 160.0).floor().max(2.0) as usize).min(6)
}

/// Where each tile of a group goes in a grid `rows` units tall: the first free spot, column by
/// column. Returns each tile's (column, row) in units and how many columns the group takes.
/// `spans`: (columns, rows) of each.
pub(super) fn w8_pack(spans: &[(usize, usize)], rows: usize) -> (Vec<(usize, usize)>, usize) {
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let free = |taken: &Vec<Vec<bool>>, c: usize, r: usize, w: usize, h: usize| (c..c + w).all(|cc| (r..r + h).all(|rr| !taken.get(cc).is_some_and(|col| col[rr])));
    let (mut at, mut width) = (Vec::with_capacity(spans.len()), 0usize);
    for &(w, h) in spans {
        let h = h.min(rows);
        // A group's columns are a wide tile wide (4 units: two mediums side by side), filled row by
        // row (Windows 8.1's default screen: People and Skype share a row under Sports). A medium
        // takes either half of a row; a small one a quarter of a medium's square, four of them
        // filling it before the next; a wide or large one the whole row.
        let quarters: &[(usize, usize)] = if (w, h) == (1, 1) { &[(0, 0), (1, 0), (0, 1), (1, 1)] } else { &[(0, 0)] };
        let spot = |c0: usize| {
            (0..=rows - h).step_by(2).find_map(|r| {
                (c0..c0 + 4).step_by(2).filter(|&c| c + w <= c0 + 4).find_map(|c| quarters.iter().map(|&(dc, dr)| (c + dc, r + dr)).find(|&(c, r)| r + h <= rows && free(&taken, c, r, w, h)))
            })
        };
        let (c, r) = (0..).step_by(4).find_map(spot).unwrap();
        while taken.len() < c + w {
            taken.push(vec![false; rows]);
        }
        for col in &mut taken[c..c + w] {
            col[r..r + h].fill(true);
        }
        at.push((c, r));
        width = width.max(c + w);
    }
    (at, width)
}

/// The Start screen's tiles in content coordinates (the view scrolls sideways over them): the pins
/// at their stored sizes, then the most used apps that aren't pinned, each group in columns of
/// `w8_rows` rows under a title. The most used fill one column (two with nothing pinned, so the
/// screen isn't bare), the first one wide as Windows 8.1's own screen starts. Returns the tiles,
/// the titles (x, y, label) and where the last tile ends.
pub(super) fn w8_cells(g: &Geo, pins: &[Prog], freq: &[Prog], sizes: &BTreeMap<String, String>, pinned: &str, used: &str) -> (Vec<Tile>, Vec<(f32, f32, String)>, f32) {
    let rows = w8_rows(g.h) * 2;
    // A column holds 2 mediums a row; the wide first one takes the room of two.
    let fit = w8_rows(g.h) * 2 * if pins.is_empty() { 2 } else { 1 } - 1;
    let rest: Vec<&Prog> = freq.iter().filter(|f| !pins.iter().any(|p| p.key.eq_ignore_ascii_case(&f.key))).take(fit).collect();
    let groups: [(&str, Vec<(&Prog, &str)>); 2] = [
        (pinned, pins.iter().map(|p| (p, startdata::tile_size(sizes, &p.key))).collect()),
        (used, rest.into_iter().enumerate().map(|(i, p)| (p, if i == 0 { "wide" } else { "medium" })).collect()),
    ];
    let (mut x, mut tiles, mut heads) = (W8_LEFT, Vec::new(), Vec::new());
    for (label, tl) in groups.iter().filter(|(_, tl)| !tl.is_empty()) {
        let spans: Vec<(usize, usize)> = tl.iter().map(|(_, s)| (w8_span(s).0, w8_span(s).1.min(rows))).collect();
        let (at, cols) = w8_pack(&spans, rows);
        heads.push((x, W8_TOP - W8_HEAD, label.to_string()));
        for (((p, _), &(c, r)), &(w, h)) in tl.iter().zip(&at).zip(&spans) {
            tiles.push(Tile { x: x + c as f32 * W8_UNIT, y: W8_TOP + r as f32 * W8_UNIT, w: w as f32 * W8_UNIT - W8_GAP, h: h as f32 * W8_UNIT - W8_GAP, key: p.key.clone(), name: p.name.clone() });
        }
        x += cols as f32 * W8_UNIT + W8_GROUPS;
    }
    let right = if tiles.is_empty() { W8_LEFT } else { x - W8_GROUPS - W8_GAP };
    (tiles, heads, right)
}

/// Windows 8.1's colour for a desktop app's tile: its icon's dominant colour (the opaque pixels
/// weighted by saturation, as the dock's glow), brought to a saturated, mid-dark shade so the
/// white name reads on it. None for a black, white or grey icon: that tile takes the accent.
pub(super) fn w8_color(img: &Image) -> Option<slint::Color> {
    let px = img.to_rgba8()?;
    let (mut r, mut g, mut b, mut w, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
    for p in px.as_slice().iter().filter(|p| p.a > 128) {
        let (pr, pg, pb) = (p.r as f32, p.g as f32, p.b as f32);
        let sat = pr.max(pg).max(pb) - pr.min(pg).min(pb);
        let k = sat * sat;
        (r, g, b, w, n) = (r + pr * k, g + pg * k, b + pb * k, w + k, n + 1.0);
    }
    // Mostly grey: the mean squared chroma under 40².
    if n < 1.0 || w / n < 1600.0 {
        return None;
    }
    Some(w8_shade(r / w, g / w, b / w))
}

/// That colour's hue at value 0.72 and saturation 0.55 at least.
pub(super) fn w8_shade(r: f32, g: f32, b: f32) -> slint::Color {
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let s = ((hi - lo) / hi.max(1.0)).max(0.55);
    let c = |c: f32| (0.72 * 255.0 * (1.0 - s * (1.0 - (c - lo) / (hi - lo).max(1.0)))).round() as u8;
    slint::Color::from_rgb_u8(c(r), c(g), c(b))
}

/* Grid (Windows 11's two columns). A 60 px strip on top (the user over the left column, the
search over the right one, power at its end); under it the A–Z list on the left and the panel on
the right: "Pinned", 5 columns of icon-over-name cells, a row of folders at its bottom. */
pub(super) const G_W: f32 = 760.0;
pub(super) const G_H: f32 = 640.0;
/// The left column's width; the panel starts there.
pub(super) const G_LEFT: f32 = 228.0;
pub(super) const G_TOP: f32 = 60.0;
/// The right panel: x, y, width, height.
pub(super) const G_PANEL: [f32; 4] = [G_LEFT, G_TOP, G_W - G_LEFT - 12.0, G_H - G_TOP - 12.0];
/// The list: rows 36 tall under the column's "All" heading.
pub(super) const G_LIST_Y: f32 = G_TOP + 32.0;
pub(super) const G_ROW: f32 = 36.0;
/// The power button (36 square) at the strip's right end; its flyout under it, right-aligned.
pub(super) const G_POWER: [f32; 2] = [G_W - 12.0 - 36.0, 12.0];
pub(super) const G_SUB_W: f32 = 180.0;
pub(super) const G_SUB_ROW: f32 = 36.0;
/// The folders' row at the panel's bottom: buttons 36 square, 44 apart, centred.
pub(super) const G_PLACE: f32 = 44.0;
pub(super) const G_PLACES_Y: f32 = G_PANEL[1] + G_PANEL[3] - 8.0 - 36.0;
pub(super) fn g_places_x() -> f32 {
    G_PANEL[0] + (G_PANEL[2] - (G_PLACES.len() as f32 * G_PLACE - 8.0)) / 2.0
}
/// Pinned cells: 5 columns of 96 × 84 inside the panel's 20 px margins, over the folders' row.
pub(super) const G_GEO: TileGeo = TileGeo { x: G_PANEL[0] + 20.0, y: G_PANEL[1] + 10.0, cols: 5, w: 96.0, h: 84.0, gap: 0.0, head: 36.0, bottom: G_PLACES_Y - 12.0, most: 6 };
/// The folders by power (Windows 11's choice of them): (en, es, glyph, what `core::launch` opens).
pub(super) const G_PLACES: [(&str, &str, &str, &str); 7] = [
    ("Settings", "Configuración", icon::SETTINGS, "ms-settings:"),
    ("File Explorer", "Explorador de archivos", icon::FOLDER, "shell:MyComputerFolder"),
    ("Documents", "Documentos", "M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z M14 3v5h5", "shell:Personal"),
    ("Downloads", "Descargas", "M12 4v11M7 10l5 5 5-5M5 20h14", "shell:Downloads"),
    ("Music", "Música", "M9 17V5l10-2v12 M4 17a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0 M14 15a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0", "shell:My Music"),
    ("Pictures", "Imágenes", "M5.5 4h13A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-13A1.5 1.5 0 0 1 5.5 4z M4 16l5-5 4 4 2-2 5 5 M14.5 8.5a1 1 0 1 0 2 0a1 1 0 1 0-2 0", "shell:My Pictures"),
    ("Videos", "Vídeos", "M4.5 6h10A1.5 1.5 0 0 1 16 7.5v9a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 3 16.5v-9A1.5 1.5 0 0 1 4.5 6z M16 10.5l5-3v9l-5-3", "shell:My Video"),
];

/// The layout's launchers (Windows 10's rail, the grid's and the board's folders) and power flyout.
pub(super) fn launchers(kind: Kind) -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
    if kind == Kind::Tiles { &RAIL } else { &G_PLACES }
}
pub(super) fn flyout(kind: Kind) -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
    if kind == Kind::Grid || kind.cards() { &POWER } else { &TSUB }
}

/// Classic's right column: (en, es, glyph shown in the picture's frame while hovered, what
/// `core::launch` opens). The first one is the user, named at runtime.
// ponytail: no Games (shell:Games is gone since Windows 10), no Help and Support.
pub(super) const PLACES: [(&str, &str, &str, &str); 8] = [
    ("", "", "M8 8a4 4 0 1 0 8 0a4 4 0 1 0-8 0 M4.5 20a7.5 7.5 0 0 1 15 0", "shell:Profile"),
    ("Documents", "Documentos", "M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z M14 3v5h5 M9 13h6M9 17h6", "shell:Personal"),
    ("Pictures", "Imágenes", "M5.5 4h13A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-13A1.5 1.5 0 0 1 5.5 4z M4 16l5-5 4 4 2-2 5 5 M14.5 8.5a1 1 0 1 0 2 0a1 1 0 1 0-2 0", "shell:My Pictures"),
    ("Music", "Música", "M9 17V5l10-2v12 M4 17a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0 M14 15a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0", "shell:My Music"),
    ("Computer", "Equipo", "M5 4h14a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 16H5a1.5 1.5 0 0 1-1.5-1.5v-9A1.5 1.5 0 0 1 5 4z M9 20h6M12 16v4", "shell:MyComputerFolder"),
    ("Control Panel", "Panel de control", icon::SLIDERS, "shell:ControlPanelFolder"),
    ("Devices and Printers", "Dispositivos e impresoras", "M7 9V4h10v5 M7 17H5a1.5 1.5 0 0 1-1.5-1.5v-5A1.5 1.5 0 0 1 5 9h14a1.5 1.5 0 0 1 1.5 1.5v5A1.5 1.5 0 0 1 19 17h-2 M7 14h10v6H7z", "shell:::{A8A91A66-3A7D-4424-8D24-04E180695C7A}"),
    ("Default Programs", "Apps predeterminadas", "M5.5 4h13A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-13A1.5 1.5 0 0 1 5.5 4z M8.5 12l2.5 2.5 4.5-5", "ms-settings:defaultapps"),
];

/// (en, es, icon, `core::power` action).
pub(super) const POWER: [(&str, &str, &str, &str); 5] = [
    ("Lock", "Bloquear", "M7 11h10a1.5 1.5 0 0 1 1.5 1.5v6A1.5 1.5 0 0 1 17 20H7a1.5 1.5 0 0 1-1.5-1.5v-6A1.5 1.5 0 0 1 7 11z M8.5 11V8a3.5 3.5 0 0 1 7 0v3", "lock"),
    ("Sleep", "Suspender", "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z", "sleep"),
    ("Restart", "Reiniciar", "M4 12a8 8 0 1 0 2.3-5.6M4 4v4h4", "restart"),
    ("Shut down", "Apagar", icon::POWER, "shutdown"),
    ("Sign out", "Cerrar sesión", "M15 4h3.5A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5H15 M10 8l-4 4 4 4M6 12h10", "signout"),
];
/// Classic's shut-down button: POWER's "shutdown".
pub(super) const SHUTDOWN: usize = 3;

/// Classic's power submenu: (en, es, `core::power` action, or "switch" / "hibernate"). The last
/// one only while hibernation is on.
pub(super) const SUB: [(&str, &str, &str); 6] = [
    ("Switch user", "Cambiar de usuario", "switch"),
    ("Log off", "Cerrar sesión", "signout"),
    ("Lock", "Bloquear", "lock"),
    ("Restart", "Reiniciar", "restart"),
    ("Sleep", "Suspender", "sleep"),
    ("Hibernate", "Hibernar", "hibernate"),
];

/// Top of the power submenu's row `k` (`k` = its row count: its height, less the bottom 3 px).
pub(super) fn sub_row(k: usize) -> f32 {
    3.0 + k as f32 * SUB_ROW + if k >= SUB_SEP { 7.0 } else { 0.0 }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Classic,
    Grid,
    Full,
    Tiles,
    /// Windows 8.1's Start screen (and its Apps view).
    Win8,
    Search,
    Board,
    Side,
    Bento,
}

/// The biggest icon it draws with these settings (logical px): what the apps' are extracted for.
pub fn icon_size(s: &Settings) -> f32 {
    match Kind::of(s) {
        _ if s.start_menu == "windows" => 0.0,
        Kind::Full => 48.0, // `Geo::full`
        Kind::Win8 => W8_ICON,
        _ => 32.0,
    }
}

impl Kind {
    /// What `startMenu` says.
    pub(super) fn of(s: &Settings) -> Kind {
        match s.start_menu.as_str() {
            "grid" => Kind::Grid,
            "full" => Kind::Full,
            "win10" => Kind::Tiles,
            "win8" => Kind::Win8,
            "search" => Kind::Search,
            "board" => Kind::Board,
            "side" => Kind::Side,
            "bento" => Kind::Bento,
            _ => Kind::Classic,
        }
    }

    /// The search box, the board, the side panel and the blocks: laid out by `arrange` (bento.rs has
    /// its own), drawn by one block of start.slint.
    pub(super) fn cards(self) -> bool {
        matches!(self, Kind::Search | Kind::Board | Kind::Side | Kind::Bento)
    }
}

/// Windows 8.1's two screens: the tiles, and every app (the round arrow goes between them).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum View {
    Start,
    Apps,
}

/// One layout's geometry. The box sits `pad` into the window, `pad_y` from its top.
#[derive(Clone, Copy, Debug)]
pub(super) struct Geo {
    pub(super) kind: Kind,
    pub(super) pad: f32,
    pub(super) pad_y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    /// Search line: x, y, width (36 tall; classic 24).
    pub(super) search: [f32; 3],
    /// The apps: first cell's corner, cells on screen (`cols` × `rows`), cell size, icon size.
    pub(super) list_x: f32,
    pub(super) list_y: f32,
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) cell_w: f32,
    pub(super) cell_h: f32,
    pub(super) icon: f32,
    /// Classic: shut down's split button, its button's width (Shutdown_text_padding=10,5,12,6
    /// around the label: set at open).
    pub(super) power_x: f32,
    pub(super) power_y: f32,
    pub(super) shut_w: f32,
    /// The user's avatar (x, y) and the width of the name beside it. Classic: the picture's frame.
    pub(super) user: [f32; 3],
    /// The hovered power button's name: x, y, width.
    pub(super) label: [f32; 3],
    /// Search, board, side: the box at its tallest.
    pub(super) tall: f32,
}

impl Geo {
    pub(super) const CLASSIC: Geo = Geo {
        kind: Kind::Classic,
        pad: PAD,
        pad_y: 4.0 - FRAME[1], // room for the picture over the top edge
        w: BOX_W,
        h: BOX_H,
        search: [PANE[0] + 6.0, SHUT_Y, PANE[2] - 12.0],
        list_x: LIST_X,
        list_y: LIST_Y,
        cols: 1,
        rows: ROWS,
        cell_w: CELL_W,
        cell_h: ROW_H,
        icon: 32.0,
        power_x: SHUT_X,
        power_y: SHUT_Y,
        shut_w: 78.0,
        user: [FRAME[0], FRAME[1], 0.0],
        label: [0.0; 3],
        tall: BOX_H,
    };

    /// Classic in All Programs and search results.
    pub(super) const TREE: Geo = Geo { rows: TREE_ROWS, cell_h: TREE_H, icon: 16.0, ..Geo::CLASSIC };

    pub(super) const GRID: Geo = Geo {
        kind: Kind::Grid,
        pad: PAD,
        pad_y: PAD,
        w: G_W,
        h: G_H,
        search: [G_LEFT, 12.0, G_POWER[0] - 12.0 - G_LEFT],
        list_x: 8.0,
        list_y: G_LIST_Y,
        cols: 1,
        rows: ((G_H - 12.0 - G_LIST_Y) / G_ROW) as usize,
        cell_w: G_LEFT - 16.0,
        cell_h: G_ROW,
        icon: 24.0,
        power_x: G_POWER[0],
        power_y: G_POWER[1],
        shut_w: 0.0,
        // The avatar centred in the strip; the name up to the search.
        user: [16.0, (G_TOP - 30.0) / 2.0, G_LEFT - 16.0 - 38.0 - 12.0],
        label: [0.0; 3],
        tall: G_H,
    };

    /// Windows 10's: the rail at the left, the list, the tiles. No search line (typing searches).
    pub(super) const TILES: Geo = Geo {
        kind: Kind::Tiles,
        pad: PAD,
        pad_y: PAD,
        w: T_W,
        h: T_H,
        search: [0.0, 0.0, 0.0],
        list_x: T_LIST_X,
        list_y: T_LIST_Y,
        cols: 1,
        rows: T_ROWS,
        cell_w: T_CELL_W,
        cell_h: T_ROW,
        icon: 24.0,
        power_x: 0.0,
        power_y: T_H - 48.0,
        shut_w: 0.0,
        user: [9.0, T_H - 48.0 * 5.0 + 9.0, 0.0],
        label: [0.0; 3],
        tall: T_H,
    };

    /// The full-screen one, `w` × `h`: as many 120 × 112 cells as fit, centred. `name_w`: the
    /// user's name, laid out right-aligned against the power row.
    pub(super) fn full(w: f32, h: f32, name_w: f32) -> Geo {
        let (cell_w, cell_h, list_y) = (120.0, 112.0, 128.0);
        let cols = ((w - 96.0) / cell_w).floor().max(1.0) as usize;
        let sw = (w - 48.0).min(520.0);
        let power_x = w - 24.0 - POWER_W;
        Geo {
            kind: Kind::Full,
            pad: 0.0,
            pad_y: 0.0,
            w,
            h,
            search: [(w - sw) / 2.0, 64.0, sw],
            list_x: (w - cols as f32 * cell_w) / 2.0,
            list_y,
            cols,
            rows: ((h - list_y - 24.0) / cell_h).floor().max(1.0) as usize,
            cell_w,
            cell_h,
            icon: 48.0,
            power_x,
            power_y: 20.0,
            shut_w: 0.0,
            user: [power_x - 20.0 - 38.0 - name_w, 21.0, name_w],
            label: [power_x, 56.0, POWER_W],
            tall: h,
        }
    }

    /// What's under box point (x, y); list cells as on-screen indexes.
    pub(super) fn hit(&self, x: f32, y: f32) -> Option<Hot> {
        let (c, r) = ((x - self.list_x) / self.cell_w, (y - self.list_y) / self.cell_h);
        if c >= 0.0 && r >= 0.0 && (c as usize) < self.cols && (r as usize) < self.rows {
            return Some(Hot::Row(r as usize * self.cols + c as usize));
        }
        if self.kind == Kind::Classic {
            return self.classic_hit(x, y);
        }
        if self.kind == Kind::Tiles {
            return self.rail_hit(x, y);
        }
        if self.kind == Kind::Grid {
            return self.grid_hit(x, y);
        }
        if self.kind.cards() {
            return None; // its buttons: `Cells::controls`
        }
        // The user (avatar and name): their profile.
        if x >= self.user[0] && x < self.user[0] + 38.0 + self.user[2].min(120.0) && y >= self.user[1] && y < self.user[1] + 30.0 {
            return Some(Hot::User);
        }
        let px = x - self.power_x;
        let k = (px / 34.0).floor();
        (y >= self.power_y && y < self.power_y + 32.0 && k >= 0.0 && (k as usize) < POWER.len() && px - k * 34.0 < 32.0).then(|| Hot::Power(k as usize))
    }

    pub(super) fn in_search(&self, x: f32, y: f32) -> bool {
        x >= self.search[0] && x < self.search[0] + self.search[2] && y >= self.search[1] && y < self.search[1] + 36.0
    }
}

impl Geo {
    /// Windows 8.1's, `w` × `h` (the whole monitor): the title at x = 120, the user top right
    /// (their picture 40 square, `name_w` of name left of it, power and search right of it), the
    /// round arrow at the bottom left, the Apps view's search box top right and its columns from
    /// y = 185: as many rows as fit (3 at least).
    pub(super) fn win8(w: f32, h: f32, name_w: f32) -> Geo {
        Geo {
            kind: Kind::Win8,
            pad: 0.0,
            pad_y: 0.0,
            w,
            h,
            search: [w - W8_LEFT - W8_SEARCH_W, 62.0, W8_SEARCH_W],
            list_x: W8_LEFT,
            list_y: W8_TOP,
            cols: 1,
            rows: (((h - W8_TOP - 40.0) / W8_APP_H).floor().max(3.0)) as usize,
            cell_w: W8_APP_W,
            cell_h: W8_APP_H,
            icon: W8_APP_ICON,
            // The arrow: start.slint draws it at `power-x`, `power-y`.
            power_x: W8_LEFT,
            power_y: h - W8_ARROW - W8_ARROW_UP,
            shut_w: 0.0,
            user: [w - W8_POWER_R - 20.0 - 40.0, 60.0, name_w],
            label: [0.0; 3],
            tall: h,
        }
    }

    /// Windows 8.1's power and search buttons: their left edges (y: the user's).
    pub(super) fn w8_buttons(&self) -> [f32; 2] {
        [self.w - W8_POWER_R, self.w - W8_FIND_R]
    }

    /// Windows 8.1's controls under box point (x, y): the arrow, the user, power and search (Start
    /// view), the sort button (Apps view, when `sort` says it is there).
    pub(super) fn w8_ctl(&self, apps: bool, sort: bool, x: f32, y: f32) -> Option<Hot> {
        let inside = |x0: f32, y0: f32, w: f32, h: f32| x >= x0 && x < x0 + w && y >= y0 && y < y0 + h;
        if inside(self.power_x, self.power_y, W8_ARROW, W8_ARROW) {
            return Some(Hot::Apps);
        }
        if !apps && inside(self.user[0] - 10.0 - self.user[2], self.user[1], 50.0 + self.user[2], 40.0) {
            return Some(Hot::User);
        }
        let [power, find] = self.w8_buttons();
        if !apps && inside(power, self.user[1], W8_BTN, W8_BTN) {
            return Some(Hot::Arrow); // opens its menu, as the Windows 10 rail's power button
        }
        if !apps && inside(find, self.user[1], W8_BTN, W8_BTN) {
            return Some(Hot::Find);
        }
        (apps && sort && inside(W8_LEFT, W8_SORT_Y, W8_SORT_W, 30.0)).then_some(Hot::Sort)
    }

    /// The Apps view's app under box point (x, y) when it is scrolled `sx`: its index, column by
    /// column (`rows` to a column). Not checked against how many apps there are.
    pub(super) fn w8_app_at(&self, sx: f32, x: f32, y: f32) -> Option<usize> {
        let (cx, cy) = (x + sx - W8_LEFT, y - self.list_y);
        if cx < 0.0 || cy < 0.0 {
            return None;
        }
        let pitch = W8_APP_W + W8_APP_GAP;
        let (col, row) = ((cx / pitch) as usize, (cy / self.cell_h) as usize);
        (cx - col as f32 * pitch < W8_APP_W && row < self.rows).then(|| col * self.rows + row)
    }
}

impl Geo {
    /// Windows 10's rail: the user, documents, pictures, settings, power (opens its flyout).
    pub(super) fn rail_hit(&self, x: f32, y: f32) -> Option<Hot> {
        if !(0.0..T_RAIL).contains(&x) {
            return None;
        }
        match ((y - rail_y(0)) / 48.0).floor() {
            k if k < 0.0 || y >= T_H => None,
            k if k == 0.0 => Some(Hot::User),
            k if (k as usize) <= RAIL.len() => Some(Hot::Rail(k as usize - 1)),
            _ => Some(Hot::Arrow),
        }
    }

    /// The grid, past its list: the user (avatar and name), power (opens its flyout), a folder.
    pub(super) fn grid_hit(&self, x: f32, y: f32) -> Option<Hot> {
        let inside = |x0: f32, y0: f32, w: f32, h: f32| x >= x0 && x < x0 + w && y >= y0 && y < y0 + h;
        if inside(self.user[0] - 4.0, self.user[1] - 2.0, 46.0 + self.user[2], 34.0) {
            return Some(Hot::User);
        }
        if inside(self.power_x, self.power_y, 36.0, 36.0) {
            return Some(Hot::Arrow);
        }
        let k = ((x - g_places_x()) / G_PLACE).floor();
        (y >= G_PLACES_Y && y < G_PLACES_Y + 36.0 && k >= 0.0 && (k as usize) < G_PLACES.len() && x - g_places_x() - k * G_PLACE < 36.0).then(|| Hot::Rail(k as usize))
    }

    /// The power flyout (Windows 10's over its button at the rail's edge, the grid's under its
    /// button, right-aligned): x, y, width, height; and its row height.
    pub(super) fn tsub(&self) -> ([f32; 4], f32) {
        if self.kind == Kind::Win8 {
            let h = TSUB.len() as f32 * W8_SUB_ROW + 16.0;
            let x = (self.w8_buttons()[0] + W8_BTN / 2.0 - W8_SUB_W / 2.0).min(self.w - 10.0 - W8_SUB_W);
            return ([x, self.user[1] + W8_BTN + 10.0, W8_SUB_W, h], W8_SUB_ROW);
        }
        if self.kind == Kind::Search {
            // Its button is at the bottom: over it.
            let h = POWER.len() as f32 * G_SUB_ROW + 8.0;
            return ([self.power_x + 36.0 - G_SUB_W, self.power_y - 4.0 - h, G_SUB_W, h], G_SUB_ROW);
        }
        if self.kind == Kind::Grid || self.kind.cards() {
            let h = POWER.len() as f32 * G_SUB_ROW + 8.0;
            return ([self.power_x + 36.0 - G_SUB_W, self.power_y + 40.0, G_SUB_W, h], G_SUB_ROW);
        }
        let h = TSUB.len() as f32 * T_SUB_ROW;
        ([0.0, T_H - 48.0 - h, T_SUB_W, h], T_SUB_ROW)
    }

    /// Its row under box point (x, y) (the grid's has 4 px of margin top and bottom, Windows 8.1's 8).
    pub(super) fn tsub_hit(&self, x: f32, y: f32) -> Option<usize> {
        let ([sx, sy, w, h], row) = self.tsub();
        let m = match self.kind {
            Kind::Win8 => 8.0,
            Kind::Classic | Kind::Tiles => 0.0,
            _ => 4.0,
        };
        (x >= sx && x < sx + w && y >= sy + m && y < sy + h - m).then(|| ((y - sy - m) / row) as usize)
    }

    /// Classic, past its list: "All Programs" / "Back" / "See more results", the search line's ×,
    /// a place, shut down or its arrow.
    pub(super) fn classic_hit(&self, x: f32, y: f32) -> Option<Hot> {
        let inside = |x0: f32, y0: f32, w: f32, h: f32| x >= x0 && x < x0 + w && y >= y0 && y < y0 + h;
        if inside(LIST_X, MORE_Y, CELL_W, MORE_H) {
            return Some(Hot::More);
        }
        if inside(self.user[0], self.user[1], 56.0, 56.0) {
            return Some(Hot::User); // the picture's frame
        }
        if inside(self.search[0] + self.search[2] - 22.0, self.search[1], 22.0, 24.0) {
            return Some(Hot::Clear);
        }
        if let Some(j) = (0..PLACES.len()).find(|&j| inside(PLACE_X, place_y(j), PLACE_W, PLACE_H)) {
            return Some(Hot::Place(j));
        }
        if inside(SHUT_X, SHUT_Y, self.shut_w, 24.0) {
            return Some(Hot::Power(SHUTDOWN));
        }
        inside(SHUT_X + self.shut_w, SHUT_Y, ARROW_W, 24.0).then_some(Hot::Arrow)
    }

    /// The power submenu with `n` rows: x, y, height. Over shut down, right-aligned with its arrow.
    pub(super) fn sub(&self, n: usize) -> [f32; 3] {
        let h = sub_row(n) + 3.0;
        [SHUT_X + self.shut_w + ARROW_W - SUB_W, SHUT_Y - 2.0 - h, h]
    }

    /// Its row under box point (x, y).
    pub(super) fn sub_hit(&self, x: f32, y: f32, n: usize) -> Option<usize> {
        let [sx, sy, _] = self.sub(n);
        (x >= sx && x < sx + SUB_W).then(|| (0..n).find(|&k| y >= sy + sub_row(k) && y < sy + sub_row(k) + SUB_ROW))?
    }
}

pub(super) fn place_y(j: usize) -> f32 {
    PLACES_Y + j as f32 * PLACE_H + 10.0 * PLACE_SEPS.iter().filter(|&&s| j >= s).count() as f32
}

/// Classic's right column by keyboard: Right enters it, Up / Down walk the places then shut down,
/// Right / Left between shut down and its arrow, Left back to the list (Some(None)). None: not
/// a key for it (the list's).
pub(super) fn column(hot: Option<Hot>, k: VIRTUAL_KEY) -> Option<Option<Hot>> {
    let last = PLACES.len() - 1;
    Some(match (hot, k) {
        (Some(Hot::Place(j)), VK_DOWN) => Some(if j < last { Hot::Place(j + 1) } else { Hot::Power(SHUTDOWN) }),
        (Some(Hot::Place(j)), VK_UP) => Some(Hot::Place(j.saturating_sub(1))),
        (Some(Hot::Power(_) | Hot::Arrow), VK_UP) => Some(Hot::Place(last)),
        (Some(Hot::Power(_)), VK_RIGHT) => Some(Hot::Arrow),
        (Some(Hot::Arrow), VK_LEFT) => Some(Hot::Power(SHUTDOWN)),
        (Some(Hot::Place(_) | Hot::Power(_)), VK_LEFT) => None,
        (Some(Hot::Place(_) | Hot::Power(_) | Hot::Arrow), VK_DOWN | VK_RIGHT) => hot, // its ends
        (_, VK_RIGHT) => Some(Hot::Place(0)),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hot {
    /// List cell: on screen (`Geo::hit`), or absolute (`Open::hot_at`).
    Row(usize),
    Place(usize),
    Power(usize),
    /// Classic: "All Programs" / "Back" / "See more results", shut down's arrow, a row of its
    /// submenu, the search line's × (while typing).
    More,
    Arrow,
    Sub(usize),
    Clear,
    /// The user's picture / avatar: their profile in Settings.
    User,
    /// Windows 10: a rail launcher (`RAIL`), a pinned tile.
    Rail(usize),
    Tile(usize),
    /// Windows 8.1: the round arrow (Start ↔ Apps), the Apps view's sort button, the search button
    /// (to the Apps view's search box). Its power button is `Arrow` (it opens the `Sub` menu).
    Apps,
    Sort,
    Find,
    /// Board: the calendar's month back (-1) or on (1). Side: a letter of its index.
    Month(i32),
    Letter(usize),
    /// Blocks: one of its buttons (`Grid::buttons`); editing, a block, its × and its corner.
    Btn(usize),
    Block(usize),
    Drop(usize),
    Size(usize),
}

/// The layout, where its window goes and its size (physical px). Classic, grid and Windows 10's:
/// over the dock's bar (`bar`), inside the monitor, where `place` says (`start_position`): its
/// box's left edge on the Start tile's (`tile_x`), or at the left, centre or right of the screen.
/// Full: the whole monitor but the bar's side of it. Windows 8.1's: the whole monitor, over the
/// bar (8.1's Start screen hides the taskbar). The search box: in the middle, in the upper part. The
/// side panel: the whole height, at the left unless `place` is "right".
pub(super) fn layout(kind: Kind, place: &str, tile_x: i32, bar: RECT, up: bool, mon: RECT, k: f32, name_w: f32) -> (Geo, POINT, SIZE) {
    let px = |v: f32| (v * k).round() as i32;
    if matches!(kind, Kind::Full | Kind::Win8) {
        let (top, bottom) = match () {
            _ if kind == Kind::Win8 => (mon.top, mon.bottom),
            _ if up => (mon.top, bar.top),
            _ => (bar.bottom, mon.bottom),
        };
        let size = SIZE { cx: mon.right - mon.left, cy: (bottom - top).max(1) };
        let (w, h) = (size.cx as f32 / k, size.cy as f32 / k);
        let g = if kind == Kind::Win8 { Geo::win8(w, h, name_w) } else { Geo::full(w, h, name_w) };
        return (g, POINT { x: mon.left, y: top }, size);
    }
    // What there is between the bar and the monitor's edges, less the margins kept there.
    let (top, high) = if up { (mon.top, bar.top - mon.top) } else { (bar.bottom, mon.bottom - bar.bottom) };
    let (rw, rh) = ((mon.right - mon.left) as f32 / k - 16.0, high as f32 / k - 14.0);
    let g = Geo::of(kind, rw, rh, name_w);
    let size = SIZE { cx: px(g.w + 2.0 * PAD), cy: px(g.h + g.pad_y + PAD) };
    if kind == Kind::Search {
        return (g, POINT { x: (mon.left + mon.right - size.cx) / 2, y: top + px(7.0 + (rh - g.h) / 3.0 - PAD) }, size);
    }
    // Windows 10's sits flush on the bar (its own 8 px of margin kept off the monitor's edge).
    // Under a top bar the classic picture's overhang stays clear of it too.
    // Windows 10's sits flush on the bar and the monitor's edge; the others float 6 px off the bar, 8 px in.
    let (gap, edge) = if kind == Kind::Tiles { (0.0, 0.0) } else { (6.0, 8.0) };
    let lo = mon.left + px(edge) - px(PAD); // the box keeps `edge` px from the monitor's edge
    let hi = (mon.right - size.cx + px(PAD) - px(edge)).max(lo);
    let centre = (mon.left + mon.right - size.cx) / 2;
    let x = match place {
        "right" => hi,
        "left" => lo,
        _ if kind == Kind::Side => lo,
        "center" => centre,
        "" if matches!(kind, Kind::Grid | Kind::Board | Kind::Bento) => centre,
        // Windows 10's stands on its Start button; one at the left end puts it on the screen's edge.
        _ if kind == Kind::Tiles && tile_x - mon.left < px(64.0) => lo,
        _ => tile_x - px(PAD),
    };
    let y = if up { bar.top - px(gap) - size.cy + px(PAD) } else { bar.bottom + px(gap + g.pad_y - 2.0 * PAD) };
    // These may be as tall as all there is: only their shadow is past the monitor's edge.
    let over = if kind.cards() { px(PAD) } else { 0 };
    let (top, low) = (mon.top - over, mon.bottom - size.cy + over);
    (g, POINT { x: x.clamp(lo, hi), y: y.clamp(top, low.max(top)) }, size)
}

/// `layout` for a bar at `edge`. Beside a bar at the left or right edge (`tile_y`: the Start
/// tile's top, screen px) the menu opens next to it, its top on the Start tile's (Windows 10's
/// vertical taskbar), or at the top, centre or bottom of the screen for `place` "left", "center"
/// or "right"; full: the whole monitor but the bar's side of it; the side panel, always next to it.
#[allow(clippy::too_many_arguments)]
pub(super) fn layout_at(kind: Kind, place: &str, tile_y: i32, bar: RECT, edge: Position, mon: RECT, k: f32, name_w: f32) -> (Geo, POINT, SIZE) {
    if !edge.vertical() {
        return layout(kind, place, tile_y, bar, edge == Position::Bottom, mon, k, name_w);
    }
    let px = |v: f32| (v * k).round() as i32;
    if matches!(kind, Kind::Full | Kind::Win8) {
        let (left, right) = match () {
            _ if kind == Kind::Win8 => (mon.left, mon.right),
            _ if edge == Position::Left => (bar.right, mon.right),
            _ => (mon.left, bar.left),
        };
        let size = SIZE { cx: (right - left).max(1), cy: mon.bottom - mon.top };
        let (w, h) = (size.cx as f32 / k, size.cy as f32 / k);
        let g = if kind == Kind::Win8 { Geo::win8(w, h, name_w) } else { Geo::full(w, h, name_w) };
        return (g, POINT { x: left, y: mon.top }, size);
    }
    let (left, wide) = if edge == Position::Left { (bar.right, mon.right - bar.right) } else { (mon.left, bar.left - mon.left) };
    let (rw, rh) = (wide as f32 / k - 14.0, (mon.bottom - mon.top) as f32 / k - 16.0);
    let g = Geo::of(kind, rw, rh, name_w);
    let size = SIZE { cx: px(g.w + 2.0 * PAD), cy: px(g.h + g.pad_y + PAD) };
    if kind == Kind::Search {
        return (g, POINT { x: left + (wide - size.cx) / 2, y: mon.top + px(8.0 + (rh - g.h) / 3.0 - PAD) }, size);
    }
    // As over a horizontal bar: Windows 10's flush on the bar and the screen's edge, the others
    // 6 px off the bar and 8 px in. The box starts `pad_y` down the window, `PAD` in.
    let (gap, inset) = if kind == Kind::Tiles { (0.0, 0.0) } else { (6.0, 8.0) };
    let lo = mon.top + px(inset) - px(g.pad_y);
    let hi = (mon.bottom - px(inset) - size.cy + px(PAD)).max(lo);
    let centre = (mon.top + mon.bottom - size.cy) / 2;
    let y = match place {
        _ if kind == Kind::Side => lo, // the screen's whole height
        "left" => lo,
        "center" => centre,
        "right" => hi,
        "" if matches!(kind, Kind::Grid | Kind::Board | Kind::Bento) => centre,
        _ if kind == Kind::Tiles && tile_y - mon.top < px(64.0) => lo,
        _ => tile_y - px(g.pad_y),
    };
    let x = if edge == Position::Left { bar.right + px(gap) - px(PAD) } else { bar.left - px(gap) - size.cx + px(PAD) };
    (g, POINT { x, y: y.clamp(lo, hi) }, size)
}

/* ---------------- search, board, side ---------------- */

/// The search box: the field on top, the footer (the user, "All apps", power) at the bottom,
/// between them the pins and the most used, or up to 10 rows of 40 px.
pub(super) const S_FIELD: f32 = 64.0;
pub(super) const S_FOOT: f32 = 48.0;
/// The rows of the search box's and the board's lists, and their icons.
pub(super) const C_ROW: f32 = 40.0;
/// The board: its margin, the gap between cards, the left column (the clock, the calendar, the
/// folders), a card's heading. Its top strip is the grid's (`G_TOP`).
pub(super) const B_PAD: f32 = 12.0;
pub(super) const B_GAP: f32 = 10.0;
pub(super) const B_LEFT: f32 = 272.0;
pub(super) const B_HEAD: f32 = 44.0;
pub(super) const B_CLOCK: f32 = 92.0;
pub(super) const B_CAL: f32 = 266.0;
/// The rows of its files and most used cards.
pub(super) const B_ROW: f32 = 38.0;
/// The side panel: where it starts under the search, its letters' width.
pub(super) const D_TOP: f32 = 108.0;
pub(super) const D_RAIL: f32 = 22.0;

/// What those three show: nothing typed (the search box and the board: only pins, files...),
/// every app, or the search's results.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Show {
    Home,
    All,
    Found,
}

/// What `arrange` puts in the box besides the list.
#[derive(Clone, Debug, Default)]
pub(super) struct Cells {
    /// Pins, most used and recent files (a wide one is drawn as a row), their headings (x, y, label).
    pub(super) tiles: Vec<Tile>,
    pub(super) heads: Vec<(f32, f32, String)>,
    /// The cards behind them: x, y, width, height; the clock's and the calendar's ("none": 0 wide).
    pub(super) cards: Vec<[f32; 4]>,
    pub(super) clock: [f32; 4],
    pub(super) cal: [f32; 4],
    /// Where "nothing pinned" is said (0 wide: something is).
    pub(super) empty: [f32; 4],
    /// The buttons: what each is and where. The keys walk them too (`step`).
    pub(super) controls: Vec<(Hot, [f32; 4])>,
}

impl Cells {
    /// Where a button is ([0; 4]: it isn't there).
    pub(super) fn at(&self, h: Hot) -> [f32; 4] {
        self.controls.iter().find(|c| c.0 == h).map_or([0.0; 4], |c| c.1)
    }
}

/// What those three list: pins, most used, recent files; and the headings over them, in that order.
pub(super) struct Lists<'a> {
    pub(super) pins: &'a [Prog],
    pub(super) freq: &'a [Prog],
    pub(super) files: &'a [Prog],
    pub(super) names: [&'a str; 3],
}

impl Geo {
    /// A boxed kind's, with `w` × `h` of room for it.
    pub(super) fn of(kind: Kind, w: f32, h: f32, name_w: f32) -> Geo {
        let (w, h) = (w.floor(), h.floor());
        let (w, h) = match kind {
            Kind::Grid => return Geo::GRID,
            Kind::Tiles => return Geo::TILES,
            // One size whatever it shows (the pins and the most used, or seven results): it doesn't move
            // under what's being typed.
            Kind::Search => (w.min(680.0), S_FIELD + S_FOOT + 16.0 + C_ROW * ((h - S_FIELD - S_FOOT - 16.0) / C_ROW).floor().clamp(3.0, 7.0)),
            Kind::Board => (w.min(1040.0), h.clamp(300.0, 660.0)),
            Kind::Side => (w.min(400.0), h.max(300.0)),
            Kind::Bento => bento::room(w, h),
            _ => return Geo::CLASSIC,
        };
        let power_x = w - 12.0 - 36.0;
        // The board's as the grid's: the user over its left column, the search over the right one.
        let search = match kind {
            Kind::Search => [0.0, 0.0, w],
            Kind::Board | Kind::Bento => [B_PAD + B_LEFT + B_GAP, 12.0, power_x - 12.0 - (B_PAD + B_LEFT + B_GAP)],
            _ => [12.0, 60.0, w - 24.0],
        };
        let name = match kind {
            Kind::Side => power_x - 16.0 - 38.0 - 12.0,
            _ => 210.0,
        };
        Geo { kind, pad: PAD, pad_y: PAD, w, h, search, power_x, power_y: 12.0, shut_w: 0.0, user: [16.0, (G_TOP - 30.0) / 2.0, name_w.min(name)], label: [0.0; 3], tall: h, ..Geo::GRID }
    }

    /// The side panel's index of `n` letters, down its right edge: x, y, how tall each. None when
    /// they wouldn't be legible (a low screen: the scrollbar then).
    pub(super) fn rail(&self, n: usize) -> Option<[f32; 3]> {
        let h = (self.rows as f32 * self.cell_h / n.max(1) as f32).min(24.0);
        (self.kind == Kind::Side && n > 1 && h >= 12.0).then_some([self.w - 8.0 - D_RAIL, self.list_y, h])
    }
}

/// Lays out the search box, the board or the side panel (`g`: as `Geo::of` made it) for what it
/// shows: its list's place, how tall it is, and everything else in it. `more_w`: its "All apps"
/// button's width.
// ponytail: pins that don't fit are left out, as in the grid; "All apps" and the search have them.
pub(super) fn arrange(g: &Geo, show: Show, l: &Lists, more_w: f32) -> (Geo, Cells) {
    let (mut g, mut c) = (*g, Cells::default());
    let list = show != Show::Home;
    // The lowest tile's bottom.
    let low = |t: &[Tile], y: f32| t.iter().map(|t| t.y + t.h).fold(y, f32::max);
    let put = |c: &mut Cells, tg: &TileGeo, x: f32, pins: &[Prog], freq: &[Prog], names: (&str, &str)| {
        let (tiles, heads) = tile_cells(tg, pins, freq, names.0, names.1);
        c.heads.extend(heads.into_iter().map(|(y, n)| (x, y, n)));
        c.tiles.extend(tiles);
    };
    (g.cols, g.rows, g.cell_h, g.icon) = (if show == Show::All { (g.w / 320.0).floor().max(1.0) as usize } else { 1 }, 0, C_ROW, 28.0);
    let more = |x: f32, y: f32| (Hot::More, [x - more_w, y, more_w, 30.0]);
    match g.kind {
        Kind::Search => {
            (g.list_x, g.list_y, g.cell_w) = (12.0, S_FIELD + 8.0, (g.w - 24.0) / g.cols as f32);
            if list {
                g.rows = ((g.h - S_FIELD - S_FOOT - 16.0) / C_ROW).round() as usize;
            } else {
                let cols = ((g.w - 24.0) / 80.0).floor();
                put(&mut c, &TileGeo { x: 12.0, y: S_FIELD + 8.0, cols: cols as usize, w: (g.w - 24.0) / cols, h: 84.0, gap: 0.0, head: 34.0, bottom: g.h - S_FOOT - 8.0, most: cols as usize }, 24.0, l.pins, l.freq, (l.names[0], l.names[1]));
                if c.tiles.is_empty() {
                    c.empty = [24.0, S_FIELD, g.w - 48.0, 132.0];
                }
            }
            let y = g.h - S_FOOT;
            (g.power_y, g.user[1]) = (y + 6.0, y + 9.0);
            if show != Show::Found {
                c.controls.push(more(g.power_x - 8.0, y + 9.0));
            }
        }
        Kind::Board => {
            let (top, bottom) = (G_TOP, g.h - B_PAD);
            let high = bottom - top;
            // The left column: the clock (not on a very low screen), the calendar, the folders that fit.
            let mut y = top;
            if high >= B_CLOCK + B_GAP + 220.0 {
                c.clock = [B_PAD, y, B_LEFT, B_CLOCK];
                y += B_CLOCK + B_GAP;
            }
            let n = ((bottom - y - B_CAL - B_GAP - 16.0) / G_SUB_ROW).floor().clamp(0.0, G_PLACES.len() as f32) as usize;
            c.cal = [B_PAD, y, B_LEFT, if n >= 2 { B_CAL } else { bottom - y }];
            c.cards.extend([c.clock, c.cal].into_iter().filter(|r| r[2] > 0.0));
            c.controls.extend([(-1, 70.0), (1, 40.0)].map(|(d, r)| (Hot::Month(d), [B_PAD + B_LEFT - r, y + 9.0, 28.0, 28.0])));
            if n >= 2 {
                y += B_CAL + B_GAP;
                c.cards.push([B_PAD, y, B_LEFT, bottom - y]);
                let off = (bottom - y - n as f32 * G_SUB_ROW) / 2.0;
                c.controls.extend((0..n).map(|k| (Hot::Rail(k), [B_PAD + 8.0, y + off + k as f32 * G_SUB_ROW, B_LEFT - 16.0, G_SUB_ROW])));
            }
            // The right one: a card with the list, or the pins' over the files' and the most used.
            let x = B_PAD + B_LEFT + B_GAP;
            let w = g.w - B_PAD - x;
            if show != Show::Found {
                c.controls.push(more(x + w - 8.0, top + 7.0));
            }
            if list {
                c.cards.push([x, top, w, high]);
                g.cols = if show == Show::All { (w / 230.0).floor().max(1.0) as usize } else { 1 };
                (g.list_x, g.list_y, g.cell_w) = (x + 8.0, top + B_HEAD, (w - 20.0) / g.cols as f32);
                g.rows = ((high - B_HEAD - 8.0) / C_ROW).floor() as usize;
            } else {
                let used: Vec<Prog> = l.freq.iter().filter(|f| !l.pins.iter().any(|p| p.key.eq_ignore_ascii_case(&f.key))).cloned().collect();
                let mut lower: Vec<(&[Prog], &str)> = vec![(l.files, l.names[2]), (&used, l.names[1])];
                lower.retain(|c| !c.0.is_empty());
                lower.truncate(if w >= 480.0 { 2 } else { 1 });
                let cols = ((w - 24.0) / 96.0).floor();
                let need = l.pins.len().div_ceil(cols as usize).max(1) as f32;
                let rows = if lower.is_empty() { ((high - B_HEAD) / 84.0).floor() } else if high >= 560.0 { 3.0 } else if high >= 360.0 { 2.0 } else { 1.0 };
                let h = if lower.is_empty() { high } else { B_HEAD + rows.min(need) * 84.0 + 8.0 };
                c.cards.push([x, top, w, h]);
                put(&mut c, &TileGeo { x: x + 12.0, y: top + 4.0, cols: cols as usize, w: (w - 24.0) / cols, h: 84.0, gap: 0.0, head: B_HEAD - 4.0, bottom: top + h, most: 0 }, x + 20.0, l.pins, &[], (l.names[0], ""));
                if l.pins.is_empty() {
                    c.heads.push((x + 20.0, top + 4.0, l.names[0].to_string()));
                    c.empty = [x + 20.0, top + B_HEAD, w - 40.0, h - B_HEAD - 8.0];
                }
                let y = top + h + B_GAP;
                let cw = (w - B_GAP * (lower.len().max(1) - 1) as f32) / lower.len().max(1) as f32;
                for (i, (items, name)) in lower.into_iter().enumerate() {
                    let cx = x + i as f32 * (cw + B_GAP);
                    c.cards.push([cx, y, cw, bottom - y]);
                    put(&mut c, &TileGeo { x: cx + 8.0, y: y + 4.0, cols: 1, w: cw - 16.0, h: B_ROW, gap: 0.0, head: B_HEAD - 6.0, bottom: bottom - 6.0, most: 0 }, cx + 20.0, items, &[], (name, ""));
                }
            }
        }
        _ => {
            (g.cell_h, g.icon) = (G_ROW, 24.0);
            (g.list_x, g.list_y, g.cell_w) = (12.0, D_TOP, g.w - 24.0 - if list { 6.0 } else { D_RAIL });
            if !list {
                // Three rows of pins and the most used on a tall screen; the list keeps most of it.
                let room = if g.tall >= 900.0 { 398.0 } else if g.tall >= 640.0 { 240.0 } else { 118.0 };
                put(&mut c, &TileGeo { x: 16.0, y: D_TOP + 2.0, cols: 5, w: (g.w - 32.0) / 5.0, h: 80.0, gap: 0.0, head: 34.0, bottom: D_TOP + room, most: 5 }, 28.0, l.pins, l.freq, (l.names[0], l.names[1]));
                if !c.tiles.is_empty() {
                    let h = low(&c.tiles, 0.0) + 6.0 - D_TOP;
                    c.cards.push([12.0, D_TOP, g.w - 24.0, h]);
                    g.list_y += h + 8.0;
                }
            }
            g.rows = ((g.h - g.list_y - 8.0) / G_ROW).floor().max(1.0) as usize;
        }
    }
    c.controls.push((Hot::User, [g.user[0] - 4.0, g.user[1] - 2.0, 46.0 + g.user[2], 34.0]));
    c.controls.push((Hot::Arrow, [g.power_x, g.power_y, 36.0, 36.0]));
    (g, c)
}

/// The arrow key `k` from `from` among `stops` (x, y, width, height): the nearest one that way, those
/// in line with it before those aside. None: nothing there. From nowhere: the first.
pub(super) fn step(stops: &[(Hot, [f32; 4])], from: Option<Hot>, k: VIRTUAL_KEY) -> Option<Hot> {
    let Some(&(at, [x, y, w, h])) = from.and_then(|f| stops.iter().find(|s| s.0 == f)) else { return stops.first().map(|s| s.0) };
    let far = |r: &[f32; 4]| {
        // How far that way, and how far aside (0: they overlap).
        let aside = |a: f32, al: f32, b: f32, bl: f32| (b - (a + al)).max(a - (b + bl)).max(0.0);
        let (ahead, off, mid) = match k {
            VK_LEFT => (x - (r[0] + r[2]), aside(y, h, r[1], r[3]), y - r[1]),
            VK_RIGHT => (r[0] - (x + w), aside(y, h, r[1], r[3]), y - r[1]),
            VK_UP => (y - (r[1] + r[3]), aside(x, w, r[0], r[2]), x - r[0]),
            _ => (r[1] - (y + h), aside(x, w, r[0], r[2]), x - r[0]),
        };
        (ahead > -1.0).then_some((off > 0.0, ahead.max(0.0) + 3.0 * off + 0.01 * mid.abs()))
    };
    stops.iter().filter(|s| s.0 != at).filter_map(|s| Some((far(&s.1)?, s.0))).min_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1))).map(|s| s.1)
}

/// Percent-encoded for a `search-ms:` URL.
pub(super) fn url(q: &str) -> String {
    q.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Explorer's search for what is typed ("See more results", "Search files for …"): after the
/// prefix, inside files (`content:`).
pub(super) fn more_url(search: &Search, q: &str) -> String {
    let q = search.inside(q).map_or_else(|| q.to_string(), |t| format!("content:\"{t}\""));
    format!("search-ms:query={}", url(&q))
}
