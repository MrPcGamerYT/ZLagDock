//! Start's search: apps, settings and files (these off the UI thread), and its results.
use super::*;

/// A cell of the search's results, as Windows' Start groups them: apps, settings, files.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Res {
    /// A group's heading (not a stop).
    Head(String),
    /// Indexes into `Start::apps`, `Start::sets`' list, `Open::files`.
    App(usize),
    Page(usize),
    File(usize),
    /// "Search files for …": Explorer's search.
    More,
}

/// How many settings and files the results show (Windows' Start shows a few of each); more
/// settings when no app matches: they are what was asked for.
pub(super) const SETS: usize = 4;
pub(super) const SETS_ALONE: usize = 8;
pub(super) const FILES: usize = 8;

/// Control Panel in the Apps folder: the icon of its items' results.
pub(super) const PANEL_APP: &str = r"shell:AppsFolder\Microsoft.Windows.ControlPanel";

/// The settings the search finds (`Start::load_sets`), and the language the table was made for.
pub(super) struct Sets {
    pub(super) es: bool,
    pub(super) cat: Arc<Catalog>,
}

/// What a setting picked from the search is remembered by (`Picks`), apart from the apps' keys.
pub(super) fn set_key(name: &str) -> String {
    format!("setting:{name}")
}

/// A setting's icon for a `px` box: its own glyph in the rows' text colour `fg` (kept in
/// `glyphs` once drawn: (font, glyph and size, px, colour)), else Control Panel's or the
/// Settings app's. `small`: the box is a 16 px one (classic's results), which the glyph nearly
/// fills; in a bigger one it is 5/8 of it, as in Windows' own results.
pub(super) fn set_icon(s: &Setting, px: u32, small: bool, fg: slint::Color, glyphs: &mut HashMap<(String, u32, u32), Image>, apps: &mut Apps) -> Image {
    let (glyph, font) = match &s.icon {
        winsettings::Icon::Glyph(glyph, font) => (glyph, font),
        winsettings::Icon::Panel => return apps.icon_at(PANEL_APP, px),
        winsettings::Icon::Settings => return apps.icon_at(finder::SETTINGS_APP, px),
    };
    let fill = if small { 0.875 } else { 0.625 };
    let key = (format!("{font}\n{glyph}\n{fill}"), px, fg.as_argb_encoded());
    if let Some(img) = glyphs.get(&key) {
        return img.clone();
    }
    match applook::glyph_rgba(glyph, font, px, fill, (fg.red(), fg.green(), fg.blue())) {
        Some(rgba) => {
            let img = Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, px, px));
            glyphs.insert(key, img.clone());
            img
        }
        None => apps.icon_at(finder::SETTINGS_APP, px),
    }
}

/// Start's file search, as the settings say (`Search::new`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Search {
    /// Windows' index too (Z LAG Dock's own folders always: crawl.rs has none when there are none).
    pub(super) index: bool,
    /// What starts a search inside files ("" none), and the largest file it reads.
    pub(super) prefix: String,
    pub(super) max_bytes: u64,
}

impl Search {
    pub(super) fn new(s: &Settings) -> Search {
        let prefix = if s.search_content { s.search_prefix.trim().to_string() } else { String::new() };
        Search { index: s.search_index, prefix, max_bytes: (s.search_content_mb.max(1) as u64) << 20 }
    }

    /// What to look for inside files, when `q` asks for that.
    pub(super) fn inside<'a>(&self, q: &'a str) -> Option<&'a str> {
        (!self.prefix.is_empty()).then(|| q.trim_start().strip_prefix(self.prefix.as_str())).flatten().map(str::trim)
    }
}

/// Z LAG Dock's own folders, read as `s` says: none while Windows' Start is the one used. At start
/// and at every settings change (nothing is read again when the folders' settings didn't change).
pub fn crawl(s: &Settings) {
    let folders = if s.start_menu == "windows" { Vec::new() } else { s.search_folders.clone() };
    crawl::configure(crawl::Opts { folders, exclude: s.search_exclude.clone(), hidden: s.search_hidden });
}

/// The file search: the query wanted next (and how) and whether its worker runs; the last answer
/// (the query, its files), picked up by `frame`; the number of the query asked last, which a
/// newer one or a closed Start changes (a search inside files stops at once then).
pub(super) static FIND: Mutex<(Option<(String, Search)>, bool)> = Mutex::new((None, false));
pub(super) static FOUND: Mutex<Option<(String, Vec<(String, String)>)>> = Mutex::new(None);
pub(super) static ASKED: AtomicU64 = AtomicU64::new(0);

/// Look for `q`'s files off the UI thread: by name in Windows' index and Z LAG Dock's own folders
/// (both, ~ms), or, after the prefix, inside them (the index's text at once, Z LAG Dock's folders read
/// on every core, what's found shown as it comes). One worker: keys typed meanwhile only change
/// what it looks for next (the last of them).
pub(super) fn find_files(q: String, how: Search) {
    ASKED.fetch_add(1, Ordering::AcqRel);
    let mut f = FIND.lock().unwrap_or_else(|e| e.into_inner());
    f.0 = Some((q, how));
    if std::mem::replace(&mut f.1, true) {
        return;
    }
    std::thread::spawn(|| loop {
        let ((q, how), asked) = {
            let mut f = FIND.lock().unwrap_or_else(|e| e.into_inner());
            match f.0.take() {
                Some(r) => (r, ASKED.load(Ordering::Acquire)),
                None => break f.1 = false,
            }
        };
        let stale = || ASKED.load(Ordering::Acquire) != asked;
        let send = |list: Vec<(String, String)>| {
            *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some((q.clone(), list));
            _ = slint::invoke_from_event_loop(|| {});
        };
        // Paths both sources found: once (the index's first).
        let merge = |a: &[(String, String)], b: &[crawl::Hit]| -> Vec<(String, String)> {
            let mut seen: HashSet<String> = a.iter().map(|x| x.0.to_lowercase()).collect();
            a.iter().cloned().chain(b.iter().filter(|h| !finder::junk(&h.path) && seen.insert(h.path.to_lowercase())).map(|h| (h.path.clone(), h.name.clone()))).collect()
        };
        let trees = crawl::trees();
        match how.inside(&q) {
            Some(text) => {
                // Typing on: wait for a pause before reading thousands of files.
                std::thread::sleep(Duration::from_millis(150));
                if stale() {
                    continue;
                }
                let indexed = if how.index { finder::content(text, FILES) } else { Vec::new() };
                send(indexed.clone());
                let mine = crawl::content(&trees, text, FILES, how.max_bytes, &stale, &mut |h| send(merge(&indexed, h)));
                if !stale() {
                    send(merge(&indexed, &mine));
                }
            }
            None => {
                // More than shown: `found` ranks them by name, then drops the apps' own shortcuts.
                // Folders first (the user's own, then the index's), then files: `found` ranks them
                // by name, earlier first among equals.
                let mut indexed = finder::user_folders();
                if how.index {
                    indexed.extend(finder::folders(&q, 10));
                    indexed.extend(finder::files(&q, 30));
                }
                let mut seen = HashSet::new();
                indexed.retain(|x| seen.insert(x.0.to_lowercase()));
                send(merge(&indexed, &crawl::names(&trees, &q, 30)));
            }
        }
    });
}

/// A search inside files going on stops (Start closed).
pub(super) fn stop_finding() {
    ASKED.fetch_add(1, Ordering::AcqRel);
}

impl Start {
    /// Re-run the search (typing, a fresh list): `appsearch`'s ranking (name, program file, id,
    /// aliases; initials, scattered letters, a typo), back to the top.
    pub(super) fn filter(&mut self, apps: &mut Apps) {
        let by_use = self.by_use;
        let Some(o) = &mut self.open else { return };
        // Ties go to what was picked for this query before, then to the most used.
        let q = fold(o.q.trim());
        let (list, picks) = (&self.apps, &self.picks);
        let used: Vec<String> = self.freq.iter().map(|f| fold(&f.name)).collect();
        // After the prefix: inside files only (the last name search's files go: they're not that).
        let inside = self.search.inside(&o.q).is_some();
        if inside != o.inside {
            (o.inside, o.files) = (inside, Vec::new());
        }
        let found = if inside {
            Vec::new()
        } else {
            let picked = picks.for_query(&q);
            self.index.search_scored(&o.q, |i| {
                let freq = used.iter().position(|f| *f == list[i].2).map_or(0, |p| 100 - 3 * p.min(30) as i32);
                picked.get(list[i].1.as_str()).copied().unwrap_or(0) + freq
            })
        };
        o.app_score = found.iter().map(|h| h.1).max().unwrap_or(0);
        o.hits = found.into_iter().map(|h| h.0).collect();
        if o.g.kind == Kind::Win8 {
            // Typing goes to the Apps view; its list is every app, by name or the most used first
            // (then the rest A–Z), and it starts from its left edge.
            if !o.q.is_empty() {
                o.view = View::Apps;
            } else if by_use && o.sortable {
                let rank = |i: usize| self.freq.iter().position(|f| fold(&f.name) == self.apps[i].2).unwrap_or(usize::MAX);
                o.hits.sort_by_cached_key(|&i| rank(i));
            }
            (o.sx, o.sx_to) = (0.0, 0.0);
        }
        if o.q.trim().is_empty() {
            o.files.clear();
        } else {
            find_files(o.q.clone(), self.search.clone());
        }
        self.results();
        let Some(o) = &mut self.open else { return };
        o.regeo();
        self.lay();
        let Some(o) = &mut self.open else { return };
        (o.top, o.pos, o.sel) = (0, 0.0, o.head());
        self.relist();
        self.rows(apps);
    }

    /// The settings to search: Windows' own once they are read, else the table in `es`'s language.
    pub(super) fn load_sets(&mut self, es: bool) {
        match winsettings::current() {
            Some(cat) if self.sets.as_ref().is_some_and(|s| Arc::ptr_eq(&s.cat, &cat)) => {}
            Some(cat) => self.sets = Some(Sets { es, cat }),
            None if self.sets.as_ref().is_some_and(|s| s.es == es) => {}
            None => self.sets = Some(Sets { es, cat: Arc::new(Catalog::new(finder::pages(es))) }),
        }
    }

    /// The search's cells: the apps found, the settings, the files (`Open::files`), each
    /// group under its heading where the list has them (classic always, as Windows 7's
    /// "Programs (N)"; the others once there is more than apps), then "Search
    /// files for …" (not on classic, whose "See more results" is that, nor Windows 8.1's).
    /// The settings before the apps when one of them is what was typed (a word of it) and no
    /// app is (letters of it at most): "Add or remove programs" isn't under an app that merely
    /// has those letters. Nothing typed: every app (the full one's and Windows 8.1's lists).
    pub(super) fn results(&mut self) {
        // Windows' settings may have been read since the menu opened.
        if let Some(es) = self.open.as_ref().map(|o| o.es) {
            self.load_sets(es);
        }
        let Some(o) = &mut self.open else { return };
        o.res.clear();
        if o.q.trim().is_empty() {
            o.res.extend(o.hits.iter().map(|&a| Res::App(a)));
            return;
        }
        let t = crate::lang::tr(o.es);
        // A whole page before a setting inside one, among equals; what was picked for this
        // query before, first.
        let found: Vec<(usize, i32)> = match &self.sets {
            Some(s) if !o.inside => {
                let picked = self.picks.for_query(&fold(o.q.trim()));
                let list = &s.cat.list;
                s.cat.index.search_scored(&o.q, |i| {
                    let pick = if picked.is_empty() { 0 } else { picked.get(set_key(&list[i].name).as_str()).copied().unwrap_or(0) };
                    pick + if list[i].page { 25 } else { 0 }
                })
            }
            _ => Vec::new(),
        };
        let first = found.iter().map(|f| f.1).max().unwrap_or(0) >= STRONG && o.app_score < STRONG;
        let pages: Vec<usize> = found.into_iter().take(if o.hits.is_empty() { SETS_ALONE } else { SETS }).map(|f| f.0).collect();
        let classic = o.g.kind == Kind::Classic;
        let heads = classic || ((matches!(o.g.kind, Kind::Tiles | Kind::Grid) || o.g.kind.cards()) && (!pages.is_empty() || !o.files.is_empty()));
        let mut groups: [(&str, Vec<Res>); 3] = [
            (if classic { t("Programs", "Programas") } else { t("Apps", "Aplicaciones") }, o.hits.iter().map(|&a| Res::App(a)).collect()),
            (t("Settings", "Configuración"), pages.into_iter().map(Res::Page).collect()),
            (t("Files", "Archivos"), (0..o.files.len()).map(Res::File).collect()),
        ];
        if first {
            groups.swap(0, 1);
        }
        if o.g.kind.cards() && groups.iter().all(|g| g.1.is_empty()) {
            o.res.push(Res::Head(t("No results", "Sin resultados").to_string()));
        }
        for (name, cells) in groups {
            if cells.is_empty() {
                continue;
            }
            if heads {
                // Windows 7 counts them; 10 and 11 don't.
                o.res.push(Res::Head(if classic { format!("{name} ({})", cells.len()) } else { name.to_string() }));
            }
            o.res.extend(cells);
        }
        if !matches!(o.g.kind, Kind::Classic | Kind::Win8) {
            o.res.push(Res::More);
        }
    }

    /// The file search's answer, if it is for what is typed now: the files by how well their
    /// name matches (the latest changed first among equals), the apps' own shortcuts (on the
    /// desktop...) left out, the first `FILES`; into the list without moving it.
    pub(super) fn found(&mut self, apps: &mut Apps) {
        let Some((q, list)) = FOUND.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let Some(o) = &mut self.open else { return };
        if q != o.q {
            return;
        }
        let names: HashSet<&str> = self.apps.iter().map(|a| a.2.as_str()).collect();
        let list: Vec<(String, String)> = list
            .into_iter()
            .filter_map(|(path, name)| {
                // Explorer shows a shortcut without its extension.
                let link = std::path::Path::new(&path).extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"));
                let name = if link { std::path::Path::new(&name).file_stem().map_or(name.clone(), |s| s.to_string_lossy().into_owned()) } else { name };
                (!(link && names.contains(fold(&name).as_str()))).then_some((path, name))
            })
            .collect();
        o.files = if o.inside {
            list.into_iter().take(FILES).collect() // by where the text is: the order found
        } else {
            let index = Index::new(list.iter().map(|(p, n)| (n.as_str(), p.as_str(), "")));
            index.search(&q, |i| 30 - i.min(30) as i32).into_iter().take(FILES).map(|i| list[i].clone()).collect()
        };
        // The selection stays on its cell, wherever that is now: the files bring headings in
        // above it (Windows 10's and the grid's have none while there are only apps), and kept
        // by its place it moved to the cell before, which Enter then opened.
        let (sel, kept) = (o.sel, o.res.get(o.sel).cloned());
        self.results();
        self.lay();
        let Some(o) = &mut self.open else { return };
        o.sel = kept.and_then(|k| o.res.iter().position(|r| *r == k)).unwrap_or(sel).min(o.total().saturating_sub(1));
        o.skip_heads(true);
        self.rows(apps);
    }
}
