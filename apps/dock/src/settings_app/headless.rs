//! Settings drawn in memory, no window: its keyboard use as a test, and its pages as pictures to
//! look at (`shots`, run by hand).
use super::{Navigation, preview, themes};
use crate::platform;
use crate::popups::quick::kit;
use crate::ui::{Cfg, Kit, KitSheets, Search, SettingsUi, Show, Themes, Welcome, WidgetsOpts};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::{ComplexText, Flickable, Orientation, SimpleText, TextHorizontalAlignment, TextOverflow, TextWrap};
use i_slint_core::window::WindowInner;
use zlagdock_core::settings::{self, Place, Settings, WidgetInstance};
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_TAB};

struct Memory(Instant);

impl Platform for Memory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(platform::new_window())
    }
    fn duration_since_start(&self) -> Duration {
        self.0.elapsed()
    }
}

/// Slint on this test's thread, to draw or measure. (`platform::init` works once per process: every
/// other test calling it fails.)
pub(crate) fn in_memory() {
    slint::platform::set_platform(Box::new(Memory(Instant::now()))).unwrap();
}

/// Settings on a `w` x `h` picture, with settings `s`.
struct Page {
    ui: SettingsUi,
    win: Rc<MinimalSoftwareWindow>,
    px: RefCell<Vec<PremultipliedRgbaColor>>,
    w: u32,
}

impl Page {
    fn new(s: &Settings, w: u32, h: u32) -> Self {
        in_memory();
        let (ui, win) = platform::create(|| SettingsUi::new().unwrap());
        kit::apply(&ui, s);
        win.set_size(PhysicalSize::new(w, h));
        ui.show().unwrap();
        win.dispatch_event(WindowEvent::WindowActiveChanged(true));
        Page { ui, win, px: RefCell::new(vec![Default::default(); (w * h) as usize]), w }
    }

    fn draw(&self) {
        slint::platform::update_timers_and_animations();
        self.win.draw_if_needed(|r| {
            r.render(&mut self.px.borrow_mut(), self.w as usize);
        });
    }

    fn press(&self, vk: u16) {
        platform::refocus(&self.win);
        platform::key(&self.win, vk.into(), true);
        platform::key(&self.win, vk.into(), false);
        self.draw();
    }

    fn typed(&self, c: char) {
        platform::text(&self.win, c);
        self.draw();
    }

    /// Where the focused element starts, from the window's left.
    fn focus_x(&self) -> f32 {
        let inner = WindowInner::from_pub(self.win.window());
        let item = inner.focus_item.borrow().upgrade();
        item.map_or(-1.0, |i| i.map_to_window(i.geometry().origin).x)
    }

    /// The texts on screen that run past what shows them (their box's clip, or the window), left
    /// or right. One that ends in "…" on purpose, or wraps, only counts if its box runs past.
    fn cut(&self) -> Vec<String> {
        // Its entrance and the `changed` handlers it sets off.
        self.draw();
        self.draw();
        let mut out = Vec::new();
        let root = ItemRc::new_root(WindowInner::from_pub(self.win.window()).component());
        self.walk(&root, (0.0, self.w as f32), &mut out);
        out
    }

    fn walk(&self, item: &ItemRc, clip: (f32, f32), out: &mut Vec<String>) {
        let g = item.geometry();
        let x = item.map_to_window(g.origin).x;
        let mut inside = clip;
        if item.borrow().as_ref().clips_children() {
            inside = (clip.0.max(x), clip.1.min(x + g.size.width));
            // Nothing of it shows (hidden, folded).
            if inside.1 <= inside.0 || g.size.height <= 0.0 {
                return;
            }
            // What scrolls sideways is meant to run past.
            if item.downcast::<Flickable>().is_some_and(|f| f.as_pin_ref().content_width().get() > g.size.width + 1.0) {
                inside = (f32::MIN, f32::MAX);
            }
        }
        // Text, its size and alignment, and whether it gives way (elides or wraps).
        let text = if let Some(t) = item.downcast::<SimpleText>() {
            let t = t.as_pin_ref();
            Some((t.text(), t.font_size().get(), t.horizontal_alignment(), false))
        } else if let Some(t) = item.downcast::<ComplexText>() {
            let t = t.as_pin_ref();
            Some((t.text(), t.font_size().get(), t.horizontal_alignment(), t.wrap() != TextWrap::NoWrap || t.overflow() == TextOverflow::Elide))
        } else {
            None
        };
        // Under 9 px: the words in the little bars drawn as previews, cut like the bar itself.
        if let Some((text, _, align, gives)) = text.filter(|t| !t.0.is_empty() && !(0.1..9.0).contains(&t.1)) {
            let window = WindowInner::from_pub(self.win.window()).window_adapter();
            let wants = item.borrow().as_ref().layout_info(Orientation::Horizontal, -1.0, &window, item).preferred;
            let w = if gives { wants.min(g.size.width) } else { wants };
            let at = x + match align {
                TextHorizontalAlignment::Center => (g.size.width - w) / 2.0,
                TextHorizontalAlignment::Right | TextHorizontalAlignment::End => g.size.width - w,
                _ => 0.0,
            };
            if at < clip.0 - 1.0 || at + w > clip.1 + 1.0 {
                out.push(format!("\"{text}\" at {at:.0}..{:.0}, seen {:.0}..{:.0}", at + w, clip.0, clip.1));
            }
        }
        let mut child = item.first_child();
        while let Some(c) = child {
            self.walk(&c, inside, out);
            child = c.next_sibling();
        }
    }
}

#[test]
fn the_keyboard_reaches_every_control() {
    let p = Page::new(&Settings::default(), 1040, 760);
    let nav = Navigation::new(&p.ui);
    let wrote: Rc<RefCell<Vec<String>>> = Rc::default();
    let w = wrote.clone();
    p.ui.global::<Cfg>().on_write_bool(move |k, _| w.borrow_mut().push(k.into()));
    nav.open("dock");
    p.draw();

    // Tab goes through the page's controls and Space presses them.
    for _ in 0..80 {
        p.press(VK_TAB.0);
        if p.focus_x() > 238.0 {
            p.typed(' ');
        }
    }
    let mut keys = wrote.borrow().clone();
    keys.sort();
    keys.dedup();
    assert!(keys.len() >= 3, "switches pressed with the keyboard: {keys:?}");

    // Over a sheet it stays in the sheet, and Esc closes it.
    p.ui.global::<KitSheets>().set_open("welcome".into());
    p.draw();
    for _ in 0..40 {
        p.press(VK_TAB.0);
        assert!(p.focus_x() > 238.0 / 2.0 && !p.ui.global::<KitSheets>().get_open().is_empty());
    }
    p.press(VK_ESCAPE.0);
    assert_eq!(p.ui.global::<KitSheets>().get_open(), "");

    // What had the focus went with the sheet: the window's keys still answer.
    let query: Rc<RefCell<String>> = Rc::default();
    let q = query.clone();
    p.ui.global::<Search>().on_edited(move |t| *q.borrow_mut() = t.into());
    platform::refocus(&p.win);
    let ctrl = slint::SharedString::from(char::from(Key::Control));
    p.win.dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
    p.win.dispatch_event(WindowEvent::KeyPressed { text: "k".into() });
    p.win.dispatch_event(WindowEvent::KeyReleased { text: "k".into() });
    p.win.dispatch_event(WindowEvent::KeyReleased { text: ctrl });
    p.typed('x');
    assert_eq!(*query.borrow(), "x");
}

/// Settings opens on Templates, on screen before Rust wires it: its cards are there all the same.
#[test]
fn templates_fill_when_settings_opens_on_them() {
    let s = Settings::default();
    let p = Page::new(&s, 1040, 760);
    p.draw();
    let store = super::cfg::Store::new(&p.ui, &s);
    let preview = preview::Previewer::new(&p.ui, &store);
    let _themes = themes::ThemesPage::new(&p.ui, &store, &preview);
    p.draw();
    assert!(p.ui.global::<Themes>().get_cards().row_count() > 0);
}

/// No text or button runs off an edge, in any language, at the narrowest window and at the one it
/// opens with: every page, widget (its sheet and its editor) and step of the welcome.
/// By itself (`cargo test -p zlagdock-dock nothing_is_cut -- --ignored`): the language is the
/// process's, and the tests beside it would read it.
#[test]
#[ignore = "switches the process's language: run by itself"]
fn nothing_is_cut() {
    settings::set_dir(std::env::temp_dir().join("Z LAG Dock-test-cut"));
    let mut cut = Vec::new();
    for lang in ["es", "en", "de", "fr", "it", "pt", "nl", "pl", "tr", "ru", "uk", "ja", "zh", "ko"] {
        // A thread each: Slint's platform is set once per thread.
        for t in [640, 1040].map(|w| std::thread::spawn(move || cut_in(lang, w))) {
            cut.extend(t.join().unwrap());
        }
    }
    assert!(cut.is_empty(), "{} cut:\n{}", cut.len(), cut.join("\n"));
}

fn cut_in(lang: &str, w: u32) -> Vec<String> {
    let widgets = settings::WIDGET_TYPES.iter().map(|k| WidgetInstance { id: format!("{k}-1"), kind: k.to_string(), place: Place::Bubble, group: None, opts: themes::defaults(k) });
    let mut s = Settings { lang: lang.into(), widgets: widgets.collect(), ..settings::parse(None) };
    // Two accounts of one provider: their rows have the most buttons.
    s.widgets.iter_mut().filter(|w| w.kind == "ai").for_each(|w| w.opts["sources"] = serde_json::json!(["claude_cli", "claude_cli#2"]));
    let p = Page::new(&s, w, 760);
    p.ui.global::<Kit>().set_still(true);
    let store = super::cfg::Store::new(&p.ui, &s);
    let nav = Navigation::new(&p.ui);
    let preview = preview::Previewer::new(&p.ui, &store);
    let _general = super::general::GeneralPage::new(&p.ui, &store);
    let _setups = super::backup::BackupGroup::new(&p.ui, &store, &preview);
    let _notify = super::notify::NotifyPage::new(&p.ui, &store);
    let _tray = super::tray::TrayPage::new(&p.ui, &store);
    let _start = super::start::StartPage::new(&p.ui, &store);
    let _dock = super::dock::DockPage::new(&p.ui, &store);
    let catalog = super::catalog::Catalog::new();
    let _icons = super::icons::IconsPage::new(&p.ui, &store, &catalog);
    let _folders = super::folders::FoldersPage::new(&p.ui, &store, &catalog);
    let widgets = super::widgets::WidgetsPage::new(&p.ui, &store);
    super::look::bind(&p.ui, &store);
    super::alttab::bind(&p.ui, &store);
    super::debloat::bind(&p.ui);
    let _themes = themes::ThemesPage::new(&p.ui, &store, &preview);
    let _welcome = super::welcome::WelcomeSheet::new(&p.ui, &store, |_| {});

    let mut out = Vec::new();
    let mut look = |at: String| out.extend(p.cut().into_iter().map(|c| format!("{lang} {w} {at}: {c}")));
    for id in ["themes", "look", "icons", "dock", "folders", "widgets", "tray", "start", "notify", "alttab", "debloat", "general"] {
        nav.open(id);
        // The bar's strip there scrolls sideways by the wheel: running past its box is its way.
        if id == "widgets" {
            p.ui.global::<WidgetsOpts>().set_bubbles(Default::default());
        }
        look(id.into());
    }
    let sheet = |name: &str| p.ui.global::<KitSheets>().set_open(name.into());
    let o = p.ui.global::<WidgetsOpts>();
    nav.open("widgets");
    o.invoke_gallery();
    look("gallery".into());
    for kind in settings::WIDGET_TYPES {
        o.invoke_detail((*kind).into());
        sheet("widget");
        // In a bubble it asks which one too.
        for place in [2, 3] {
            o.set_place(place);
            look(format!("{kind}'s sheet, place {place}"));
        }
        sheet("");
        nav.open("widgets");
        o.invoke_open(format!("{kind}-1").into());
        if *kind == "ai" {
            widgets.frame(); // its accounts' answers
        }
        for tab in [0, 1] {
            o.set_tab(tab);
            look(format!("{kind}'s editor, tab {tab}"));
        }
    }
    nav.open("general");
    sheet("welcome");
    for step in 0..5 {
        p.ui.global::<Welcome>().set_step(step);
        look(format!("welcome {step}"));
    }
    sheet("show");
    for (chapter, line) in [(0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (3, 0), (4, 0), (5, 0)] {
        let g = p.ui.global::<Show>();
        (g.set_version("0.5".into()), g.set_chapter(chapter), g.set_line(line));
        look(format!("announcement {chapter} {line}"));
    }
    out
}

/// Every page as a PNG in the folder `ZLAGDOCK_SHOTS`, to look at a change without opening Settings:
/// `ZLAGDOCK_SHOTS=<folder> cargo test -p zlagdock-dock shots -- --ignored`
/// (the pages read the tests' own settings, never yours).
#[test]
#[ignore = "writes pictures, for a person to look at"]
fn shots() {
    let out = std::path::PathBuf::from(std::env::var_os("ZLAGDOCK_SHOTS").expect("ZLAGDOCK_SHOTS: where the pictures go"));
    let mut s = Settings { lang: std::env::var("ZLAGDOCK_LANG").unwrap_or("es".into()), alt_tab: true, ..zlagdock_core::settings::parse(None) };
    // Any settings over the default ones, as JSON.
    if let Ok(over) = std::env::var("ZLAGDOCK_SET") {
        let mut all = serde_json::to_value(&s).unwrap();
        all.as_object_mut().unwrap().extend(serde_json::from_str::<serde_json::Map<_, _>>(&over).unwrap());
        s = serde_json::from_value(all).unwrap();
    }
    // Widgets whose editor is looked at too, on the Panel tab (System's, on the Widget tab).
    let edited = ["clock", "ai", "system"];
    s.widgets = edited.map(|k| WidgetInstance { id: k.into(), kind: k.into(), place: Place::Bubble, group: None, opts: crate::popups::quick::defaults(k).unwrap() }).into();
    s.widgets[2].opts["styles"] = serde_json::json!({ "ram": "bars" });
    let (w, h) = (1040, 2400);
    let p = Page::new(&s, w, h);
    let store = super::cfg::Store::new(&p.ui, &s);
    let nav = Navigation::new(&p.ui);
    let preview = preview::Previewer::new(&p.ui, &store);
    let _themes = themes::ThemesPage::new(&p.ui, &store, &preview);
    let only = std::env::var("ZLAGDOCK_PAGE").ok(); // just that one
    let _dock = super::dock::DockPage::new(&p.ui, &store);
    let _start = super::start::StartPage::new(&p.ui, &store);
    let _tray = super::tray::TrayPage::new(&p.ui, &store);
    let widgets = super::widgets::WidgetsPage::new(&p.ui, &store);
    let catalog = super::catalog::Catalog::new();
    let _icons = super::icons::IconsPage::new(&p.ui, &store, &catalog);
    let _folders = super::folders::FoldersPage::new(&p.ui, &store, &catalog);
    super::look::bind(&p.ui, &store);
    super::alttab::bind(&p.ui, &store);
    super::debloat::bind(&p.ui);
    for id in ["themes", "islands", "look", "icons", "dock", "folders", "widgets", "tray", "start", "notify", "alttab", "debloat", "general"].into_iter().chain(edited).filter(|id| only.as_deref().is_none_or(|o| o == *id)) {
        if edited.contains(&id) {
            nav.open("widgets");
            widgets.focus(id);
            p.ui.global::<WidgetsOpts>().set_tab((id != "system") as i32);
        } else if id == "islands" {
            nav.open("themes");
            p.ui.global::<Themes>().invoke_show(2);
        } else {
            nav.open(id);
        }
        // Its entrance is over.
        for _ in 0..20 {
            p.draw();
            std::thread::sleep(Duration::from_millis(20));
        }
        p.press(VK_TAB.0);
        let px = p.px.borrow();
        let bytes: Vec<u8> = px.iter().flat_map(|c| [c.red, c.green, c.blue]).collect();
        let file = std::fs::File::create(out.join(format!("{id}.png"))).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&bytes).unwrap();
    }
}
