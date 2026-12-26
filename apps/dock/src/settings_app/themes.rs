//! The Templates page's own (ui/settings/themes.slint): the full templates
//! (zlagdock-core's presets `THEMES`), one section at a time, each card drawn from the settings it
//! would give over the ones now (before any peek); the eye, held, puts one on the bar and lets go
//! of it on release (or when the window loses the focus); Apply keeps it, saves what it replaced as
//! "Before the last change" (General › Your setups) and keeps it here for Undo; the gaming cards'
//! colour picked. A new widget's options are its type's defaults (options.json) under the
//! template's.
//!
//! With many templates a card is worked out only when it's on screen (its section, the page open)
//! and kept until what it depends on changes: what a template keeps of the user's
//! (`presets::kept`), their widgets and the colour picked.
use super::cfg::Store;
use super::preview::Previewer;
use crate::lang::{is_es, tr};
use crate::popups::quick::kit;
use crate::ui::{KitSheets, Nav, PreviewLook, SettingsUi, ThemeCard, Themes, Welcome};
use crate::widgets::schemas;
use zlagdock_core::backup::{self, PREVIOUS};
use zlagdock_core::presets::{self, RECOMMENDED, Section, THEMES, Theme};
use zlagdock_core::settings::{ALL_APPS, Place, Settings, WidgetInstance};
use serde_json::{Value, json};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The templates under chip `i`: 0 the recommended ones, then each section's.
fn under(i: i32) -> Vec<&'static Theme> {
    match usize::try_from(i).ok().and_then(|i| Section::ALL.get(i.checked_sub(1)?)) {
        Some(&s) => THEMES.iter().filter(|th| th.section == s).collect(),
        None => RECOMMENDED.iter().filter_map(|id| presets::theme(id)).collect(),
    }
}

/// The Islands' chip.
pub(super) const ISLANDS: i32 = 2;

/// A section's name, as its chip says it.
pub(super) fn section_name(s: Section, es: bool) -> &'static str {
    let t = tr(es);
    match s {
        Section::Windows => t("Windows", "Windows"),
        Section::Islands => t("Islands", "Islas"),
        Section::Systems => t("Other systems", "Otros sistemas"),
        Section::Uses => t("For each use", "Para cada uso"),
        Section::Gaming => t("For gaming", "Para jugar"),
        Section::Minimal => t("Minimal", "Minimalistas"),
        Section::Palettes => t("Color palettes", "Paletas de color"),
        Section::Glassy => t("Glass", "Cristal"),
    }
}

/// What a card's template brings, at a glance: what `tags` picks the card's from.
fn all_tags(th: &Theme, s: &Settings, light: bool, es: bool) -> Vec<&'static str> {
    let t = tr(es);
    let pill = s.floating && !s.full_width;
    [
        (s.magnify, t("Magnify", "Lupa")),
        (pill && (s.split_start || s.split_tray), t("Bubbles", "Burbujas")),
        (!s.floating, t("Edge", "Pegada")),
        (matches!(s.position, zlagdock_core::settings::Position::Left | zlagdock_core::settings::Position::Right), t("Side bar", "Lateral")),
        (s.position == zlagdock_core::settings::Position::Top, t("On top", "Arriba")),
        (th.icons.is_some(), t("Icons", "Iconos")),
        (s.widgets.iter().any(|w| w.place != Place::Tray), t("Widgets", "Widgets")),
        (s.glass.neon > 0.0, t("Neon", "Neón")),
        (light, t("Light", "Clara")),
    ]
    .into_iter()
    .filter_map(|(has, tag)| has.then_some(tag))
    .collect()
}

/// The tags of each card of a section: the first three that not every one of them has (what they
/// all share tells none apart).
fn tags(all: &[Vec<&'static str>]) -> Vec<Vec<SharedString>> {
    let shared = |tag: &&str| all.len() > 1 && all.iter().all(|x| x.contains(tag));
    all.iter().map(|x| x.iter().filter(|t| !shared(t)).take(3).map(|t| SharedString::from(*t)).collect()).collect()
}

/// The cards worked out for what's the user's now.
#[derive(Default)]
struct Cache {
    /// What they depend on besides the colour: `presets::kept` and the user's widgets.
    of: Option<(Settings, Vec<WidgetInstance>)>,
    /// By template id: the colour, the settings it gives and its card (without tags nor `on`).
    cards: HashMap<&'static str, (Option<String>, Settings, ThemeCard)>,
    /// The models of each card's tags, kept while they're the same (a card is equal to itself).
    tags: HashMap<&'static str, (Vec<SharedString>, ModelRc<SharedString>)>,
}

#[derive(Clone)]
pub struct ThemesPage {
    ui: Weak<SettingsUi>,
    store: Store,
    preview: Previewer,
    cards: Rc<VecModel<ThemeCard>>,
    cache: Rc<RefCell<Cache>>,
    /// The language the chips' names are in.
    chips: Rc<RefCell<Option<String>>>,
    /// The colour picked on each card that offers them (none yet: its first).
    picked: Rc<RefCell<HashMap<&'static str, String>>>,
    /// On the bar while its eye is held: its id, and the settings to go back to.
    peeking: Rc<RefCell<Option<(&'static str, Settings)>>>,
    /// The one applied last and the settings before it, for Undo (kept until undone or dismissed).
    done: Rc<RefCell<Option<(&'static str, Settings)>>>,
}

impl ThemesPage {
    pub fn new(ui: &SettingsUi, store: &Store, preview: &Previewer) -> Self {
        let p = ThemesPage {
            ui: ui.as_weak(),
            store: store.clone(),
            preview: preview.clone(),
            cards: Default::default(),
            cache: Default::default(),
            chips: Default::default(),
            picked: Default::default(),
            peeking: Default::default(),
            done: Default::default(),
        };
        let t = ui.global::<Themes>();
        t.set_cards(ModelRc::from(p.cards.clone()));
        let me = p.clone();
        // The page's cards just came to be: theirs are worked out once that's over. Settings opens
        // on this page, there before this was wired: once now too (nothing if another page opens).
        let shown = move || {
            let me = me.clone();
            slint::Timer::single_shot(Default::default(), move || me.refresh());
        };
        shown();
        t.on_shown(shown);
        let me = p.clone();
        t.on_show(move |i| {
            if let Some(ui) = me.ui.upgrade() {
                ui.global::<Themes>().set_section(i);
                me.refresh();
            }
        });
        let me = p.clone();
        t.on_peek(move |id| me.peek(&id));
        let me = p.clone();
        t.on_unpeek(move || me.unpeek());
        let me = p.clone();
        t.on_apply(move |id| me.apply(&id));
        let me = p.clone();
        t.on_undo(move || me.undo());
        let me = p.clone();
        t.on_dismiss(move || {
            me.done.borrow_mut().take();
            me.refresh();
        });
        let me = p.clone();
        t.on_pick(move |id, i| {
            let Some(th) = presets::theme(&id) else { return };
            if let Some(c) = usize::try_from(i).ok().and_then(|i| th.colors.get(i)) {
                me.picked.borrow_mut().insert(th.id, (*c).to_owned());
                me.refresh();
            }
        });
        let me = p.clone();
        t.on_other(move |id, c| {
            let Some(th) = presets::theme(&id) else { return };
            me.picked.borrow_mut().insert(th.id, kit::hex(c));
            me.refresh();
        });
        p
    }

    /// The cards are on screen: the page, or the welcome's step with them.
    fn visible(ui: &SettingsUi) -> bool {
        let nav = ui.global::<Nav>();
        let page = usize::try_from(nav.get_page()).ok().and_then(|i| nav.get_pages().row_data(i)).is_some_and(|p| p.id == "themes");
        let w = ui.global::<Welcome>();
        page || (ui.global::<KitSheets>().get_open() == "welcome" && w.get_step() == 1 && w.get_whole())
    }

    /// Once a frame: a template held on the bar goes back if its eye is gone with its page.
    pub fn frame(&self) {
        if self.peeking.borrow().is_some() && self.ui.upgrade().is_some_and(|ui| !Self::visible(&ui)) {
            self.unpeek();
        }
    }

    /// The shown section's cards again, if on screen: over the settings now, or those before the
    /// peek while one is on the bar.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !Self::visible(&ui) {
            return;
        }
        let base = self.peeking.borrow().as_ref().map_or_else(|| self.store.current(), |(_, s)| s.clone());
        let es = is_es(&base.lang);
        let t = ui.global::<Themes>();
        if self.chips.borrow().as_deref() != Some(base.lang.as_str()) {
            let names: Vec<SharedString> = [tr(es)("Recommended", "Recomendadas")].into_iter().chain(Section::ALL.iter().map(|&s| section_name(s, es))).map(Into::into).collect();
            let counts: Vec<i32> = (0..names.len() as i32).map(|i| under(i).len() as i32).collect();
            t.set_chip_names(ModelRc::new(VecModel::from(names)));
            t.set_chip_counts(ModelRc::new(VecModel::from(counts)));
            *self.chips.borrow_mut() = Some(base.lang.clone());
        }
        let list = under(t.get_section());
        let cards = self.cards_of(&list, &base, es);
        let side = cards.iter().any(|c| c.pv.position == "left" || c.pv.position == "right");
        t.set_stage(if side { 130.0 } else { 76.0 });
        t.set_dots(list.iter().any(|th| !th.colors.is_empty()));
        if self.cards.row_count() != cards.len() || self.cards.row_data(0).map(|c| c.id) != cards.first().map(|c| c.id.clone()) {
            self.cards.set_vec(cards);
        } else {
            for (i, c) in cards.into_iter().enumerate() {
                if self.cards.row_data(i).as_ref() != Some(&c) {
                    self.cards.set_row_data(i, c);
                }
            }
        }
        t.set_peeking(self.peeking.borrow().as_ref().map_or("", |(id, _)| *id).into());
        let done = self.done.borrow().as_ref().and_then(|(id, _)| presets::theme(id));
        let applied = done.map(|th| tr(es)("Template “{}” applied", "Plantilla «{}» aplicada").replace("{}", tr(es)(th.words.0, th.words.1)));
        t.set_applied(applied.unwrap_or_default().into());
    }

    /// The cards of `list` over `base`: from the cache where nothing they show has changed.
    fn cards_of(&self, list: &[&Theme], base: &Settings, es: bool) -> Vec<ThemeCard> {
        let mut cache = self.cache.borrow_mut();
        let of = (presets::kept(base), base.widgets.clone());
        if cache.of.as_ref() != Some(&of) {
            cache.cards.clear();
            cache.tags.clear();
            cache.of = Some(of);
        }
        for th in list {
            let color = self.color(th);
            if cache.cards.get(th.id).is_none_or(|(c, _, _)| *c != color) {
                let s = presets::apply_theme(base, th, color.as_deref(), &defaults);
                let c = card(th, &s, color.as_deref(), self.preview.look(&s), es);
                cache.cards.insert(th.id, (color, s, c));
            }
        }
        let all: Vec<Vec<&'static str>> = list.iter().map(|th| {
            let (_, s, c) = &cache.cards[th.id];
            all_tags(th, s, is_dark_text(&c.pv), es)
        }).collect();
        let mut out = Vec::with_capacity(list.len());
        for (th, tags) in list.iter().zip(tags(&all)) {
            if cache.tags.get(th.id).is_none_or(|(t, _)| *t != tags) {
                let model = ModelRc::new(VecModel::from(tags.clone()));
                cache.tags.insert(th.id, (tags, model));
            }
            let (_, s, c) = &cache.cards[th.id];
            // In use: applying it would change nothing.
            out.push(ThemeCard { tags: cache.tags[th.id].1.clone(), on: s == base, ..c.clone() });
        }
        out
    }

    /// The colour `th`'s card uses: the one picked, else its first (None: it offers none).
    fn color(&self, th: &Theme) -> Option<String> {
        self.picked.borrow().get(th.id).cloned().or_else(|| th.colors.first().map(|c| (*c).to_owned()))
    }

    /// Template `id` on the bar while its eye is held. The bar follows settings.json, so it is
    /// written there, with a note of the user's own beside it first (`presets::hold_peek`): if
    /// Settings dies meanwhile, theirs come back.
    fn peek(&self, id: &str) {
        let Some(th) = presets::theme(id) else { return };
        if self.peeking.borrow().is_some() {
            return;
        }
        // What's pending first: the user's, as it is, is what comes back.
        self.store.flush(true);
        let before = self.store.current();
        let s = presets::apply_theme(&before, th, self.color(th).as_deref(), &defaults);
        if let Err(e) = presets::hold_peek(&before, &s) {
            eprintln!("settings: no preview, couldn't note the setup to come back to: {e}");
            return;
        }
        *self.peeking.borrow_mut() = Some((th.id, before));
        self.store.replace(s);
        self.store.flush(true);
        self.refresh();
    }

    /// The eye let go (or the window left, or closing): the bar as it was.
    pub fn unpeek(&self) {
        let peeked = self.peeking.borrow_mut().take();
        if let Some((_, before)) = peeked {
            self.store.replace(before);
            self.store.flush(true);
            // Theirs written: the note goes (not written: it puts them back).
            presets::recover_peek();
            self.refresh();
        }
    }

    /// Template `id` kept; what it replaces saved as "Before the last change" and kept for Undo.
    fn apply(&self, id: &str) {
        self.unpeek();
        let Some(th) = presets::theme(id) else { return };
        let before = self.store.current();
        let after = presets::apply_theme(&before, th, self.color(th).as_deref(), &defaults);
        // In use already: nothing to keep, and the previous setup stays as it was.
        if after == before {
            return;
        }
        // The setup on disk is the one being replaced.
        self.store.flush(true);
        if let Err(e) = backup::save(PREVIOUS, None) {
            eprintln!("settings: couldn't keep the previous setup: {e}");
        }
        self.store.replace(after);
        *self.done.borrow_mut() = Some((th.id, before));
        self.refresh();
    }

    /// Back to the settings before the last template applied. What was changed since isn't lost:
    /// the setup being left is saved as "Before the last change".
    fn undo(&self) {
        self.unpeek();
        let done = self.done.borrow_mut().take();
        if let Some((_, s)) = done {
            self.store.flush(true);
            if let Err(e) = backup::save(PREVIOUS, None) {
                eprintln!("settings: couldn't keep the previous setup: {e}");
            }
            self.store.replace(s);
        }
        self.refresh();
    }
}

/// A widget type's default options: its options.json read over nothing (the welcome's too).
pub(super) fn defaults(kind: &str) -> Value {
    let schema = match kind {
        "agenda" => schemas::agenda(),
        "ai" => schemas::ai(),
        "clipboard" => schemas::clipboard(),
        "clock" => schemas::clock(),
        "command" => schemas::command(),
        "desktop" => schemas::desktop(),
        "display" => schemas::display(),
        "media" => schemas::media(),
        "peripherals" => schemas::peripherals(),
        "privacy" => schemas::privacy(),
        "system" => schemas::system(),
        "weather" => schemas::weather(),
        k => match schemas::hosted(k) {
            Some(s) => s,
            None => return json!({}),
        },
    };
    schema.read(&Value::Null).to_value()
}

/// The preview's text on the glass is dark (`preview::look`'s rule: a light glass).
fn is_dark_text(pv: &PreviewLook) -> bool {
    pv.fg.red() < 128
}

/// How big `pv`'s bar fits in a card's picture (210 px wide; 130 tall for a side bar): the sample
/// apps, Start and the tray, against the preview's own size.
fn zoom(pv: &PreviewLook) -> f32 {
    let side = pv.position == "left" || pv.position == "right";
    let (slot, gap) = match pv.framed {
        true if side => (pv.tile + 2.0 * pv.vp, 0.0),
        true => ((pv.tile + 2.0 * pv.vp) * pv.wide, 0.0),
        false => (pv.tile, 5.0),
    };
    let apart = [pv.split_start, pv.split_tray].iter().filter(|&&x| x).count() as f32;
    let tray = if side { 90.0 } else { 100.0 };
    let along = 6.0 * slot + 5.0 * gap + tray + 16.0 * apart + 30.0;
    ((if side { 125.0 } else { 205.0 }) / along).clamp(0.4, 0.85)
}

/// Template `th`'s card from the settings `s` it gives (`pv`: their preview), its colour `color`;
/// its tags and whether it's in use are the section's and the moment's.
fn card(th: &Theme, s: &Settings, color: Option<&str>, pv: PreviewLook, es: bool) -> ThemeCard {
    let t = tr(es);
    let colors: Vec<Color> = th.colors.iter().filter_map(|c| kit::parse_hex(c)).collect();
    let color_at = color.and_then(|c| th.colors.iter().position(|x| x.eq_ignore_ascii_case(c))).map_or(-1, |i| i as i32);
    debug_assert_eq!(th.icons.is_some(), s.app_looks.contains_key(ALL_APPS));
    ThemeCard {
        id: th.id.into(),
        name: t(th.words.0, th.words.1).into(),
        line: t(th.words.2, th.words.3).into(),
        tags: Default::default(),
        colors: ModelRc::new(VecModel::from(colors)),
        color_at,
        accent: kit::parse_hex(&s.accent).unwrap_or_default(),
        zoom: zoom(&pv),
        pv,
        on: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zlagdock_core::settings::parse;

    fn pv(s: &Settings) -> PreviewLook {
        super::super::preview::look(s, Default::default())
    }

    #[test]
    fn cards_and_their_tags() {
        let fresh = parse(None);
        let neon = presets::theme("neon").unwrap();
        let s = presets::apply_theme(&fresh, neon, Some("#123456"), &defaults);
        let c = card(neon, &s, Some("#123456"), pv(&s), true);
        // Another colour than its own: none of its dots is picked; the accent is that colour.
        assert_eq!((c.color_at, c.colors.row_count()), (-1, neon.colors.len()));
        assert_eq!((kit::hex(c.accent).as_str(), c.name.as_str()), ("#123456", "Neón"));
        let s = presets::apply_theme(&fresh, neon, None, &defaults);
        let c = card(neon, &s, Some(neon.colors[2]), pv(&s), false);
        assert_eq!(c.color_at, 2);
        assert!(c.pv.neon > 0.0 && !is_dark_text(&c.pv));
        // A native one draws its Windows' bar: Windows 7's framed buttons and its tray.
        let w7 = presets::theme("win7").unwrap();
        let s = presets::apply_theme(&fresh, w7, None, &defaults);
        let c = card(w7, &s, None, pv(&s), false);
        assert!(c.pv.framed && !c.pv.floating);
        assert_eq!(c.pv.tray_style.as_str(), "win7");
        // What every card of a section has tells none apart.
        let t = tags(&[vec!["Edge", "Magnify", "Widgets"], vec!["Edge", "Neon", "Widgets", "Light", "Icons"]]);
        assert_eq!(t[0], ["Magnify"]);
        assert_eq!(t[1], ["Neon", "Light", "Icons"]);
        assert!(under(0).iter().map(|t| t.id).eq(RECOMMENDED) && under(1).iter().all(|t| t.section == Section::ALL[0]));
        // Every chip has cards, and its tags never repeat one on all of them.
        for chip in 0..=Section::ALL.len() as i32 {
            let all: Vec<Vec<&str>> = under(chip)
                .into_iter()
                .map(|th| {
                    let s = presets::apply_theme(&fresh, th, None, &defaults);
                    all_tags(th, &s, is_dark_text(&pv(&s)), false)
                })
                .collect();
            let picked = tags(&all);
            assert!(all.len() > 1 && picked.iter().all(|t| t.len() <= 3), "{chip}");
        }
    }

    #[test]
    fn new_widgets_get_their_types_defaults() {
        // The template's options over the type's: the music widget keeps its other defaults.
        let s = presets::apply_theme(&parse(None), presets::theme("neon").unwrap(), None, &defaults);
        let music = s.widgets.iter().find(|w| w.id == "media-neon").unwrap();
        let all = defaults("media");
        let keys = all.as_object().unwrap();
        assert!(!keys.is_empty() && keys.keys().all(|k| music.opts.get(k).is_some()));
        assert_eq!(defaults("nope"), json!({}));
    }

    /// Every option in `set` comes out of reading `read` as it went in: it exists and takes it.
    fn kept_by_the_schema(id: &str, set: &Value, read: &Value) {
        match set {
            Value::Object(o) => {
                for (k, v) in o {
                    let got = read.get(k).unwrap_or_else(|| panic!("{id}: no option {k}"));
                    kept_by_the_schema(&format!("{id}.{k}"), v, got);
                }
            }
            Value::Number(n) => assert_eq!(read.as_f64(), n.as_f64(), "{id}"),
            _ => assert_eq!(read, set, "{id}"),
        }
    }

    #[test]
    fn widget_options_are_the_ones_their_types_have() {
        // What the system widget can show.
        let metrics = defaults("system")["hover"]["metrics"].clone();
        let metrics: Vec<&str> = metrics.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let schema = |kind: &str, opts: &Value| {
            let schema = match kind {
                "ai" => schemas::ai(),
                "awake" | "notifications" => schemas::hosted(kind).unwrap(),
                "clock" => schemas::clock(),
                "media" => schemas::media(),
                "peripherals" => schemas::peripherals(),
                "privacy" => schemas::privacy(),
                "system" => schemas::system(),
                "weather" => schemas::weather(),
                k => panic!("{k}: add its schema to this test"),
            };
            schema.read(opts).to_value()
        };
        for th in THEMES.iter() {
            for w in &th.widgets {
                kept_by_the_schema(&format!("{}: {}", th.id, w.kind), &w.opts, &schema(w.kind, &w.opts));
                for m in w.opts.get("show").filter(|_| w.kind == "system").and_then(Value::as_array).into_iter().flatten() {
                    assert!(metrics.contains(&m.as_str().unwrap()), "{}: {m}", th.id);
                }
            }
            if let Some(clock) = &th.clock {
                let clock = Value::Object(clock.clone());
                kept_by_the_schema(&format!("{}: clock", th.id), &clock, &schema("clock", &clock));
            }
        }
    }

    /// WCAG's contrast between two opaque colours.
    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let lum = |c: [f32; 3]| {
            let l = c.map(|v| {
                let v = v / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn rgb(c: Color) -> [f32; 3] {
        [c.red() as f32, c.green() as f32, c.blue() as f32]
    }

    #[test]
    fn text_reads_on_every_glass() {
        for th in THEMES.iter() {
            let s = presets::apply_theme(&parse(None), th, None, &defaults);
            let tint = rgb(kit::parse_hex(&s.glass.tint).unwrap());
            let a = s.glass.tint_alpha;
            let pv = pv(&s);
            let fg = rgb(pv.fg);
            let over = |bg: f32| tint.map(|c| c * a + bg * (1.0 - a));
            if a >= 0.6 {
                assert!(contrast(fg, over(128.0)) >= 4.5, "{}: text {:.1}", th.id, contrast(fg, over(128.0)));
                // The accent marks the open apps on it (dots and lines; the framed buttons are white).
                let accent = rgb(kit::parse_hex(&s.accent).unwrap());
                assert!(matches!(s.indicator.as_str(), "button" | "flat") || contrast(accent, over(if is_dark_text(&pv) { 255.0 } else { 0.0 })) >= 2.5, "{}: accent", th.id);
            }
            if a >= 0.75 {
                assert!(contrast(fg, over(0.0)) >= 3.0 && contrast(fg, over(255.0)) >= 3.0, "{}: text over any wallpaper", th.id);
            }
            // A light glass says Start's colour: the bar's own is white.
            if is_dark_text(&pv) && !matches!(s.start_icon.as_str(), "orb" | "Z LAG Dock") {
                assert!(s.start_color != "auto", "{}: a white Start on a light bar", th.id);
                let start = rgb(if s.start_color == "accent" { kit::parse_hex(&s.accent).unwrap() } else { kit::parse_hex(&s.start_color).unwrap() });
                assert!(contrast(start, over(128.0)) >= 2.5, "{}: Start", th.id);
            }
        }
    }
}
