//! The hidden icons' panel: opening, filling, placing and closing it.
use super::*;

/// Where the panel goes, as the other popups have it.
fn at(c: &TrayCtx) -> menu::At {
    menu::At { dock: String::new(), mon: c.mon, scale: c.scale, hz: 60, up: c.edge == Position::Bottom, edge: c.edge }
}

impl Tray {
    /// Panel order: unpinned icons by `order`, new ones after.
    pub(super) fn panel_ids(&self) -> Vec<String> {
        let mut v: Vec<(usize, &str)> = self
            .items
            .iter()
            .filter(|i| !self.pins.contains(&i.id))
            .enumerate()
            .map(|(n, i)| (self.order.iter().position(|o| *o == i.id).unwrap_or(self.order.len() + n), i.id.as_str()))
            .collect();
        v.sort();
        v.into_iter().map(|(_, id)| id.to_owned()).collect()
    }

    pub(super) fn open(&mut self, ctx: TrayCtx) {
        let Some(s) = self.row.iter().find(|s| s.m == self.pinned.len()) else { return };
        let right = ctx.at(s.x + s.a); // its far end along the bar (its bottom down a vertical one)
        let (ui, win) = platform::create(|| TrayPanel::new().unwrap());
        crate::ui::panel(&ui);
        ui.show().unwrap();
        let model = Rc::new(VecModel::default());
        ui.set_icons(model.clone().into());
        ui.set_tip(String::new().into());
        ui.set_win7(self.look.win7);
        ui.set_win10(self.look.win10);
        ui.set_win8(self.look.win8);
        ui.set_tint(self.tint);
        ui.set_link(self.link.into());
        ui.set_cols(self.look.cols as i32);
        ui.set_glyph(self.look.panel_icon);
        ui.set_shape(shape(&self.shape));
        ui.set_cell(self.look.cell);
        ui.set_pad(self.look.pad);
        #[cfg(not(test))]
        let layer = Layered::new(win);
        #[cfg(test)]
        let layer = Layered::headless(win);
        // In Islands Z LAG Dock's own look pours out of the island the arrow is in; one still on its
        // way back turns round from there.
        let list = self.panel_ids();
        let (w, h) = self.look.panel(list.len());
        let own = !(self.look.win7 || self.look.win10 || self.look.win8 || self.flat);
        let from = self.from.take().filter(|(_, o)| own && pour::room(o, &at(&ctx)).is_some_and(|r| w <= r.0 && h <= r.1));
        let old = self.closing.take();
        let mut pour = None;
        if let Some((_, o)) = &from {
            pour = old.and_then(|(p, _)| p.pour).filter(|q| q.dock == o.dock);
            if let Some(q) = &mut pour {
                q.g.head(1.0);
            }
        }
        self.panel = Some(Panel { ui, layer, model, list, ctx, right, rect: RECT::default(), hot: None, fresh: true, from, pour });
        self.place_panel();
        self.fill_panel();
        if let Some(p) = &self.panel {
            match &p.pour {
                Some(q) => p.layer.show_under(q.dock), // the bar's icons go over the neck
                None => p.layer.show(true),
            }
        }
        hook(true);
        self.sync_slots();
    }

    pub fn is_open(&self) -> bool {
        self.panel.is_some()
    }

    /// Also when the docks are rebuilt (monitors changed): the panel's anchor is gone.
    pub fn close(&mut self) {
        self.tip = None;
        if let Some(mut p) = self.panel.take() {
            p.ui.set_open(false); // fades out, then `frame` drops it
            if let Some(q) = &mut p.pour {
                q.g.head(0.0);
                p.layer.click_through();
            }
            self.closing = Some((p, Instant::now()));
            self.unpop();
            hook(false);
            self.close_t.stop();
            self.click_t.stop();
            if self.press.as_ref().is_some_and(|p| p.src == Src::Panel) {
                self.press = None;
                self.drag = None;
            }
            self.sync_slots();
        }
    }

    pub(super) fn close_later(&mut self) {
        let f = self.flags.clone();
        self.close_t.start(TimerMode::SingleShot, Duration::from_millis(600), move || f.close.set(true));
    }

    /// The grace period ran out (or a menu closed): close unless the pointer is back, a drag is
    /// on, or an app's menu is still up (then the next foreground change asks again).
    pub(super) fn maybe_close(&mut self) {
        let Some(p) = &self.panel else { return };
        let mut at = POINT::default();
        unsafe { _ = GetCursorPos(&mut at) };
        if self.press.is_some() || p.has(at) || inside(&p.ctx.bar, at) || (self.menu.is_some() && core::menu_open()) {
            return;
        }
        self.close();
    }

    /// Icons changed under an open panel.
    pub(super) fn refresh_panel(&mut self) {
        let ids = self.panel_ids();
        let Some(p) = &mut self.panel else { return };
        if p.list != ids {
            p.list = ids;
        }
        self.place_panel();
        self.fill_panel();
    }

    pub(super) fn fill_panel(&self) {
        let Some(p) = &self.panel else { return };
        let dragged = self.drag.as_ref().map(|d| d.0.as_str());
        let rows: Vec<PanelIcon> = p
            .list
            .iter()
            .filter_map(|id| self.items.iter().find(|i| i.id == *id))
            // In a cell there is no room beside the icon: only a percentage on it shows (the tip has it).
            .map(|i| PanelIcon {
                img: i.img.clone(),
                aspect: i.aspect,
                ghost: dragged == Some(i.id.as_str()),
                label: if i.inside { i.label.as_str().into() } else { Default::default() },
                text_l: i.text_box.0,
                text_w: i.text_box.1,
            })
            .collect();
        p.model.set_vec(rows);
    }

    /// Size from the icon count; sits right-aligned above the chevron (below it on a top dock),
    /// kept inside the monitor.
    pub(super) fn place_panel(&mut self) {
        let Some(p) = &mut self.panel else { return };
        let (k, ctx) = (p.ctx.scale, p.ctx);
        let (w, h) = self.look.panel(p.list.len());
        if let Some((_, o)) = &p.from {
            let over = p.right - (self.look.chev_w / 2.0 * k).round() as i32;
            if let Some((pos, size, q)) = Pour::fit(p.pour.take(), o, &at(&ctx), (w, h), over) {
                let r = q.rect(pos, h, k);
                let rim = (RIM * k).round() as i32;
                p.rect = RECT { left: r.left + rim, top: r.top + rim, right: r.right - rim, bottom: r.bottom - rim };
                p.ui.set_box_x(q.panel[0] + RIM);
                p.ui.set_box_y(q.top(h));
                p.ui.set_box_w(w);
                p.ui.set_box_h(h);
                if p.fresh {
                    p.ui.set_poured(true);
                    p.layer.cast = Some(q.closed());
                }
                p.layer.place(pos, size, k);
                p.pour = Some(q);
                return;
            }
            // So many icons came that it has no room there: an ordinary panel.
            p.from = None;
            p.ui.set_poured(false);
            p.layer.cast = None;
            p.layer.raise();
        }
        let size = SIZE { cx: (w * k).round() as i32, cy: (h * k).round() as i32 };
        let edge = (8.0 * k) as i32; // the panel's right edge overhangs the chevron by 8 px
        // Windows 10's sits on the bar; Windows 8.1's flyouts stand ~8 px off it (measured on its
        // jump list and clock flyout; its hidden-icons window was never captured).
        let gap = if self.look.win10 { 0 } else if self.look.win8 { (8.0 * k).round() as i32 } else { (PANEL_GAP * k).round() as i32 };
        // Beside a vertical bar its bottom overhangs the chevron's the same way.
        let (x, y) = match ctx.edge {
            Position::Left | Position::Right => (
                if ctx.edge == Position::Left { ctx.bar.right + gap } else { ctx.bar.left - size.cx - gap },
                (p.right + edge - size.cy).clamp(ctx.mon.top + edge, (ctx.mon.bottom - size.cy - edge).max(ctx.mon.top)),
            ),
            _ => (
                (p.right + edge - size.cx).clamp(ctx.mon.left + edge, (ctx.mon.right - size.cx - edge).max(ctx.mon.left)),
                if ctx.edge == Position::Top { ctx.bar.bottom + gap } else { ctx.bar.top - size.cy - gap },
            ),
        };
        p.layer.place(POINT { x, y }, size, k);
        p.rect = RECT { left: x, top: y, right: x + size.cx, bottom: y + size.cy };
    }
}
