//! The bar's preview (ui/settings/preview.slint): what it draws, worked
//! out from settings as a `PreviewLook` in the preview's own scale (0.55 of the dock's sizes). The
//! live one above the pages follows the settings as they change (a slider's drag too); `look`
//! gives any settings' (a design's, a saved setup's) for a card. Folders show as the dock's own
//! faces (`folder::compose`), their apps as the sample colours. The look for all apps' icons
//! (`appLooks["*"]`) is drawn on the sample apps as the bar draws it (`applook`).
use super::catalog;
use super::cfg::Store;
use crate::apps::folder::{self, Face, Look};
use crate::apps::{data_url_image, inner};
use crate::popups::quick::kit::parse_hex;
use crate::ui::{Preview, PreviewFolder, PreviewLook, SettingsUi};
use zlagdock_core::settings::{ALL_APPS, AppLook, Settings};
use zlagdock_core::shell::applook;
use slint::{Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// The preview's size against the dock's.
const SCALE: f32 = 0.55;

/// The accent when the settings' isn't a colour.
fn default_accent() -> Color {
    Color::from_rgb_u8(0x4f, 0x9d, 0xff)
}

/// The sample apps' colours (preview.slint's `Swatches.apps`): each a 135° gradient, from → to.
const APPS: [([u8; 3], [u8; 3]); 5] = [
    ([0xff, 0x7a, 0x59], [0xe2, 0x42, 0x5c]),
    ([0x5a, 0xa9, 0xff], [0x3a, 0x5b, 0xff]),
    ([0x3f, 0xd6, 0x8a], [0x12, 0x9e, 0x6b]),
    ([0xff, 0xcf, 0x4a], [0xff, 0x9b, 0x2e]),
    ([0xc4, 0x7d, 0xff], [0x7a, 0x4d, 0xff]),
];

/// A folder's face, px square: sharp on the biggest tile (magnified).
const FACE_PX: u32 = 64;

/// A folder's face as drawn: its look, its first apps' colours, its colour, its picture and the
/// icons' look (a hash).
type FaceKey = (Look, Vec<i32>, u32, u64);

/// The sample apps drawn with an icon look: their images, and how much bigger than the icon they
/// are (the room for its effects).
type Styled = (ModelRc<Image>, f32);

#[derive(Clone)]
pub struct Previewer {
    ui: Weak<SettingsUi>,
    store: Store,
    /// The Start button's own image, decoded once: (its data URL, the image).
    image: Rc<RefCell<(String, Image)>>,
    /// Folder faces already composed, and the sample folder's emoji (drawn once).
    faces: Rc<RefCell<HashMap<FaceKey, Image>>>,
    emoji: Rc<RefCell<Option<Option<Image>>>>,
    /// The sample apps per icon look and accent: the cards share them, and drawing is work.
    styled: Rc<RefCell<HashMap<String, Styled>>>,
}

/// A folder as the preview shows it, before its face is drawn.
struct Sample<'a> {
    id: &'a str,
    name: &'a str,
    /// Its apps' sample colours, and which of them are open.
    apps: Vec<i32>,
    run: Vec<usize>,
    color: &'a str,
    look: Look,
    /// Its picture: a key for it ("" none), and how to get it.
    icon: &'a str,
}

impl Previewer {
    pub fn new(ui: &SettingsUi, store: &Store) -> Self {
        let p = Previewer { ui: ui.as_weak(), store: store.clone(), image: Default::default(), faces: Default::default(), emoji: Default::default(), styled: Default::default() };
        let me = p.clone();
        store.watch(move || me.refresh());
        p.refresh();
        p
    }

    /// The live preview: the settings now.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.global::<Preview>().set_live(self.look(&self.store.current()));
    }

    /// What the preview draws for settings `s`, their folders too (and the Folders page's samples).
    pub fn look(&self, s: &Settings) -> PreviewLook {
        let image = self.image(&s.start_image);
        let mut l = look(s, image);
        if let Some(g) = icon_look(s).filter(|g| g.draws()) {
            (l.swatches, l.swatch_room) = self.swatches(g, &s.accent);
        }
        let base = Look::parse(&s.folder_look);
        let own: Vec<PreviewFolder> = s
            .folders
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let sample = Sample {
                    id: &f.id,
                    name: &f.name,
                    apps: f.apps.iter().map(|k| swatch(k)).collect(),
                    // As the sample apps, one is open: the first folder's first.
                    run: if i == 0 && !f.apps.is_empty() { vec![0] } else { Vec::new() },
                    color: &f.color,
                    look: if f.look.is_empty() { base } else { Look::parse(&f.look) },
                    icon: &f.icon,
                };
                self.folder(&sample, s)
            })
            .collect();
        let demo = [
            Sample { id: "demo-a", name: "", apps: vec![1, 2, 4, 0, 3], run: vec![1], color: "", look: base, icon: "" },
            Sample { id: "demo-b", name: "", apps: vec![3, 4, 0], run: Vec::new(), color: "accent", look: base, icon: "emoji" },
        ]
        .iter()
        .map(|d| self.folder(d, s))
        .collect::<Vec<_>>();
        l.folders = ModelRc::new(VecModel::from(own));
        l.demo = ModelRc::new(VecModel::from(demo));
        l
    }

    /// The five sample apps with look `g`, drawn once per look and accent.
    fn swatches(&self, g: &AppLook, accent: &str) -> Styled {
        let key = format!("{}{accent}", serde_json::to_string(g).unwrap_or_default());
        let mut cache = self.styled.borrow_mut();
        // A slider dragged on the Icons page makes a new one per step.
        if cache.len() > 96 {
            cache.clear();
        }
        cache
            .entry(key)
            .or_insert_with(|| {
                let images: Vec<Image> = (0..APPS.len() as i32).map(|i| styled_tile(i, g, accent)).collect();
                let room = images[0].size().width as f32 / FACE_PX as f32;
                (ModelRc::new(VecModel::from(images)), room)
            })
            .clone()
    }

    /// Folder `f` as the bar shows it: its face (composed once), its apps in it and out of it.
    fn folder(&self, f: &Sample, s: &Settings) -> PreviewFolder {
        let tint = folder::tint(f.color, &s.accent);
        let out = s.folder_running == "out";
        let mut hash = DefaultHasher::new();
        f.icon.hash(&mut hash);
        let all = icon_look(s);
        if let Some(g) = all {
            serde_json::to_string(g).unwrap_or_default().hash(&mut hash);
            s.accent.hash(&mut hash);
        }
        let key: FaceKey = (f.look, f.apps.iter().take(4).copied().collect(), tint.as_argb_encoded(), hash.finish());
        let cached = self.faces.borrow().get(&key).cloned();
        let face = cached.unwrap_or_else(|| {
            // As the dock's: its apps' icons with their look (without the room), then the look's
            // outline, glow and shadow around the face as a whole.
            let mini = |a: i32| match all.filter(|g| g.draws()) {
                Some(g) => {
                    let img = styled_tile(a, g, &s.accent);
                    let room = img.size().width as f32 / FACE_PX as f32;
                    inner(img, room)
                }
                None => swatch_tile(a, FACE_PX),
            };
            let minis: Vec<Image> = f.apps.iter().take(4).map(|&a| mini(a)).collect();
            let icon = match f.icon {
                "" => None,
                "emoji" => self.emoji(),
                url => data_url_image(url),
            };
            let face = folder::compose(&Face { look: f.look, minis: &minis, icon: icon.as_ref(), tint }, FACE_PX);
            let lit = all.zip(face.to_rgba8()).and_then(|(g, b)| applook::effects(&(b.width(), b.height(), b.as_bytes().to_vec()), g, FACE_PX, &s.accent));
            let face = lit.map_or(face, |r| image(&r));
            let mut faces = self.faces.borrow_mut();
            if faces.len() > 64 {
                faces.clear();
            }
            faces.insert(key, face.clone());
            face
        });
        let open = |i: usize| f.run.contains(&i);
        let inner: Vec<usize> = (0..f.apps.len()).filter(|&i| !(out && open(i))).collect();
        PreviewFolder {
            id: f.id.into(),
            name: f.name.into(),
            room: face.size().width as f32 / FACE_PX as f32,
            face,
            count: f.apps.len() as i32,
            inner: ModelRc::new(VecModel::from(inner.iter().map(|&i| f.apps[i]).collect::<Vec<_>>())),
            inner_run: ModelRc::new(VecModel::from(inner.iter().map(|&i| open(i)).collect::<Vec<_>>())),
            out: ModelRc::new(VecModel::from(if out { f.run.iter().filter_map(|&i| f.apps.get(i).copied()).collect() } else { Vec::new() })),
            dots: if out { 0 } else { f.run.len().min(3) as i32 },
            tint,
        }
    }

    /// The sample "Games" folder's picture: 🎮 in Windows' colour emoji, drawn once.
    fn emoji(&self) -> Option<Image> {
        let mut e = self.emoji.borrow_mut();
        e.get_or_insert_with(|| zlagdock_core::shell::applook::emoji_url("🎮").and_then(|u| data_url_image(&u))).clone()
    }

    /// The Start button's image (none: empty), from the cache while it's the same.
    fn image(&self, url: &str) -> Image {
        let mut c = self.image.borrow_mut();
        if c.0 != url {
            *c = (url.to_owned(), data_url_image(url).unwrap_or_default());
        }
        c.1.clone()
    }
}

/// The sample colour of app `key` (a hash of its key).
fn swatch(key: &str) -> i32 {
    let mut h: i32 = 0;
    for c in key.to_lowercase().encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(c as i32);
    }
    ((h as i64).abs() % APPS.len() as i64) as i32
}

/// Sample app `i` as a tile, `n` px: a rounded square (the dock's 28 %) in its gradient.
pub(super) fn swatch_tile(i: i32, n: u32) -> Image {
    let (from, to) = APPS[i.rem_euclid(APPS.len() as i32) as usize];
    let s = n as f32;
    let r = s * 0.28;
    let mut px = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // How far outside the rounded square (negative inside), its edge smoothed over a pixel.
            let dx = (r - fx).max(fx - (s - r)).max(0.0);
            let dy = (r - fy).max(fy - (s - r)).max(0.0);
            let a = (0.5 - ((dx * dx + dy * dy).sqrt() - r)).clamp(0.0, 1.0);
            let t = (fx + fy) / (2.0 * s);
            let c = |k: usize| (from[k] as f32 + (to[k] as f32 - from[k] as f32) * t).round() as u8;
            let o = ((y * n + x) * 4) as usize;
            px[o..o + 4].copy_from_slice(&[c(0), c(1), c(2), (a * 255.0).round() as u8]);
        }
    }
    catalog::image(n, n, &px)
}

/// The look for all apps' icons, if there's one.
fn icon_look(s: &Settings) -> Option<&AppLook> {
    s.app_looks.get(ALL_APPS)
}

fn image((w, h, px): &applook::Rgba) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(px, *w, *h))
}

/// Sample app `i` with look `g`, as the dock draws an app's icon.
fn styled_tile(i: i32, g: &AppLook, accent: &str) -> Image {
    let tile = swatch_tile(i, FACE_PX);
    let Some(b) = tile.to_rgba8() else { return tile };
    image(&applook::styled(&(FACE_PX, FACE_PX, b.as_bytes().to_vec()), g, FACE_PX, accent))
}

/// The dock's padding above and below an icon for a way of showing open apps (dock.rs `vpad`).
fn vpad(indicator: &str) -> Option<f32> {
    match indicator {
        "button" => Some(7.0),
        "line" => Some(8.0),
        "flat" => Some(4.0),
        _ => None,
    }
}

/// How many bar thicknesses wide a framed app's button is (dock.rs `slot_factor`).
fn slot(indicator: &str) -> f32 {
    match indicator {
        "button" => 1.5,
        "line" => 1.2,
        "flat" => 1.55,
        _ => 1.0,
    }
}

/// `c` at opacity `a`.
fn alpha(c: Color, a: f32) -> Color {
    c.with_alpha(a.clamp(0.0, 1.0))
}

/// Glass this light needs dark text.
fn is_light(tint: Color, tint_alpha: f32) -> bool {
    let (r, g, b) = (tint.red() as f32 / 255.0, tint.green() as f32 / 255.0, tint.blue() as f32 / 255.0);
    (0.299 * r + 0.587 * g + 0.114 * b) * tint_alpha > 0.4
}

/// What the preview draws for settings `s` (`image`: the Start button's own, decoded).
pub fn look(s: &Settings, image: Image) -> PreviewLook {
    let tile = (s.icon_size * SCALE).round();
    let framed = !s.magnify && vpad(&s.indicator).is_some();
    let ind = if framed { s.indicator.as_str() } else { "dots" };
    // A bar made thicker than its icons need (`barSize`): this much more on either side of them, or less.
    let h = crate::bar::dock::thickness(s);
    let xp = (h - crate::bar::dock::icon_thickness(s)) / 2.0 * SCALE;
    let g = &s.glass;
    let tint = parse_hex(&g.tint).unwrap_or(Color::from_rgb_u8(255, 255, 255));
    let accent = parse_hex(&s.accent).unwrap_or_else(default_accent);
    let (reach, lit) = crate::bar::glass::neon(g.neon);
    let white = Color::from_rgb_u8(255, 255, 255);
    let centred = s.floating && !s.full_width;
    let spread = centred && s.spread;
    // "custom" without a usable image shows the logo (as the dock's apps do).
    let has_image = image.size().width > 0;
    let icon = if s.start_icon == "custom" && !has_image { "Z LAG Dock" } else { s.start_icon.as_str() };
    let start_color = match s.start_color.as_str() {
        "auto" if is_light(tint, g.tint_alpha) => Color::from_argb_u8(0xeb, 0x15, 0x17, 0x1c),
        "auto" => Color::from_argb_u8(0xeb, 255, 255, 255),
        "accent" => accent,
        c => parse_hex(c).unwrap_or(accent),
    };
    let position = match s.position {
        zlagdock_core::settings::Position::Bottom => "bottom",
        zlagdock_core::settings::Position::Top => "top",
        zlagdock_core::settings::Position::Left => "left",
        zlagdock_core::settings::Position::Right => "right",
    };
    PreviewLook {
        position: position.into(),
        floating: s.floating,
        centred,
        spread,
        at: if centred && !spread { "center".into() } else { s.align.as_str().into() },
        far: s.tray_far(),
        split_start: centred && s.split_start,
        split_tray: centred && s.split_tray,
        tile,
        radius: (s.radius * SCALE).min(tile / 2.0 + 5.0),
        corner: if s.floating { (s.radius / h).min(0.5) } else { 0.0 },
        mag: if s.magnify { s.magnify_scale } else { 1.0 },
        framed,
        ind: ind.into(),
        vp: if framed { vpad(ind).unwrap_or(0.0) * SCALE } else { 5.0 },
        xp,
        wide: slot(ind),
        tint: alpha(tint, g.tint_alpha),
        glow: alpha(white, g.glow.min(1.0) * 0.55),
        edge: alpha(white, g.edge),
        neon: g.neon.clamp(0.0, 1.0),
        neon_glow: alpha(accent, lit),
        neon_blur: reach * SCALE,
        fg: if is_light(tint, g.tint_alpha) { Color::from_rgb_u8(0x1b, 0x1c, 0x20) } else { white },
        accent,
        start_icon: icon.into(),
        start_image: image,
        start_color,
        tray_style: s.tray_style.as_str().into(),
        start_menu: s.start_menu.as_str().into(),
        // The menus that open where the user picks (popups/start.rs `layout`); the rest has its place.
        start_at: if s.start_position.is_empty() { if matches!(s.start_menu.as_str(), "grid" | "board" | "bento") { "center".into() } else { "button".into() } } else { s.start_position.as_str().into() },
        // The folders themselves: Previewer::look (they need its faces).
        folders: Default::default(),
        demo: Default::default(),
        // The icons' look: Previewer::look (drawn once per look).
        swatches: Default::default(),
        swatch_room: 1.0,
        folder_count: s.folder_count,
        folder_panel: s.folder_open == "panel",
        folder_hover: s.folder_hover,
        folder_close: s.folder_close_on_launch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_dock() {
        let mut s = zlagdock_core::settings::parse(None);
        s.magnify = true;
        let l = look(&s, Image::default());
        // 28 px icons: 15 px tiles; 22 px corners: 12.1, under half a tile and a little.
        assert_eq!((l.tile, l.mag, l.framed, l.ind.as_str()), (15.0, s.magnify_scale, false, "dots"));
        assert!((l.radius - 22.0 * SCALE).abs() < 1e-4);
        assert!((l.corner - 22.0 / 52.0).abs() < 1e-4);
        s.radius = 40.0;
        assert_eq!((look(&s, Image::default()).radius, look(&s, Image::default()).corner), (12.5, 0.5));
        s.floating = false;
        assert_eq!(look(&s, Image::default()).corner, 0.0);
        s.floating = true;
        assert_eq!((l.position.as_str(), l.centred, l.start_at.as_str()), ("bottom", true, "button"));
        // Across the screen the icons sit where the dock puts them; the pill is always centred.
        let at = |id: &str| look(&zlagdock_core::presets::apply(&s, zlagdock_core::presets::template(id).unwrap()), Image::default()).at;
        assert_eq!((at("win11").as_str(), at("win10").as_str(), at("dock").as_str()), ("center", "left", "center"));
        // Windows 10's buttons: framed, its padding, a bar made thicker.
        s.magnify = false;
        s.indicator = "line".into();
        s.bar_size = 28.0 + 16.0 + 20.0;
        let l = look(&s, Image::default());
        assert!(l.framed && l.ind == "line" && l.wide == 1.2);
        assert!((l.vp - 8.0 * SCALE).abs() < 1e-4 && (l.xp - 10.0 * SCALE).abs() < 1e-4);
        // Magnifier on: no frames, whatever the indicator says.
        s.magnify = true;
        assert!(!look(&s, Image::default()).framed);
    }

    #[test]
    fn folders_colour_and_open_as_set() {
        // A hash: the same key, the same colour; any key, one of the five.
        assert_eq!(swatch("C:\\Apps\\Notes.exe"), swatch("c:\\apps\\notes.exe"));
        assert!((0..5).contains(&swatch("shell:AppsFolder\\Contoso.Mail")) && swatch("") == 0);
        let tile = swatch_tile(2, 16);
        assert_eq!((tile.size().width, tile.size().height), (16, 16));
        let s = zlagdock_core::settings::parse(None);
        let l = look(&s, Image::default());
        assert_eq!((l.folder_count, l.folder_panel), (s.folder_count, s.folder_open == "panel"));
    }

    #[test]
    fn icon_looks_draw_as_the_dock_does() {
        // A plate keeps the tile's size; a glow needs room around it.
        let plate = AppLook { plate: "#ffffff".into(), ..AppLook::default() };
        assert_eq!(styled_tile(0, &plate, "#000000").size().width, FACE_PX);
        let glow = AppLook { glow: "accent".into(), ..AppLook::default() };
        assert_eq!(styled_tile(0, &glow, "#ff0000").size().width, (FACE_PX as f32 * applook::ROOM) as u32);
        // No look: the preview keeps its plain gradients.
        let l = look(&zlagdock_core::settings::parse(None), Image::default());
        assert_eq!((slint::Model::row_count(&l.swatches), l.swatch_room), (0, 1.0));
    }

    #[test]
    fn glass_and_colours() {
        let mut s = zlagdock_core::settings::parse(None);
        s.glass = zlagdock_core::settings::Glass::preset("white");
        s.accent = "nope".into();
        s.start_icon = "custom".into();
        let l = look(&s, Image::default());
        // Light glass: dark text; a bad accent: the default; no image: the logo.
        assert_eq!((l.fg, l.accent, l.start_icon.as_str()), (Color::from_rgb_u8(0x1b, 0x1c, 0x20), default_accent(), "Z LAG Dock"));
        s.glass = zlagdock_core::settings::Glass::preset("midnight");
        assert_eq!(look(&s, Image::default()).fg, Color::from_rgb_u8(255, 255, 255));
    }
}
