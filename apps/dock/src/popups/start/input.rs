//! Start's input: `msg` (keys, the pointer, the wheel) and what a click runs.
use super::*;

/// Box point `p` in `r` (x, y, width, height).
fn over(r: &[f32; 4], p: (f32, f32)) -> bool {
    p.0 >= r[0] && p.0 < r[0] + r[2] && p.1 >= r[1] && p.1 < r[1] + r[3]
}

impl Start {
    /// Input on its window. A pick closes it first, then runs: what it opens isn't disturbed by
    /// our window going away. A right click on an app or a file: what app.rs shows the menu of.
    pub fn msg(&mut self, m: Msg, apps: &mut Apps) -> Option<Ctx> {
        let o = self.open.as_mut()?;
        let (mut go, mut close, mut refilter, mut relist, mut moved) = (None, false, false, false, false);
        let mut ctx = None;
        let g = o.g;
        o.layer.forward(m, o.scale); // the search field's clicks and drags
        if matches!(m, Msg::Key(_) | Msg::Char(_)) {
            o.layer.refocus();
        }
        if g.kind == Kind::Bento && self.blocks_msg(m, apps) {
            return None;
        }
        let o = self.open.as_mut()?;
        match m {
            Msg::Move(x, y) => {
                o.hot = o.hot_at(x, y);
                if let Some(Hot::Row(i)) = o.hot {
                    o.sel = i;
                }
                o.picked = matches!(o.hot, Some(Hot::Row(_)));
                if g.kind == Kind::Win8 {
                    self.peeked = o.edge(x, y).or(self.peeked);
                }
            }
            Msg::Leave => {
                (o.hot, o.picked) = (None, false);
                o.ui.set_tile_down(-1);
            }
            // The transparent margin lets clicks through (and that deactivates us): only the box is
            // ours. The full one is all box: a press on nothing in it closes it.
            Msg::Down(btn, wx, wy) => {
                // This window never takes the activation on a click. Our context menu has it: take it, so
                // the menu sees it lost it and closes. Or Windows didn't give it as Start opened, and
                // nothing typed came here.
                if o.ctx || !o.layer.focused() {
                    o.layer.take_focus();
                }
                let (x, y) = (wx as f32 / o.scale - g.pad, wy as f32 / o.scale - g.pad_y);
                close = (!o.on_box(x, y) && o.hot_at(wx, wy) != Some(Hot::User)) || (g.kind == Kind::Full && o.hot_at(wx, wy).is_none() && !g.in_search(x, y));
                // Windows 8.1: a pressed tile shrinks a little until the button is let go.
                if g.kind == Kind::Win8 && btn == Button::Left {
                    if let Some(Hot::Tile(i)) = o.hot_at(wx, wy) {
                        o.ui.set_tile_down(i as i32);
                    }
                }
            }
            Msg::Up(Button::Left, x, y) => {
                o.ui.set_tile_down(-1);
                go = o.hot_at(x, y);
                o.sub &= go.is_some(); // a click on nothing closes the power submenu
            }
            Msg::Up(Button::Right, x, y) => {
                o.ui.set_tile_down(-1);
                if let Some(Hot::Row(i)) = o.hot_at(x, y) {
                    o.sel = i;
                    ctx = if o.listing() {
                        o.lines.get(i).filter(|l| l.folder.is_none() && !l.head).map(|l| Ctx::App(l.key.clone(), l.name.clone()))
                    } else {
                        // Apps and files (a Settings page has nothing to act on).
                        match o.res.get(i) {
                            Some(&Res::App(a)) => Some(Ctx::App(self.apps[a].1.clone(), self.apps[a].0.clone())),
                            Some(&Res::File(f)) => Some(Ctx::File(o.files[f].0.clone(), o.files[f].1.clone())),
                            _ => None,
                        }
                    };
                    o.ctx = ctx.is_some();
                } else if let Some(Hot::Tile(i)) = o.hot_at(x, y) {
                    let file = |k: &str| self.files.iter().any(|r| r.prog.key == k);
                    ctx = o.tiles.get(i).map(|t| if file(&t.key) { Ctx::File(t.key.clone(), t.name.clone()) } else { Ctx::App(t.key.clone(), t.name.clone()) });
                    o.ctx = ctx.is_some();
                }
            }
            // Windows 8.1 scrolls sideways (up is left); `frame` glides `sx` to it.
            Msg::Wheel(d, ..) if g.kind == Kind::Win8 => {
                o.sx_to = (o.sx_to - d as f32 / 120.0 * W8_NOTCH).clamp(0.0, o.max_sx);
            }
            // Over the board's month: back and on.
            Msg::Wheel(d, x, y) if g.kind == Kind::Board && over(&o.cells.cal, o.at(x, y)) => {
                o.wheel += d;
                o.month -= o.wheel / 120;
                o.wheel %= 120;
                o.calendar();
            }
            Msg::Wheel(d, ..) => {
                // The lists: 3 rows a notch; the full one's grid: 1. What doesn't make a row yet is
                // kept for the next turn: a touchpad's small parts of a notch scrolled nothing.
                let step = if g.kind == Kind::Full { 1 } else { 3 };
                let max = o.total().div_ceil(g.cols).saturating_sub(g.rows) as i32;
                o.wheel += d * step;
                let rows = o.wheel / 120;
                o.wheel -= rows * 120;
                o.top = ((o.top / g.cols) as i32 - rows).clamp(0, max) as usize * g.cols;
                moved = true;
            }
            // Windows 8.1: Left / Right scroll the tiles or walk the apps, Down / Up go between the
            // two screens (and walk the apps), Esc steps back: the search, the Apps view, then it
            // closes. The search field gets what it gets in the other menus.
            Msg::Key(key) if g.kind == Kind::Win8 => {
                let is = |v: VIRTUAL_KEY| key == v.0 as u32;
                let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) < 0 };
                let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
                let sideways = is(VK_LEFT) || is(VK_RIGHT);
                let to_field = [VK_BACK, VK_DELETE, VK_HOME, VK_END, VK_SHIFT, VK_CONTROL].iter().any(|&v| is(v)) || (ctrl && (0x41..=0x5a).contains(&key)) || (sideways && (ctrl || shift || !o.q.is_empty()));
                let in_apps = o.view == View::Apps;
                let n = o.total();
                if to_field {
                    o.layer.key(key, true);
                } else if is(VK_ESCAPE) {
                    if o.sub {
                        o.sub = false; // the power menu first
                    } else if !o.q.is_empty() {
                        o.q.clear();
                        o.ui.set_query("".into());
                        refilter = true;
                    } else if in_apps {
                        o.view = View::Start;
                        refilter = true;
                    } else {
                        close = true;
                    }
                } else if is(VK_RETURN) {
                    if in_apps && o.sel < n {
                        go = Some(Hot::Row(o.sel));
                    }
                } else if is(VK_DOWN) && !in_apps {
                    o.view = View::Apps;
                    refilter = true;
                } else if is(VK_UP) && in_apps && o.sel == 0 && o.q.is_empty() {
                    o.view = View::Start;
                    refilter = true;
                } else if in_apps && n > 0 && (is(VK_DOWN) || is(VK_UP) || sideways) {
                    let by = if sideways { g.rows } else { 1 };
                    // Nothing marked yet: the first arrow marks the app, the next ones move.
                    if o.marked() {
                        o.sel = if is(VK_DOWN) || is(VK_RIGHT) { (o.sel + by).min(n - 1) } else { o.sel.saturating_sub(by) };
                    }
                    o.picked = true;
                    o.reveal_app();
                    moved = true;
                } else if sideways {
                    o.sx_to = (o.sx_to + if is(VK_RIGHT) { W8_NOTCH } else { -W8_NOTCH }).clamp(0.0, o.max_sx);
                }
            }
            Msg::Key(key) => {
                let is = |v: VIRTUAL_KEY| key == v.0 as u32;
                let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) < 0 };
                let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
                // The search field takes the editing keys, the modifiers, Ctrl+letter shortcuts and
                // Left / Right (caret, words, selection) once there is text or Ctrl / Shift is down.
                let in_column = matches!(o.hot, Some(Hot::Place(_) | Hot::Power(_) | Hot::Arrow | Hot::More));
                let sideways = is(VK_LEFT) || is(VK_RIGHT);
                let to_field = [VK_BACK, VK_DELETE, VK_HOME, VK_END, VK_SHIFT, VK_CONTROL].iter().any(|&v| is(v))
                    || (ctrl && (0x41..=0x5a).contains(&key))
                    || (sideways && (ctrl || shift || (!o.q.is_empty() && !in_column)));
                let side = g.cols > 1 && sideways;
                let classic = g.kind == Kind::Classic;
                let arrow = is(VK_DOWN) || is(VK_UP) || sideways;
                let col = if classic { column(o.hot, VIRTUAL_KEY(key as u16)) } else { None };
                // Classic, as Windows 7: Down past the list's last row reaches "All Programs" /
                // "Back" / "See more results"; there Up goes back, Enter or Right opens it.
                let at_more = classic && o.hot == Some(Hot::More);
                if to_field {
                    o.layer.key(key, true);
                } else if g.kind.cards() && o.sub && (is(VK_DOWN) || is(VK_UP) || is(VK_RETURN)) {
                    // Power's menu.
                    let (at, n) = (o.hot.and_then(|h| if let Hot::Sub(k) = h { Some(k) } else { None }), o.nsub);
                    if is(VK_RETURN) {
                        go = at.map(Hot::Sub);
                    } else {
                        o.hot = Some(Hot::Sub(at.map_or(if is(VK_DOWN) { 0 } else { n - 1 }, |k| (k + if is(VK_DOWN) { 1 } else { n - 1 }) % n)));
                    }
                } else if o.home() && !o.picked && arrow {
                    o.walk(VIRTUAL_KEY(key as u16));
                } else if o.home() && !o.picked && is(VK_RETURN) {
                    go = o.hot;
                } else if o.home() && is(VK_UP) && (0..o.sel).all(|i| o.is_head(i)) && !o.tiles.is_empty() {
                    // The side panel's list: up from its first app, back to the tiles.
                    (o.picked, o.hot, o.top) = (false, o.tiles.iter().rposition(|t| t.w > 0.0).map(Hot::Tile), 0);
                    moved = true;
                } else if at_more && is(VK_UP) {
                    o.hot = None;
                    o.sel = o.total().saturating_sub(1).max(o.head());
                    let r = o.sel / g.cols;
                    o.top = (o.top / g.cols).min(r).max((r + 1).saturating_sub(g.rows)) * g.cols;
                    moved = true;
                } else if at_more && (is(VK_RETURN) || is(VK_RIGHT)) {
                    go = Some(Hot::More);
                } else if at_more && is(VK_DOWN) {
                } else if let Some(h) = col {
                    o.hot = h;
                } else if classic && is(VK_DOWN) && o.sel + 1 >= o.total() {
                    o.hot = Some(Hot::More);
                    moved = true;
                } else if is(VK_ESCAPE) {
                    // Classic: the power submenu, then All Programs go first.
                    if o.sub {
                        o.sub = false;
                    } else if o.tree && o.q.is_empty() {
                        go = Some(Hot::More);
                    } else {
                        close = true;
                    }
                } else if is(VK_RETURN) {
                    go = match o.hot {
                        Some(h @ (Hot::Place(_) | Hot::Power(_) | Hot::Arrow | Hot::Sub(_))) if g.kind == Kind::Classic => Some(h),
                        _ if o.sel < o.total() && (o.marked() || !g.kind.cards()) => Some(Hot::Row(o.sel)),
                        _ if g.kind == Kind::Classic && !o.q.is_empty() => Some(Hot::More), // no match: "See more results"
                        _ => None,
                    };
                } else if (is(VK_DOWN) || is(VK_UP) || side) && o.total() > 0 {
                    let by = if side { 1 } else { g.cols };
                    // Nothing marked yet (Windows 10's and the grid's own list): the first arrow
                    // marks the cell Enter opens, the next ones move. Classic's search header
                    // isn't a stop.
                    if o.marked() {
                        o.sel = if is(VK_DOWN) || is(VK_RIGHT) { (o.sel + by).min(o.total() - 1) } else { o.sel.saturating_sub(by).max(o.head()) };
                    }
                    o.skip_heads(is(VK_DOWN) || is(VK_RIGHT));
                    o.picked = true;
                    let r = o.sel / g.cols;
                    o.top = (o.top / g.cols).min(r).max((r + 1).saturating_sub(g.rows)) * g.cols;
                    moved = true;
                }
            }
            Msg::KeyUp(key) => o.layer.key(key, false),
            Msg::Char(c) => {
                if let Some(c) = char::from_u32(c).filter(|c| !c.is_control()) {
                    o.layer.text(c);
                }
            }
            Msg::Deactivate => close = !o.ctx,
            _ => {}
        }
        // What the field holds now (typed, pasted, cut, deleted...).
        let text = o.ui.get_query();
        if text.as_str() != o.q {
            o.q = text.to_string();
            refilter = true;
        }
        // Classic: a folder opens / closes in place, "All Programs" / "Back" swaps the list, the
        // arrow opens / closes the power submenu, × empties the search.
        match go {
            Some(Hot::Row(i)) if o.listing() && o.lines[i].folder.is_some() => {
                let k = o.lines[i].key.clone();
                if !o.expanded.remove(&k) {
                    o.expanded.insert(k);
                }
                (go, relist) = (None, true);
            }
            Some(Hot::More) if o.q.is_empty() => {
                o.tree = !o.tree;
                (go, refilter) = (None, true); // `filter` picks the rows' size
                if g.kind.cards() {
                    (o.hot, o.picked) = (None, false);
                }
            }
            Some(Hot::Clear) => {
                o.q.clear();
                (go, refilter) = (None, true);
            }
            Some(Hot::Arrow) => (go, o.sub) = (None, !o.sub),
            // The board's month; the side panel's letter: its heading on top (or as far as it goes).
            Some(Hot::Month(d)) => {
                o.month += d;
                o.calendar();
                go = None;
            }
            Some(Hot::Letter(k)) => {
                o.top = o.letters[k].1.min(o.total().saturating_sub(g.rows));
                (go, moved) = (None, true);
            }
            // Windows 8.1's round arrow: Start to Apps and back (back drops the search too); the
            // sort button: by name / most used.
            Some(Hot::Apps) => {
                if o.view == View::Apps {
                    o.view = View::Start;
                    o.q.clear();
                    o.ui.set_query("".into());
                } else {
                    o.view = View::Apps;
                }
                (go, refilter) = (None, true);
            }
            Some(Hot::Sort) => {
                self.by_use = !self.by_use;
                (go, refilter) = (None, true);
            }
            // The search button: the Apps view, where its box takes the typing.
            Some(Hot::Find) => {
                o.view = View::Apps;
                (go, refilter) = (None, true);
            }
            _ => {}
        }
        // A setting opens its own way (winsettings.rs); picked for this query, it goes first
        // for it next time, as an app does.
        let setting = match go {
            Some(Hot::Row(i)) if !o.listing() => match o.res.get(i) {
                Some(&Res::Page(p)) => self.sets.as_ref().and_then(|s| s.cat.list.get(p)).cloned(),
                _ => None,
            },
            _ => None,
        };
        if let Some(s) = setting.as_ref().filter(|_| !o.q.trim().is_empty()) {
            self.picks.record(&o.q, &set_key(&s.name));
            startdata::save_search_picks(self.picks.clone());
        }
        let (launch, power) = match go {
            Some(Hot::Row(i)) if o.listing() => (Some(o.lines[i].key.clone()), None),
            Some(Hot::Row(i)) => match o.res.get(i) {
                Some(&Res::App(a)) => {
                    // Remembered for this query's ranking next time.
                    if !o.q.trim().is_empty() {
                        self.picks.record(&o.q, &self.apps[a].1);
                        startdata::save_search_picks(self.picks.clone());
                    }
                    (Some(self.apps[a].1.clone()), None)
                }
                Some(&Res::Page(_)) => (None, None), // `setting`
                Some(&Res::File(f)) => (Some(o.files[f].0.clone()), None),
                _ => (Some(more_url(&self.search, &o.q)), None),
            },
            Some(Hot::More) => (Some(more_url(&self.search, &o.q)), None), // See more results
            Some(Hot::Place(j)) => (Some(PLACES[j].3.to_string()), None),
            Some(Hot::User) => (Some("ms-settings:yourinfo".to_string()), None),
            Some(Hot::Power(k)) => (None, Some(POWER[k].3)),
            Some(Hot::Tile(i)) => (o.tiles.get(i).map(|t| t.key.clone()), None),
            Some(Hot::Rail(k)) => (Some(launchers(g.kind)[k].3.to_string()), None),
            Some(Hot::Sub(k)) if g.kind != Kind::Classic => (None, Some(flyout(g.kind)[k].3)),
            Some(Hot::Sub(k)) => (None, Some(SUB[k].2)),
            _ => (None, None),
        };
        // Shift + Enter on an app: as administrator, as in Windows' Start (Ctrl + Shift + Enter too).
        let admin = matches!(m, Msg::Key(k) if k == VK_RETURN.0 as u32) && matches!(go, Some(Hot::Row(_) | Hot::Tile(_))) && unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
        if close || launch.is_some() || power.is_some() || setting.is_some() {
            self.close();
            if let Some(a) = launch {
                if admin { core::launch_as_admin(a) } else { core::launch(a) }
            }
            if let Some(s) = setting {
                winsettings::open(&s.open);
            }
            match power {
                // What Windows' "Switch user" runs (disconnects to the sign-in screen). Home
                // editions don't have it: the lock screen, where another user signs in.
                Some("switch") => {
                    let exe = format!(r"{}\System32\tsdiscon.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
                    if std::path::Path::new(&exe).exists() { core::launch(exe) } else { core::power("lock") }
                }
                Some("hibernate") => startdata::hibernate(),
                Some(p) => core::power(p),
                None => {}
            }
        } else if refilter {
            self.filter(apps);
        } else if relist {
            self.relist();
            self.rows(apps);
        } else if moved {
            self.rows(apps);
        } else {
            o.sync(apps);
        }
        ctx
    }
}
