//! Every widget's card in every way it can be set, on bars from thin to thick and down a side one:
//! the ones that don't fit are listed, and all of them drawn, to look at.
use super::{Entry, Place, Registry, TYPES, WidgetInstance, card_key, column, scale};
use crate::bar::dock::{Dock, Monitor};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::{ComplexText, Orientation, SimpleText, TextHorizontalAlignment, TextOverflow, TextVerticalAlignment};
use i_slint_core::window::WindowInner;
use zlagdock_core::settings::{Position, Settings};
use serde_json::{Map, Value, json};
use slint::{ComponentHandle, Model};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

/// (icon size, bar height, 0: what the icons need; down a side).
const BARS: [(f32, f32, bool); 10] = [(16.0, 24.0, false), (18.0, 26.0, false), (20.0, 30.0, false), (22.0, 34.0, false), (24.0, 40.0, false), (28.0, 0.0, false), (48.0, 0.0, false), (64.0, 0.0, false), (18.0, 0.0, true), (28.0, 0.0, true)];

/// What a card says or shows differently: each option on its own, over each of its formats.
fn variants(kind: &str) -> Vec<Value> {
    let file = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("src/widgets/options/{kind}.json"))).unwrap();
    let all: Map<String, Value> = serde_json::from_str(&file).unwrap();
    fn changes(fields: &Map<String, Value>) -> Vec<Value> {
        let mut out = Vec::new();
        for (k, f) in fields.iter().filter(|(k, _)| !matches!(k.as_str(), "hover" | "pop")) {
            let d = &f["default"];
            let to: Vec<Value> = match f["type"].as_str().unwrap() {
                "enum" => f["values"].as_array().unwrap().iter().filter(|v| *v != d).cloned().collect(),
                "bool" => vec![json!(!d.as_bool().unwrap())],
                "number" => ["min", "max"].iter().map(|m| f[*m].clone()).filter(|v| v != d).collect(),
                "object" => changes(f["fields"].as_object().unwrap()),
                _ => vec![],
            };
            out.extend(to.into_iter().map(|v| json!({ k: v })));
        }
        out
    }
    let mut one = changes(&all);
    one.extend(match kind {
        "system" => vec![json!({"show": ["cpu", "cores", "cpuTemp", "ram", "gpu", "gpuTemp", "gpuMem", "disk", "diskSpace", "net", "battery"]}), json!({"show": ["net"]}), json!({"show": ["cores", "net", "diskSpace"]}), json!({"show": ["cpu", "cores"], "styles": {"cores": "columns"}}), json!({"show": ["cpu", "cores"], "styles": {"cores": "dots"}})],
        "clock" => vec![json!({"tz2": "Asia/Tokyo"}), json!({"tz2": "Asia/Tokyo", "tz2Label": "Tokio"})],
        _ => vec![],
    });
    let main = all.iter().find(|(k, f)| matches!(k.as_str(), "format" | "layout" | "text" | "look") && f["type"] == "enum");
    let formats: Vec<Value> = main.map_or(vec![json!({})], |(k, f)| f["values"].as_array().unwrap().iter().map(|v| json!({ k: v })).collect());
    let mut out = Vec::new();
    for f in &formats {
        out.push(f.clone());
        for c in &one {
            let mut v = f.clone();
            for (k, x) in c.as_object().unwrap() {
                v[k] = x.clone();
            }
            out.push(v);
        }
    }
    out
}

/// A text on screen: what it says, where its ink is, whether it had to be cut.
struct Said {
    text: String,
    px: f32,
    at: [f32; 4],
    cut: bool,
}

fn texts(item: &ItemRc, d: &Dock, out: &mut Vec<Said>) {
    let g = item.geometry();
    let at = item.map_to_window(g.origin);
    if item.borrow().as_ref().clips_children() && (g.size.width <= 0.0 || g.size.height <= 0.0) {
        return; // not shown
    }
    let t = if let Some(t) = item.downcast::<SimpleText>() {
        let t = t.as_pin_ref();
        Some((t.text(), t.font_size().get(), t.horizontal_alignment(), t.vertical_alignment(), false))
    } else if let Some(t) = item.downcast::<ComplexText>() {
        let t = t.as_pin_ref();
        // "…" at its end is on purpose.
        Some((t.text(), t.font_size().get(), t.horizontal_alignment(), t.vertical_alignment(), t.overflow() == TextOverflow::Elide))
    } else {
        None
    };
    if let Some((text, px, ha, va, gives)) = t.filter(|t| !t.0.is_empty()) {
        let win = WindowInner::from_pub(d.ui.window()).window_adapter();
        let size = |o| item.borrow().as_ref().layout_info(o, -1.0, &win, item).preferred;
        let (w, h) = (size(Orientation::Horizontal), size(Orientation::Vertical));
        let x = at.x + match ha {
            TextHorizontalAlignment::Center => (g.size.width - w) / 2.0,
            TextHorizontalAlignment::Right | TextHorizontalAlignment::End => g.size.width - w,
            _ => 0.0,
        };
        let y = at.y + match va {
            TextVerticalAlignment::Center => (g.size.height - h) / 2.0,
            TextVerticalAlignment::Bottom => g.size.height - h,
            _ => 0.0,
        };
        // The letters in the line: from the capitals' top to under the baseline.
        let mid = y + h / 2.0;
        out.push(Said { text: text.to_string(), px, at: [x.max(at.x), mid - px * 0.4, if gives { (x + w).min(at.x + g.size.width) } else { x + w }, mid + px * 0.42], cut: !gives && w > g.size.width + 1.0 });
    }
    let mut child = item.first_child();
    while let Some(c) = child {
        texts(&c, d, out);
        child = c.next_sibling();
    }
}

/// Widget `kind` on every bar: what's wrong with it; its pictures in `out`.
fn audit(kind: &str, out: Option<&Path>) -> Vec<String> {
    crate::settings_app::headless::in_memory();
    let ty = TYPES.iter().find(|t| t.kind == kind).unwrap();
    let mut wrong = Vec::new();
    let mut dock: Option<Dock> = None;
    let mut sheet: Vec<Vec<(usize, usize, Vec<[u8; 4]>)>> = Vec::new();
    for (icon, bar, side) in BARS {
        let mut s = zlagdock_core::presets::apply(&Settings::default(), zlagdock_core::presets::template("islands").unwrap());
        (s.lang, s.icon_size, s.bar_size) = ("es".into(), icon, bar);
        s.position = if side { Position::Left } else { Position::Bottom };
        let name = format!("{icon}/{}{}", crate::bar::dock::thickness(&s), if side { " side" } else { "" });
        // One of each picture.
        let mut seen = std::collections::HashSet::new();
        let mut all: Vec<(String, Entry)> = Vec::new();
        for v in variants(kind) {
            let inst = WidgetInstance { id: format!("{kind}{}", all.len()), kind: kind.into(), place: Place::Bubble, group: None, opts: v.clone() };
            let mut w = (ty.demo)(&inst);
            w.configure(&inst, &s);
            let d = w.view();
            if d.w > 0.0 && seen.insert(format!("{} {:?} {:?}", d.w, d.s.iter().collect::<Vec<_>>(), d.n.iter().map(|n| (n * 10.0).round() as i64).collect::<Vec<_>>())) {
                let rank = all.len();
                all.push((v.to_string(), Entry { id: inst.id.clone(), kind: kind.into(), place: Place::Bubble, card: card_key(&inst), rank, pop: true, click: true, sys: None, warned: false, w }));
            }
        }
        let mut row = Vec::new();
        while !all.is_empty() {
            let rest = all.split_off(all.len().min(40));
            let (labels, list): (Vec<_>, Vec<_>) = std::mem::replace(&mut all, rest).into_iter().unzip();
            let mut r = Registry { seen: Some(true), accent: super::util::accent(&s), col: column(&s).map(|c| (c, scale(&s))), list, ..Default::default() };
            r.data.set_vec(r.list.iter().map(|e| r.row(e)).collect::<Vec<_>>());
            r.relay();
            let d = dock.get_or_insert_with(|| {
                let mon = Monitor { rect: RECT { left: 0, top: 0, right: 24000, bottom: 24000 }, key: "main".into(), device: String::new(), scale: 1.0, hz: 60 };
                Dock::headless(mon, &s)
            });
            d.configure(&s);
            r.apply(&d.ui);
            d.set_widgets(r.layout());
            // Only what the cards draw.
            d.ui.set_tint(slint::Color::default());
            d.ui.set_rim(slint::Color::default());
            d.ui.set_glow(0.0);
            // What moves to its value (700 ms) is there.
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(800) {
                slint::platform::update_timers_and_animations();
                d.step(0.05, None);
                d.render();
                std::thread::sleep(Duration::from_millis(100));
            }
            let mut said = Vec::new();
            texts(&ItemRc::new_root(WindowInner::from_pub(d.ui.window()).component()), d, &mut said);
            let (px, size, pos) = (d.layer.pixels(), d.layer.size, d.layer.pos);
            let ink = |x: i32, y: i32| if x < 0 || y < 0 || x >= size.cx || y >= size.cy { 0 } else { px[(y * size.cx + x) as usize][3] };
            for (i, label) in labels.iter().enumerate() {
                let Some(a) = d.widget_anchor(i).map(|a| a.card) else { continue };
                let (l, t, r, b) = (a.left - pos.x, a.top - pos.y, a.right - pos.x, a.bottom - pos.y);
                let mut say = |what: String| wrong.push(format!("{kind} {name} {label}: {what}"));
                // Its edges across the bar: nothing over them, nor on them.
                let line = |v: i32| (if side { t..b } else { l..r }).filter(|&u| if side { ink(v, u) } else { ink(u, v) } > 20).count();
                let (e0, e1) = if side { (l, r) } else { (t, b) };
                for (what, v) in [("over the start", e0 - 2), ("on the start", e0), ("on the end", e1 - 1), ("over the end", e1 + 1)] {
                    if line(v) > 0 {
                        say(format!("{} px {what}", line(v)));
                    }
                }
                let mine: Vec<&Said> = said.iter().filter(|s| (s.at[0] + s.at[2]) / 2.0 >= l as f32 && (s.at[0] + s.at[2]) / 2.0 < r as f32 && (s.at[1] + s.at[3]) / 2.0 >= t as f32 - 9.0 && (s.at[1] + s.at[3]) / 2.0 < b as f32 + 9.0).collect();
                for (n, s) in mine.iter().enumerate() {
                    if s.at[0] < l as f32 - 1.0 || s.at[2] > r as f32 + 1.0 || s.at[1] < t as f32 || s.at[3] > b as f32 {
                        say(format!("\"{}\" out of its card", s.text));
                    }
                    if s.cut {
                        say(format!("\"{}\" cut", s.text));
                    }
                    for o in &mine[n + 1..] {
                        let over = |k: usize| s.at[k + 2].min(o.at[k + 2]) - s.at[k].max(o.at[k]);
                        if over(0) > 1.0 && over(1) > 1.0 {
                            say(format!("\"{}\" over \"{}\"", s.text, o.text));
                        }
                    }
                }
                let m = 5;
                let (w, h) = ((r - l + 2 * m) as usize, (b - t + 2 * m) as usize);
                let mut img = vec![[70u8, 90, 130, 255]; w * h];
                for y in 0..h as i32 {
                    for x in 0..w as i32 {
                        let (sx, sy) = (l - m + x, t - m + y);
                        let bg = if sx >= l && sx < r && sy >= t && sy < b { [30, 36, 70] } else { [70u8, 90, 130] };
                        let c = if ink(sx, sy) > 0 { px[(sy * size.cx + sx) as usize] } else { [0; 4] };
                        let v: [u8; 3] = std::array::from_fn(|k| (c[k] as u32 + bg[k] as u32 * (255 - c[3] as u32) / 255).min(255) as u8);
                        img[y as usize * w + x as usize] = [v[0], v[1], v[2], 255];
                    }
                }
                row.push((w, h, img));
            }
        }
        sheet.push(row);
    }
    if let Some(out) = out {
        // One bar after another, wrapping.
        const W: usize = 1500;
        let (mut px, mut top) = (Vec::<[u8; 4]>::new(), 0);
        for row in sheet {
            let (mut x, mut h) = (0, 0);
            for (w, ih, img) in row {
                if x + w > W {
                    (x, top, h) = (0, top + h, 0);
                }
                h = h.max(ih);
                px.resize(px.len().max((top + h) * W), [110, 120, 140, 255]);
                for y in 0..ih {
                    let n = w.min(W - x);
                    px[(top + y) * W + x..][..n].copy_from_slice(&img[y * w..][..n]);
                }
                x += w;
            }
            top += h + 8;
            px.resize(top * W, [200, 200, 200, 255]);
        }
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out.join(format!("card-{kind}.png"))).unwrap()), W as u32, top as u32);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(px.as_flattened()).unwrap();
    }
    wrong
}

/// Every widget as it comes, side by side, writes in the same size: only what's drawn in a ring or
/// under it, and the badges, are smaller.
#[test]
fn one_text_size_for_every_widget() {
    crate::settings_app::headless::in_memory();
    for (icon, bar, _) in BARS.into_iter().filter(|b| !b.2) {
        let mut s = zlagdock_core::presets::apply(&Settings::default(), zlagdock_core::presets::template("islands").unwrap());
        (s.lang, s.icon_size, s.bar_size) = ("es".into(), icon, bar);
        let list: Vec<Entry> = TYPES
            .iter()
            .enumerate()
            .map(|(rank, t)| {
                let inst = WidgetInstance { id: t.kind.into(), kind: t.kind.into(), place: Place::Bubble, group: None, opts: Value::Null };
                let mut w = (t.demo)(&inst);
                w.configure(&inst, &s);
                Entry { id: inst.id.clone(), kind: t.kind.into(), place: Place::Bubble, card: card_key(&inst), rank, pop: true, click: true, sys: None, warned: false, w }
            })
            .collect();
        let mut r = Registry { seen: Some(true), accent: super::util::accent(&s), list, ..Default::default() };
        r.data.set_vec(r.list.iter().map(|e| r.row(e)).collect::<Vec<_>>());
        r.relay();
        let mon = Monitor { rect: RECT { left: 0, top: 0, right: 5000, bottom: 1000 }, key: "main".into(), device: String::new(), scale: 1.0, hz: 60 };
        let mut d = Dock::headless(mon, &s);
        r.apply(&d.ui);
        d.set_widgets(r.layout());
        d.step(0.05, None);
        let mut said = Vec::new();
        texts(&ItemRc::new_root(WindowInner::from_pub(d.ui.window()).component()), &d, &mut said);
        let px = super::text_px(scale(&s));
        for (i, t) in TYPES.iter().enumerate() {
            let Some(a) = d.widget_anchor(i).map(|a| a.card) else { continue };
            let (l, r) = ((a.left - d.layer.pos.x) as f32, (a.right - d.layer.pos.x) as f32);
            for s in said.iter().filter(|s| s.at[0] >= l && s.at[0] < r) {
                let small = matches!(t.kind, "system" | "notifications") && s.px < px;
                assert!(s.px == px || small, "{} writes \"{}\" at {} px, not {px}, on a bar for {icon} px icons", t.kind, s.text, s.px);
            }
        }
    }
}

/// Every card fits its bar, however it's set. With `ZLAGDOCK_SHOTS` (a folder), a picture of each too.
/// One type: `ZLAGDOCK_KIND=clock`.
#[test]
#[ignore = "a minute long: run it after changing a card"]
fn every_card_fits() {
    let out = std::env::var_os("ZLAGDOCK_SHOTS").map(std::path::PathBuf::from);
    let only = std::env::var("ZLAGDOCK_KIND").unwrap_or_default();
    let out = out.as_deref();
    // Slint's platform goes by thread.
    let wrong: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = TYPES.iter().filter(|t| only.is_empty() || only.split(',').any(|k| k == t.kind)).map(|t| s.spawn(move || audit(t.kind, out))).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    if let Some(out) = out {
        std::fs::write(out.join("cards.txt"), wrong.join("\n")).unwrap();
    }
    assert!(wrong.is_empty(), "{} don't fit:\n{}", wrong.len(), wrong.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
}
