//! An open Start's own state: what is marked and hovered, its scroll, and `sync` onto start.slint.
use super::*;

impl Open {
    /// The hit-test tiles from the drawn rows: a fading-out one takes no clicks.
    pub(super) fn retile(&mut self) {
        self.tiles = self.tile_keys.iter().enumerate().map(|(i, k)| {
            let r = self.tile_model.row_data(i).unwrap();
            Tile { x: r.x, y: r.y, w: if r.gone { 0.0 } else { r.w }, h: r.h, key: k.clone(), name: r.label.to_string() }
        }).collect();
    }

    /// Rows that finished fading out (`keep`) leave the models.
    pub(super) fn drop_gone(&mut self) {
        for (m, keys) in [(&self.tile_model, &mut self.tile_keys), (&self.head_model, &mut self.head_keys)] {
            for i in (0..keys.len()).rev() {
                if m.row_data(i).is_some_and(|r| r.gone) && !self.reveal.contains(&keys[i]) {
                    m.remove(i);
                    keys.remove(i);
                }
            }
        }
        self.retile();
    }

    /// The list marks the cell Enter opens: classic's and the full one's always; the others'
    /// while searching (the first result, as Windows' Start marks its best match: unmarked, the
    /// first arrow down went to the second), their own lists once the pointer or the keys
    /// picked a cell.
    pub(super) fn marked(&self) -> bool {
        self.picked || matches!(self.g.kind, Kind::Classic | Kind::Full) || !self.q.is_empty()
    }

    /// Nothing typed: the list is `lines`, not search results (the full one, Windows 8.1's, the
    /// search box and the board: always those, every app then).
    pub(super) fn listing(&self) -> bool {
        // (The blocks one has it at home, in its block.)
        let block = self.g.kind == Kind::Bento && self.home() && self.g.rows > 0;
        block || matches!(self.g.kind, Kind::Classic | Kind::Tiles | Kind::Grid | Kind::Side) && self.q.is_empty()
    }

    /// Nothing of the menu itself is on the move: what's drawn is a panel's own animation.
    pub(super) fn idle(&self) -> bool {
        self.bento.edit.is_none() && self.bento.moved.is_some_and(|t| t.elapsed() > Duration::from_millis(400)) && self.pos == (self.top / self.g.cols) as f32
    }

    /// Search box, board, side panel, blocks: their pins show (nothing typed, not in "All apps").
    pub(super) fn home(&self) -> bool {
        self.g.kind.cards() && self.q.is_empty() && !self.tree
    }

    /// What the keys walk there: the tiles, then the buttons.
    pub(super) fn stops(&self) -> Vec<(Hot, [f32; 4])> {
        let tiles = self.tiles.iter().enumerate().filter(|(_, t)| t.w > 0.0).map(|(i, t)| (Hot::Tile(i), [t.x, t.y, t.w, t.h]));
        tiles.chain(self.cells.controls.iter().copied()).collect()
    }

    /// An arrow key there: to the nearest tile or button that way; the side panel's list is under
    /// the last of its tiles.
    pub(super) fn walk(&mut self, k: VIRTUAL_KEY) {
        let from = self.hot.filter(|h| !matches!(h, Hot::Row(_) | Hot::Letter(_)));
        let to = step(&self.stops(), from, k);
        let list = self.g.kind == Kind::Side && self.total() > 0;
        if list && k == VK_DOWN && (to.is_none() || (from.is_none() && self.tiles.is_empty())) {
            (self.hot, self.picked) = (None, true);
            self.sel = self.top;
            self.skip_heads(true);
        } else if to.is_some() {
            self.hot = to;
        }
    }

    /// The board's month (`month` from this one): its title, the weekdays, six weeks.
    pub(super) fn calendar(&self) {
        if self.g.kind != Kind::Board {
            return;
        }
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let (month, _, cells) = clock::weeks(&self.lang, &t, self.month);
        self.ui.set_days(ModelRc::new(VecModel::from(cells)));
        self.ui.set_day_heads(ModelRc::new(VecModel::from(month.heads.iter().map(SharedString::from).collect::<Vec<_>>())));
        self.ui.set_month_title(month.title.into());
    }

    /// The board's clock (start.slint wakes the loop every second for it).
    pub(super) fn time(&self) {
        if self.g.kind != Kind::Board {
            return;
        }
        let now = clock::stamp(&self.lang, &unsafe { windows::Win32::System::SystemInformation::GetLocalTime() });
        if self.ui.get_clock() != now {
            self.ui.set_clock(now.into());
            self.ui.set_date(clock::today(&self.lang).0.into());
            self.calendar(); // past midnight, another day is today
        }
    }

    /// Headings (Windows 10's letters, the search's groups) aren't stops: from `sel`, on in that
    /// direction (back at an end).
    pub(super) fn skip_heads(&mut self, mut down: bool) {
        let mut i = self.sel;
        while self.is_head(i) {
            if down {
                i += 1;
            } else if i > 0 {
                i -= 1;
            } else {
                (down, i) = (true, 1);
            }
        }
        self.sel = i.min(self.total().saturating_sub(1));
    }

    pub(super) fn is_head(&self, i: usize) -> bool {
        if self.listing() { self.lines.get(i).is_some_and(|l| l.head) } else { matches!(self.res.get(i), Some(Res::Head(_))) }
    }

    /// Searching: 1 when the results start with a group's heading (the first stop is under it).
    pub(super) fn head(&self) -> usize {
        (!self.listing() && self.is_head(0)) as usize
    }

    /// List cells: `lines` while not searching, else the results (`res`).
    pub(super) fn total(&self) -> usize {
        if self.listing() { self.lines.len() } else if self.home() { 0 } else { self.res.len() }
    }

    /// Classic: 16 px rows in All Programs and search results (Windows 7's), 32 px ones at home.
    pub(super) fn regeo(&mut self) {
        if self.g.kind != Kind::Classic {
            return;
        }
        let g = if self.tree || !self.q.is_empty() { Geo::TREE } else { Geo::CLASSIC };
        self.g = Geo { shut_w: self.g.shut_w, pad: self.g.pad, pad_y: self.g.pad_y, ..g };
        self.ui.set_cell_h(self.g.cell_h);
        self.ui.set_icon_size(self.g.icon);
    }

    /// Window point (x, y) (physical px) in box coordinates.
    pub(super) fn at(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale - self.g.pad, y as f32 / self.scale - self.g.pad_y)
    }

    /// Box point (x, y) is on the menu: on its box, or on the rim around it when it poured out.
    pub(super) fn on_box(&self, x: f32, y: f32) -> bool {
        let rim = if self.pour.is_some() { crate::widgets::grow::RIM } else { 0.0 };
        x >= -rim && x < self.g.w + rim && y >= -rim && y < self.g.h + rim
    }

    /// What's under window point (x, y) (physical px), list cells as absolute indexes.
    pub(super) fn hot_at(&self, x: i32, y: i32) -> Option<Hot> {
        let (x, y) = self.at(x, y);
        if self.g.kind == Kind::Win8 {
            return self.w8_hot(x, y);
        }
        let sub = if self.g.kind != Kind::Classic { self.g.tsub_hit(x, y) } else { self.g.sub_hit(x, y, self.nsub) };
        if let Some(k) = sub.filter(|_| self.sub) {
            return Some(Hot::Sub(k));
        }
        let inside = |r: &[f32; 4]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
        if let Some(c) = self.cells.controls.iter().find(|c| inside(&c.1)) {
            return Some(c.0);
        }
        if self.bento.edit.is_some() {
            return None;
        }
        if let Some([lx, ly, h]) = self.g.rail(self.letters.len()).filter(|_| self.home()) {
            let k = ((y - ly) / h).floor();
            if x >= lx && x < lx + D_RAIL && k >= 0.0 && (k as usize) < self.letters.len() {
                return Some(Hot::Letter(k as usize));
            }
        }
        // Windows 10's tiles and those of cards hide while typing; the grid's pins stay.
        if self.home() || self.g.kind == Kind::Grid || (self.g.kind == Kind::Tiles && self.q.is_empty()) {
            if let Some(i) = self.tiles.iter().position(|t| x >= t.x && x < t.x + t.w && y >= t.y && y < t.y + t.h) {
                return Some(Hot::Tile(i));
            }
        }
        match self.g.hit(x, y)? {
            Hot::Row(r) => {
                // The row under the pointer where the list is drawn (it may be gliding).
                let i = ((y - self.g.list_y) / self.g.cell_h + self.pos).floor() as usize * self.g.cols + r % self.g.cols;
                (i < self.total() && i >= self.head() && !self.is_head(i)).then_some(Hot::Row(i))
            }
            Hot::Clear => (!self.q.is_empty()).then_some(Hot::Clear),
            h => Some(h),
        }
    }

    /// Windows 8.1: what's under box point (x, y): a control, an app (Apps view, scrolled `sx`),
    /// a tile (Start screen; the tiles are in content coordinates).
    pub(super) fn w8_hot(&self, x: f32, y: f32) -> Option<Hot> {
        if let Some(k) = self.g.tsub_hit(x, y).filter(|_| self.sub) {
            return Some(Hot::Sub(k));
        }
        let in_apps = self.view == View::Apps;
        if let Some(h) = self.g.w8_ctl(in_apps, self.sortable, x, y) {
            return Some(h);
        }
        if in_apps {
            return self.g.w8_app_at(self.sx, x, y).filter(|&i| i < self.total()).map(Hot::Row);
        }
        let cx = x + self.sx;
        self.tiles.iter().position(|t| cx >= t.x && cx < t.x + t.w && y >= t.y && y < t.y + t.h).map(Hot::Tile)
    }

    /// Windows 8.1 Update: the pointer at the bar's edge of the screen (window px `wx`, `wy`,
    /// physical) brings the bar up over Start; leaving the bar's band (into the screen) puts Start
    /// back over it. Some(true) / Some(false) when that changes (app.rs raises the docks on true).
    pub(super) fn edge(&mut self, wx: i32, wy: i32) -> Option<bool> {
        let (w, h) = (self.g.w * self.scale, self.g.h * self.scale);
        let (sx, sy) = (self.layer.pos.x + wx, self.layer.pos.y + wy);
        let (at_edge, off_bar) = match self.edge {
            Position::Bottom => (wy as f32 >= h - 2.0, sy < self.bar.top),
            Position::Top => (wy <= 1, sy >= self.bar.bottom),
            Position::Left => (wx <= 1, sx >= self.bar.right),
            Position::Right => (wx as f32 >= w - 2.0, sx < self.bar.left),
        };
        if !self.peek && at_edge {
            self.peek = true;
            return Some(true);
        }
        if self.peek && off_bar {
            self.peek = false;
            self.layer.raise();
            return Some(false);
        }
        None
    }

    /// Windows 8.1's Apps view: scroll just enough to bring the picked app's column into view.
    pub(super) fn reveal_app(&mut self) {
        let pitch = W8_APP_W + W8_APP_GAP;
        let x0 = (self.sel / self.g.rows) as f32 * pitch; // from the first column's left edge
        let shown = self.g.w - 2.0 * W8_LEFT;
        if x0 < self.sx_to {
            self.sx_to = x0;
        } else if x0 + W8_APP_W > self.sx_to + shown {
            self.sx_to = x0 + W8_APP_W - shown;
        }
        self.sx_to = self.sx_to.clamp(0.0, self.max_sx);
    }

    pub(super) fn sync(&self, apps: &mut Apps) {
        let n = |v: Option<usize>| v.map_or(-1, |v| v as i32);
        // Classic: the right column (pointer or keyboard) takes the selection off the list.
        let col = matches!(self.hot, Some(Hot::Place(_) | Hot::Power(_) | Hot::Arrow | Hot::More)) && self.g.kind == Kind::Classic;
        let lit = self.sel.checked_sub(self.first).filter(|&r| r < self.g.cols * (self.g.rows + 1) && self.sel < self.total() && !col && self.marked());
        self.ui.set_tile_lit(n(match self.hot {
            Some(Hot::Tile(i)) => Some(i),
            _ => None,
        }));
        self.ui.set_lit(n(lit));
        self.bento_lit();
        let place = match self.hot {
            Some(Hot::Place(j) | Hot::Rail(j)) => Some(j),
            _ => None,
        };
        self.ui.set_month_lit(match self.hot {
            Some(Hot::Month(d)) => d,
            _ => 0,
        });
        self.ui.set_letter_lit(n(match self.hot {
            Some(Hot::Letter(k)) => Some(k),
            _ => None,
        }));
        self.ui.set_place_lit(n(place));
        // A hovered place shows its own (shell) icon in the picture's frame, like Windows 7; its
        // glyph until that arrives or if it has none (ms-settings:). The user's name: the picture.
        // ponytail: resampled at each pointer move over a place (48 px: cheap); cache if it shows.
        let place = place.filter(|&j| j > 0 && self.g.kind == Kind::Classic);
        // shell: only: an ms-settings: URL would get its protocol handler's icon.
        let img = place.filter(|&j| PLACES[j].3.starts_with("shell:")).map_or_else(Image::default, |j| resample::square(&apps.icon(PLACES[j].3), (48.0 * self.scale).round() as u32));
        self.ui.set_pic_glyph(place.filter(|_| img.size().width == 0).map_or("", |j| PLACES[j].2).into());
        self.ui.set_pic_icon(img);
        self.ui.set_clear(!self.q.is_empty());
        self.ui.set_clear_lit(self.hot == Some(Hot::Clear));
        self.ui.set_user_lit(self.hot == Some(Hot::User));
        self.ui.set_more_lit(self.hot == Some(Hot::More));
        self.ui.set_shut_lit(match self.hot {
            Some(Hot::Power(_)) => 1,
            Some(Hot::Arrow) => 2,
            _ => 0,
        });
        self.ui.set_sub_open(self.sub);
        self.ui.set_sub_lit(n(match self.hot {
            Some(Hot::Sub(k)) => Some(k),
            _ => None,
        }));
        let pw = match self.hot {
            Some(Hot::Power(k)) => Some(k),
            _ => None,
        };
        self.ui.set_power_lit(n(pw));
        self.ui.set_power_label(pw.map_or("", |k| if self.es { POWER[k].1 } else { POWER[k].0 }).into());
        // Windows 8.1: the arrow and the sort button light up; the picked app (Apps view) is lit
        // once the pointer or the keys reached it, and the first one found while searching.
        if self.g.kind == Kind::Win8 {
            self.ui.set_arrow_lit(self.hot == Some(Hot::Apps));
            self.ui.set_more_lit(self.hot == Some(Hot::Sort));
            // Power (lit while its menu is open too) and search.
            self.ui.set_shut_lit(match self.hot {
                Some(Hot::Arrow) => 1,
                Some(Hot::Find) => 2,
                _ if self.sub => 1,
                _ => 0,
            });
            let lit = (self.view == View::Apps && self.marked() && self.sel < self.total()).then(|| self.sel.checked_sub(self.first)).flatten();
            self.ui.set_lit(n(lit));
        }
    }
}
