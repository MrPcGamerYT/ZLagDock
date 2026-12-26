//! Appearance's own (ui/settings/look.slint): picking a style copies its
//! glass (zlagdock-core's `Glass::preset`), which "Adjust this style" then tunes
//! key by key. The rest of the page is bound to the settings by key (Cfg).
use super::cfg::Store;
use crate::ui::{LookOpts, SettingsUi};
use zlagdock_core::settings::{Glass, Settings};
use slint::ComponentHandle;

pub fn bind(ui: &SettingsUi, store: &Store) {
    let st = store.clone();
    ui.global::<LookOpts>().on_style(move |name| st.replace(with_style(st.current(), &name)));
}

/// `s` in style `name`, with its glass.
fn with_style(mut s: Settings, name: &str) -> Settings {
    s.style = name.to_owned();
    s.glass = Glass::preset(name);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_brings_its_glass() {
        let mut s = zlagdock_core::settings::parse(None);
        s.style = "custom".into();
        s.glass.blur = 0.3;
        let t = with_style(s, "midnight");
        assert_eq!((t.style.as_str(), t.glass), ("midnight", Glass::preset("midnight")));
    }
}
