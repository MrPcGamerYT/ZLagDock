//! App icons' own (ui/settings/icons.slint): the global
//! look drawn on a few of the bar's apps, the apps changed drawn as the bar draws them, the list to
//! add one from, the format painter (a copied format given with a click each, taken back with
//! another, until "Done" or Escape), and an app's editor (Nav.view `app:<key>`): its look kept by
//! catalog.rs `put_look`, its stage drawn a moment after the options settle, its own image picked
//! in Windows' Open dialog (core's `shell::picture`, on a thread), a program picked from a file
//! (core's `applook::pick_program`, on a thread). The dock's "Customize icon and name…" opens the
//! editor (`focus`). Written whole: `appLooks`' keys hold dots and backslashes.
use super::catalog::{self, App, Catalog, Looks, MAX, PX, RUNNING};
use super::cfg::Store;
use crate::platform;
use crate::popups::quick::kit;
use crate::ui::{IconOpts, Kit, LookTile, LookView, Nav, PickRow, SettingsUi};
use crate::widgets::Inbox;
use zlagdock_core::settings::{ALL_APPS, AppLook};
use zlagdock_core::shell::applook;
use zlagdock_core::shell::dialogs::{self, Filter};
use zlagdock_core::shell::picture;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A view of the page that is an app's editor: `app:<key>`.
const VIEW: &str = "app:";

/// The editor's stage is drawn again this long after the options stop moving.
const SETTLE: Duration = Duration::from_millis(60);

/// The stage's icons' px (shown at 64: sharp at 200 %).
const STAGE_PX: i32 = 128;

/// The apps drawn with the global look on its row and on its editor's stage.
const SAMPLES: usize = 5;

#[derive(Default)]
struct State {
    /// The page was shown: what it draws is kept up to date from then on.
    opened: bool,
    source: usize,
    query: String,
    /// The format copied: from which app, and its look then (only its format counts).
    clip: Option<(String, AppLook)>,
    /// The apps painted, with their look before (None: none).
    painted: Vec<(String, Option<AppLook>)>,
    /// Apps painted from the list: they stay in it (ticked) until painting ends, so the rows don't
    /// move under the pointer.
    kept: Vec<String>,
    /// The look the stage is drawn with, and its icons drawn last (shown while the next ones are).
    drawn: Option<(String, AppLook)>,
    last: Vec<Image>,
}

#[derive(Clone)]
pub struct IconsPage {
    ui: Weak<SettingsUi>,
    store: Store,
    cat: Catalog,
    st: Rc<RefCell<State>>,
    tiles: Rc<VecModel<LookTile>>,
    rows: Rc<VecModel<PickRow>>,
    globals: Rc<VecModel<Image>>,
    /// An image picked for an app, made its icon (None: not a picture this PC reads).
    image: Inbox<(String, Option<String>)>,
    program: Inbox<App>,
    settle: Rc<Timer>,
}

/// The app view `v` is the editor of.
fn app_of(v: &str) -> Option<&str> {
    v.strip_prefix(VIEW).filter(|k| !k.is_empty())
}

/// The look's colour named `field`.
fn colour<'a>(l: &'a mut AppLook, field: &str) -> Option<&'a mut String> {
    match field {
        "tint" => Some(&mut l.tint),
        "plate" => Some(&mut l.plate),
        "outline" => Some(&mut l.outline),
        "glow" => Some(&mut l.glow),
        _ => None,
    }
}

/// The look's number named `field` set to `v`.
fn set_number(l: &mut AppLook, field: &str, v: f32) {
    match field {
        "scale" => l.scale = v,
        "tintStrength" => l.tint_strength = v,
        "outlineWidth" => l.outline_width = v,
        "glowSize" => l.glow_size = v,
        _ => {}
    }
}

impl IconsPage {
    pub fn new(ui: &SettingsUi, store: &Store, cat: &Catalog) -> Self {
        let p = IconsPage {
            ui: ui.as_weak(),
            store: store.clone(),
            cat: cat.clone(),
            st: Rc::default(),
            tiles: Rc::new(VecModel::default()),
            rows: Rc::new(VecModel::default()),
            globals: Rc::new(VecModel::default()),
            image: Inbox::new(),
            program: Inbox::new(),
            settle: Rc::default(),
        };
        let o = ui.global::<IconOpts>();
        o.set_tiles(ModelRc::from(p.tiles.clone()));
        o.set_rows(ModelRc::from(p.rows.clone()));
        o.set_global_icons(ModelRc::from(p.globals.clone()));
        o.on_app_of(|v| SharedString::from(app_of(&v).unwrap_or_default()));
        let me = p.clone();
        o.on_opened(move || me.opened());
        let me = p.clone();
        o.on_click(move |k| me.click(&k));
        let me = p.clone();
        o.on_add(move |r| me.add(&r));
        let me = p.clone();
        o.on_act(move |k, a| me.act(&k, &a));
        let me = p.clone();
        o.on_stop(move || me.stop());
        let me = p.clone();
        o.on_pick_source(move |i| {
            let i = i.max(0) as usize;
            me.st.borrow_mut().source = i;
            me.cat.want(i, i == RUNNING);
            me.refresh();
        });
        let me = p.clone();
        o.on_search(move |t| {
            me.st.borrow_mut().query = t.to_string();
            me.refresh();
        });
        let me = p.clone();
        o.on_from_file(move || me.from_file());
        let me = p.clone();
        o.on_text(move |f, v| {
            if f == "name" {
                me.set(true, |l| l.name = v.to_string());
            }
        });
        let me = p.clone();
        o.on_number(move |f, v, done| me.set(done, |l| set_number(l, &f, v)));
        let me = p.clone();
        o.on_toggle(move |f, on| {
            me.set(true, |l| match f.as_str() {
                "tintColorsOnly" => l.tint_colors_only = on,
                "shadow" => l.shadow = on,
                _ => {}
            })
        });
        let me = p.clone();
        o.on_color_mode(move |f, m| {
            me.set(true, |l| {
                if let Some(c) = colour(l, &f) {
                    *c = catalog::to_color(m, c, "#ffffff");
                }
            })
        });
        let me = p.clone();
        // The picker's drag: written at most every so often (Store).
        o.on_color(move |f, c| {
            me.set(false, |l| {
                if let Some(x) = colour(l, &f) {
                    *x = kit::hex(c);
                }
            })
        });
        let me = p.clone();
        o.on_pick_image(move || me.pick_image());
        let me = p.clone();
        o.on_own_image(move || me.set(true, |l| l.image.clear()));
        let me = p.clone();
        o.on_to_global(move || me.to_global());
        p
    }

    fn es(&self) -> bool {
        self.ui.upgrade().is_some_and(|ui| ui.global::<Kit>().get_es())
    }

    /// The app whose editor is open.
    fn editing(&self) -> Option<String> {
        let ui = self.ui.upgrade()?;
        app_of(&ui.global::<Nav>().get_view()).map(str::to_owned)
    }

    /// `k`'s name: the global look's, or the app's.
    fn name(&self, k: &str) -> String {
        if k == ALL_APPS {
            return (if self.es() { "Aspecto global" } else { "Global look" }).into();
        }
        self.cat.name_of(k)
    }

    /// The page shows: the bar's apps and Start's are read (once), the apps open now again when
    /// they're the list shown.
    fn opened(&self) {
        let source = {
            let mut st = self.st.borrow_mut();
            st.opened = true;
            st.source
        };
        self.cat.want(catalog::BAR, false);
        self.cat.want(catalog::ALL, false);
        self.cat.want(source, source == RUNNING);
        self.refresh();
    }

    /// App `k`'s editor (the global look's for "*").
    fn edit(&self, k: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        {
            let mut st = self.st.borrow_mut();
            st.opened = true;
            st.drawn = None;
            st.last.clear();
        }
        ui.global::<Nav>().set_view(format!("{VIEW}{k}").into());
        self.refresh();
    }

    /// "Customize icon and name…" from an app's menu on the bar (`--settings icons <app>`).
    pub fn focus(&self, k: &str) {
        self.cat.want(catalog::BAR, false);
        self.cat.want(catalog::ALL, false);
        self.edit(k);
    }

    fn painting(&self) -> bool {
        self.st.borrow().clip.is_some()
    }

    /// A tile or the global row: its editor, or while painting the format given or taken back
    /// (not on the one it was copied from).
    fn click(&self, k: &str) {
        let from = self.st.borrow().clip.as_ref().map(|(f, _)| f.clone());
        match from {
            Some(f) if !f.eq_ignore_ascii_case(k) => self.paint(k),
            Some(_) => {}
            None => self.edit(k),
        }
    }

    /// A row of the list to add from: the same, the row kept while painting.
    fn add(&self, r: &PickRow) {
        if !self.painting() {
            return self.edit(&r.key);
        }
        self.cat.pick(&r.key, &r.name);
        {
            let mut st = self.st.borrow_mut();
            if !st.kept.iter().any(|x| x.eq_ignore_ascii_case(&r.key)) {
                st.kept.push(r.key.to_string());
            }
        }
        self.paint(&r.key);
    }

    /// A menu's entry, or the editor's foot: on app `k`.
    fn act(&self, k: &str, a: &str) {
        match a {
            "edit" => self.edit(k),
            "copy" => {
                let l = catalog::shown_look(&catalog::looks(&self.store), k);
                self.st.borrow_mut().clip = Some((k.to_owned(), l));
                self.refresh();
            }
            // From its editor, given as it is; from the list, painted (another click takes it back).
            "paste" if self.editing().is_some_and(|e| e.eq_ignore_ascii_case(k)) => self.paste(k),
            "paste" => {
                if !self.st.borrow().painted.iter().any(|(x, _)| x.eq_ignore_ascii_case(k)) {
                    self.paint(k);
                }
            }
            "reset" => self.write(|looks| catalog::put_look(looks, k, AppLook::default()), true),
            _ => {}
        }
    }

    /// The copied format onto `k`'s look (its name and image kept).
    fn paste(&self, k: &str) {
        let Some((_, clip)) = self.st.borrow().clip.clone() else { return };
        self.write(
            |looks| {
                let own = catalog::stored(looks, k).unwrap_or_default();
                catalog::put_look(looks, k, catalog::with_format(&own, &clip));
            },
            true,
        );
    }

    /// Painting: `k` given the copied format, or, given it already, its look as it was.
    fn paint(&self, k: &str) {
        let was = {
            let mut st = self.st.borrow_mut();
            st.painted.iter().position(|(x, _)| x.eq_ignore_ascii_case(k)).map(|at| st.painted.remove(at).1)
        };
        match was {
            Some(was) => self.write(|looks| catalog::put_look(looks, k, was.unwrap_or_default()), true),
            None => {
                let before = catalog::stored(&catalog::looks(&self.store), k);
                self.st.borrow_mut().painted.push((k.to_owned(), before));
                self.paste(k);
            }
        }
    }

    /// Painting ends: the list's rows go where they belong.
    pub fn stop(&self) {
        {
            let mut st = self.st.borrow_mut();
            st.clip = None;
            st.kept.clear();
            st.painted.clear();
        }
        self.refresh();
    }

    /// Change the looks with `f`, write them (`now`, or soon: a slider's drag) and show them.
    fn write(&self, f: impl FnOnce(&mut Looks), now: bool) {
        let mut looks = catalog::looks(&self.store);
        f(&mut looks);
        catalog::write_looks(&self.store, &looks, now);
        self.refresh();
    }

    /// The editor's app's look, as it shows (the global one while it has none), changed by `f`.
    fn set(&self, now: bool, f: impl FnOnce(&mut AppLook)) {
        let Some(app) = self.editing() else { return };
        self.set_for(&app, now, f);
    }

    fn set_for(&self, app: &str, now: bool, f: impl FnOnce(&mut AppLook)) {
        self.write(
            |looks| {
                let mut l = catalog::shown_look(looks, app);
                f(&mut l);
                catalog::put_look(looks, app, l);
            },
            now,
        );
    }

    /// This app's effects and size become the global look; the app then follows it.
    fn to_global(&self) {
        let Some(app) = self.editing() else { return };
        self.write(
            |looks| {
                let l = catalog::shown_look(looks, &app);
                catalog::put_look(looks, ALL_APPS, catalog::with_format(&AppLook::default(), &l));
                catalog::put_look(looks, &app, l);
            },
            true,
        );
    }

    /// Windows' Open dialog for the editor's app's own image; it becomes its icon once read.
    fn pick_image(&self) {
        let Some(app) = self.editing() else { return };
        let (inbox, owner, es) = (self.image.clone(), platform::framed_hwnd(), self.es());
        std::thread::spawn(move || {
            let filter = Filter { name: if es { "Imágenes" } else { crate::lang::en("Images") }, spec: picture::FILTER };
            let Some(path) = dialogs::open_file(owner, "", &filter) else { return };
            inbox.put((app, picture::icon_url(std::path::Path::new(&path))));
        });
    }

    /// Any program or shortcut, even one Start doesn't list: its editor once picked.
    fn from_file(&self) {
        let (inbox, owner, es) = (self.program.clone(), platform::framed_hwnd(), self.es());
        std::thread::spawn(move || {
            let (title, filter) = if es { ("Elegir un programa", "Programas y accesos directos") } else { ("Choose a program", "Programs and shortcuts") };
            if let Some(a) = applook::pick_program(owner, title, filter) {
                inbox.put(a);
            }
        });
    }

    /// The page as the settings, the lists and the icons are now.
    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !self.st.borrow().opened {
            return;
        }
        let o = ui.global::<IconOpts>();
        let looks = catalog::looks(&self.store);
        let accent = catalog::accent(&self.store);
        let cat = &self.cat;
        let changed: Vec<&String> = looks.keys().filter(|k| *k != ALL_APPS).collect();
        let is_changed = |k: &str| changed.iter().any(|c| c.eq_ignore_ascii_case(k));
        let samples: Vec<String> = cat.list(catalog::BAR).unwrap_or_default().into_iter().map(|(k, _)| k).filter(|k| !is_changed(k)).take(SAMPLES).collect();
        {
            let st = self.st.borrow();
            let painted = |k: &str| st.painted.iter().any(|(x, _)| x.eq_ignore_ascii_case(k));
            let from = st.clip.as_ref().map(|(f, _)| f.as_str());

            // The global look on a few of the bar's apps (as they are without one).
            let global = catalog::global_look(&looks);
            let icons = samples.iter().map(|k| match &global {
                Some(g) => cat.styled(k, g, &accent, PX),
                None => cat.own(k),
            });
            catalog::sync(&self.globals, icons.map(Option::unwrap_or_default).collect());
            o.set_global_on(global.is_some());
            o.set_global_own(looks.contains_key(ALL_APPS));
            o.set_global_painted(painted(ALL_APPS));

            // The apps changed, as the bar draws them.
            let tiles = changed
                .iter()
                .map(|k| {
                    let own = &looks[k.as_str()];
                    let icon = cat.styled(k, &catalog::shown_look(&looks, k), &accent, PX);
                    let (name, sub) = if own.name.is_empty() { (cat.name_of(k), String::new()) } else { (own.name.clone(), cat.name_of(k)) };
                    LookTile {
                        key: k.as_str().into(),
                        name: name.into(),
                        sub: sub.into(),
                        has_icon: icon.is_some(),
                        icon: icon.unwrap_or_default(),
                        painted: painted(k),
                        source: from.is_some_and(|f| f.eq_ignore_ascii_case(k)),
                    }
                })
                .collect();
            catalog::sync(&self.tiles, tiles);

            // Painting: from which app.
            o.set_painting(from.is_some());
            if let Some(f) = from {
                let shown = catalog::shown_look(&looks, f);
                let name = if shown.name.is_empty() { self.name(f) } else { shown.name.clone() };
                o.set_from(f.into());
                o.set_from_name(name.into());
                o.set_from_icon(if f == ALL_APPS { self.globals.iter().next().unwrap_or_default() } else { cat.styled(f, &shown, &accent, PX).unwrap_or_default() });
            }

            // One more to change: the ones not changed yet (or painted from here) that match.
            let found = cat.found(st.source, &st.query, |k| st.kept.iter().any(|x| x.eq_ignore_ascii_case(k)) || !is_changed(k));
            let rows = found.iter().flatten().take(MAX).map(|(k, name)| {
                let icon = cat.own(k);
                PickRow { key: k.as_str().into(), name: name.as_str().into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default(), done: painted(k), tag: SharedString::new() }
            });
            catalog::sync(&self.rows, rows.collect());
            o.set_source(st.source as i32);
            o.set_loading(found.is_none());
            o.set_more(found.map_or(0, |f| f.len().saturating_sub(MAX)) as i32);
        }
        if let Some(app) = self.editing() {
            self.refresh_view(&o, &app, &looks, &accent, samples);
        }
    }

    /// The editor: the look as it shows, the stage drawn with it once it settles.
    fn refresh_view(&self, o: &IconOpts<'_>, app: &str, looks: &Looks, accent: &str, samples: Vec<String>) {
        let all = app == ALL_APPS;
        let look = catalog::shown_look(looks, app);
        let mut st = self.st.borrow_mut();
        // Each step of a slider drawn would queue many: the stage follows a moment after.
        if !st.drawn.as_ref().is_some_and(|(k, _)| k == app) {
            st.drawn = Some((app.to_owned(), look.clone()));
            st.last.clear();
        } else if st.drawn.as_ref().is_some_and(|(_, l)| *l != look) {
            let (me, k, l) = (self.clone(), app.to_owned(), look.clone());
            self.settle.start(TimerMode::SingleShot, SETTLE, move || {
                me.st.borrow_mut().drawn = Some((k.clone(), l.clone()));
                me.refresh();
            });
        }
        let drawn = st.drawn.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        let keys = if all { samples } else { vec![app.to_owned()] };
        // Until the new ones are drawn, the ones before.
        st.last.resize(keys.len(), Image::default());
        for (i, k) in keys.iter().enumerate() {
            if let Some(img) = self.cat.styled(k, &drawn, accent, STAGE_PX) {
                st.last[i] = img;
            }
        }
        let es = self.es();
        let name = self.name(app);
        let note = if all {
            if es { "Lo toman todas las apps a las que no des un aspecto propio." } else { crate::lang::en("Every app you don't give a look of its own takes it.") }
        } else if catalog::follows_global(looks, app) {
            if es { "Tiene el aspecto global: cámbialo aquí para darle uno propio." } else { crate::lang::en("It has the global look: change it here to give it its own.") }
        } else {
            ""
        };
        let col = |c: &str| catalog::color_of(c);
        o.set_view(LookView {
            key: app.into(),
            all,
            label: if look.name.is_empty() { name.as_str().into() } else { look.name.as_str().into() },
            name: name.into(),
            icons: ModelRc::new(VecModel::from(st.last.clone())),
            note: note.into(),
            own_name: look.name.as_str().into(),
            image: !look.image.is_empty(),
            scale: look.scale,
            tint: catalog::mode_of(&look.tint),
            tint_color: col(&look.tint),
            tint_strength: look.tint_strength,
            tint_colors_only: look.tint_colors_only,
            plate: catalog::mode_of(&look.plate),
            plate_color: col(&look.plate),
            outline: catalog::mode_of(&look.outline),
            outline_color: col(&look.outline),
            outline_width: look.outline_width,
            glow: catalog::mode_of(&look.glow),
            glow_color: col(&look.glow),
            glow_size: look.glow_size,
            shadow: look.shadow,
            has_own: catalog::stored(looks, app).is_some(),
            can_paste: st.clip.as_ref().is_some_and(|(f, _)| !f.eq_ignore_ascii_case(app)),
            can_global: !all && !catalog::follows_global(looks, app),
        });
    }

    /// The threads' answers: an image picked (the app's own icon), a program picked (its editor).
    pub fn frame(&self) {
        if let Some((app, Some(url))) = self.image.take() {
            self.set_for(&app, true, |l| l.image = url);
        }
        if let Some((k, name)) = self.program.take() {
            self.cat.pick(&k, &name);
            self.edit(&k);
        }
    }

    /// When a thread's answer waits.
    pub fn due(&self) -> Option<Instant> {
        self.image.due().into_iter().chain(self.program.due()).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_and_fields() {
        assert_eq!(app_of(r"app:C:\Tools\Notes.exe"), Some(r"C:\Tools\Notes.exe"));
        assert_eq!(app_of("app:*"), Some("*"));
        assert_eq!(app_of("app:"), None);
        assert_eq!(app_of("volume"), None);
        let mut l = AppLook::default();
        set_number(&mut l, "glowSize", 12.0);
        set_number(&mut l, "nope", 1.0);
        *colour(&mut l, "plate").unwrap() = "accent".into();
        assert_eq!((l.glow_size, l.plate.as_str()), (12.0, "accent"));
        assert!(colour(&mut l, "name").is_none());
    }
}
