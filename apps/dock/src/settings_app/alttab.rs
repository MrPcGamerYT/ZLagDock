//! The Alt + Tab page's preview (ui/settings/alttab.slint): the switcher's own panel, laid out by
//! the switcher itself with made-up windows, smaller than on screen. The page's rows are bound to
//! the settings by key (Cfg).
use super::cfg::Store;
use super::preview::swatch_tile;
use crate::popups::pour;
use crate::popups::switcher::{self, Kind};
use crate::ui::{PourShape, SettingsUi, SwitchItem, Tabs};
use zlagdock_core::settings::{Position, Settings};
use slint::{Color, ComponentHandle, ModelRc, VecModel};

/// Title and app (en, es), and shape of the made-up windows.
const WINDOWS: [((&str, &str), (&str, &str), f32); 6] = [
    (("Trip to Lisbon", "Viaje a Lisboa"), ("Browser", "Navegador"), 1.7),
    (("Weekly report", "Informe semanal"), ("Documents", "Documentos"), 1.45),
    (("Beach photos", "Fotos de la playa"), ("Photos", "Fotos"), 1.6),
    (("Shopping list", "Lista de la compra"), ("Notes", "Notas"), 0.8),
    (("Road trip mix", "Música para el viaje"), ("Music", "Música"), 1.5),
    (("Downloads", "Descargas"), ("Files", "Archivos"), 1.5),
];

/// The preview's height (alttab.slint's), and the panel's room in it (logical px; its width is the page's).
const STAGE: f32 = 290.0;
const HEIGHT: f32 = 262.0;

/// alttab.slint's little bar of islands: how tall, how far from the edge and from the panel, and how
/// wide the apps' is.
const BAR: (f32, f32, f32, f32) = (28.0, 8.0, 6.0, 132.0);

/// It comes out of the bar with these settings, wherever `altTabPlace` says.
fn pours(s: &Settings) -> bool {
    s.islands() && !s.position.vertical() && !crate::ui::flat(s) && (cfg!(test) || crate::bar::arrange::animations())
}

/// The first `n` made-up windows (at most) laid out in `room`.
pub(super) fn made_up(kind: Kind, n: usize, px: f32, room: (f32, f32), find: bool, keys: bool, t: impl Fn(&'static str, &'static str) -> &'static str) -> (switcher::Lay, Vec<SwitchItem>) {
    let icon = kind.icon(px).round() as u32;
    let windows: Vec<_> = (0..n.min(WINDOWS.len())).map(|i| (t(WINDOWS[i].0.0, WINDOWS[i].0.1), t(WINDOWS[i].1.0, WINDOWS[i].1.1), WINDOWS[i].2, swatch_tile(i as i32 % 5, icon))).collect();
    switcher::sample(kind, px, &windows, room, find, keys)
}

pub fn bind(ui: &SettingsUi, store: &Store) {
    let refresh = {
        let (ui, store) = (ui.as_weak(), store.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let (s, g) = (store.current(), ui.global::<Tabs>());
            let kind = Kind::of(&s);
            let px = kind.px(&s) * if kind == Kind::Thumbs { 0.42 } else { 0.62 };
            let t = crate::lang::tr(crate::lang::is_es(&s.lang));
            let (room, poured) = (g.get_room().max(300.0), pours(&s));
            let (bar, edge, gap, apps) = BAR;
            let (px, high) = if poured { (px * 0.86, HEIGHT - bar - gap) } else { (px, HEIGHT) };
            // One row of pictures: where it is on the screen shows.
            let n = match kind {
                Kind::Thumbs => ((room / 122.0) as usize).max(2),
                Kind::Icons => 6,
                Kind::List => 4,
            };
            let (lay, items) = made_up(kind, n, px, (room, high), s.alt_tab_search, s.alt_tab_keys, t);
            let up = s.position == Position::Bottom;
            g.set_top(if up { STAGE - edge - bar - gap - lay.h } else { edge + bar + gap });
            g.set_bar(if up { STAGE - edge - bar } else { edge });
            g.set_poured(if poured {
                let (mid, y) = (room / 2.0 + 12.0, g.get_top());
                let neck = [mid - apps / 2.0, g.get_bar(), mid + apps / 2.0, g.get_bar() + bar];
                PourShape { on: true, bg: Color::from_rgb_u8(0x2b, 0x2c, 0x31), path: pour::still(neck, [mid - lay.w / 2.0, y, mid + lay.w / 2.0, y + lay.h], up, bar / 2.0).into(), ..Default::default() }
            } else {
                Default::default()
            });
            let over = if s.alt_tab_same { crate::keyhook::over_tab() } else { String::new() };
            g.set_keys(ModelRc::new(VecModel::from(if s.alt_tab_keys { switcher::keys(&lay, &over, t) } else { Vec::new() })));
            g.set_items(ModelRc::new(VecModel::from(items)));
            g.set_kind(kind as i32);
            g.set_w(lay.w);
            g.set_h(lay.h);
            g.set_icon_px(kind.icon(px));
            let b = lay.big.unwrap_or_default();
            (g.set_bx(b[0]), g.set_by(b[1]), g.set_bw(b[2]), g.set_bh(b[3]));
        }
    };
    refresh();
    ui.global::<Tabs>().on_resized(refresh.clone());
    store.watch(refresh);
}
