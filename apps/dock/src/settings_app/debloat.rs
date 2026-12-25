//! Optimizer's own (ui/settings/debloat.slint): its
//! figures, what each optimization's part of Windows takes now (zlagdock-core's `debloat::usage`,
//! ~1 ms), read when the page asks: as it opens and every 3 s while it shows, never otherwise. The
//! switches are bound to the settings by key (Cfg); the dock applies them.
use crate::ui::{Debloat, DebloatUse, SettingsUi};
use zlagdock_core::shell::debloat::{self, Use};
use slint::{ComponentHandle, ModelRc, VecModel};

pub fn bind(ui: &SettingsUi) {
    let weak = ui.as_weak();
    ui.global::<Debloat>().on_read(move || {
        let Some(ui) = weak.upgrade() else { return };
        let rows: Vec<DebloatUse> = debloat::usage().iter().map(row).collect();
        ui.global::<Debloat>().set_usage(ModelRc::new(VecModel::from(rows)));
    });
}

/// One optimization's figures as the page reads them.
fn row(u: &Use) -> DebloatUse {
    DebloatUse { running: u.running, rested: u.rested, before: u.before.min(i32::MAX as u32) as i32, ram: u.ram.min(i32::MAX as u32) as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_as_read() {
        let r = row(&Use { running: true, rested: true, before: 420, ram: 35 });
        assert!(r.running && r.rested && (r.before, r.ram) == (420, 35));
        assert_eq!(row(&Use::default()).before, 0);
    }
}
