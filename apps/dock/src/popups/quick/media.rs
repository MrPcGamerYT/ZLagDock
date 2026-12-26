//! "Now playing" in the quick editor (ui/quick/media.slint): its options into `MediaData`, old
//! saves brought up to date (`migrate`), and what is its own: the cover's automatic
//! corner radius (`coverRadius` null). The rest goes through the editor's generic setters, checked
//! against its options.json (widgets/media/opts.rs). Which rows are greyed out, and why, is worked
//! out in the page itself (ui/quick/media.slint).
use super::Port;
use super::kit::parse_hex;
use crate::ui::{MediaData, MediaViz, QuickSheet};
use crate::widgets::schema::Opts;
use serde_json::{Map, Value, json};
use slint::Color;
use std::any::Any;

pub(super) const PORT: Port = Port {
    kind: "media",
    schema: crate::widgets::schemas::media,
    migrate,
    state: super::stateless,
    fill,
    act,
    tick: super::idle,
    pop_empty,
    pop_opts: true,
};

/// The radius "Automatic" turned off starts from.
const RADIUS: f64 = 30.0;

/// One visualizer: the card's `viz` or the panel's `hover.viz` (which has no `width`: 0).
fn viz(z: &Opts) -> MediaViz {
    MediaViz {
        on: z.flag("on"),
        place: z.pick("place") as i32,
        style: z.pick("style") as i32,
        color: z.pick("color") as i32,
        custom: parse_hex(z.str("custom")).unwrap_or(Color::from_rgb_u8(0xff, 0x5f, 0xa2)),
        bands: z.num("bands"),
        gain: z.num("gain"),
        smooth: z.num("smooth"),
        fps: z.num("fps"),
        width: z.num("width"),
        height: z.num("height"),
        opacity: z.num("opacity"),
    }
}

fn fill(ui: &QuickSheet, o: &Opts, raw: &Value, _es: bool, _st: &mut dyn Any) {
    let b = o.obj("buttons");
    let h = o.obj("hover");
    let hb = h.obj("buttons");
    // null (or anything but a number): automatic.
    let radius = o.value("coverRadius").as_f64();
    ui.set_media(MediaData {
        format: o.pick("format") as i32,
        progress: o.flag("progress"),
        idle: o.pick("idle") as i32,
        show_title: o.flag("showTitle"),
        show_artist: o.flag("showArtist"),
        show_app: o.flag("showApp"),
        max_width: o.num("maxWidth"),
        overflow: o.pick("textOverflow") as i32,
        show_cover: o.flag("showCover"),
        radius_auto: radius.is_none(),
        radius: radius.unwrap_or(RADIUS) as f32,
        buttons: b.flag("on"),
        prev: b.flag("prev"),
        play: b.flag("play"),
        next: b.flag("next"),
        viz: viz(&o.obj("viz")),
        click: o.pick("click") as i32,
        pop_click: raw.get("popClick").and_then(Value::as_bool) == Some(true),
        layout: h.pick("layout") as i32,
        width: h.num("width"),
        cover: h.flag("cover"),
        cover_size: h.num("coverSize"),
        cover_radius: h.num("coverRadius"),
        detach: h.flag("detach"),
        title: h.flag("title"),
        title_lines: h.num("titleLines"),
        artist: h.flag("artist"),
        album: h.flag("album"),
        app: h.flag("app"),
        pop_progress: h.flag("progress"),
        time: h.flag("time"),
        pop_prev: hb.flag("prev"),
        pop_play: hb.flag("play"),
        pop_next: hb.flag("next"),
        btn_size: h.num("btnSize"),
        lyrics: h.flag("lyrics"),
        lyrics_height: h.num("lyricsHeight"),
        lyrics_size: h.num("lyricsSize"),
        lyrics_glow: h.num("lyricsGlow"),
        lyrics_jump: h.num("lyricsJump"),
        lyrics_offset: h.num("lyricsOffset"),
        backdrop: h.flag("backdrop"),
        backdrop_opacity: h.num("backdropOpacity"),
        pop_viz: viz(&h.obj("viz")),
    });
}

/// `Quick.act` (media.slint): "radius" with `i` 1: the cover's corners automatic (null), 0: a
/// radius of its own, from [`RADIUS`].
fn act(opts: &mut Value, _o: &Opts, name: &str, i: i32, _v: i32, _text: &str, _st: &mut dyn Any) -> Option<bool> {
    match name {
        "radius" => {
            super::set_path(opts, "coverRadius", if i == 1 { Value::Null } else { json!(RADIUS) });
            Some(true)
        }
        _ => None,
    }
}

/// Old saves: the "controls" format's buttons, the first "waves" format, the panel's
/// waves when it shared the card's (`viz.popover`), the "none" place. A format that isn't one any
/// more is written as the schema reads it (compact), so a second pass changes nothing.
fn migrate(v: &mut Value) {
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    let Some(o) = v.as_object_mut() else { return };
    let format = o.get("format").and_then(Value::as_str).map(str::to_owned);
    // Old saves: the card's buttons were only the "controls" format's ("controls" is compact now).
    if format.as_deref() == Some("controls") && !o.get("buttons").and_then(|b| b.get("on")).is_some_and(Value::is_boolean) {
        let mut b = o.get("buttons").and_then(Value::as_object).cloned().unwrap_or_default();
        b.insert("on".into(), Value::Bool(true));
        o.insert("buttons".into(), Value::Object(b));
    }
    // The first visualizer was a "waves" format with only a style switch.
    if format.as_deref() == Some("waves") {
        let mut z = o.get("viz").and_then(Value::as_object).cloned().unwrap_or_default();
        z.insert("place".into(), json!("replace"));
        z.insert("style".into(), o.get("waveStyle").cloned().unwrap_or(Value::Null));
        o.insert("viz".into(), Value::Object(z));
    }
    if format.is_some_and(|f| f != "compact" && f != "cover") {
        o.insert("format".into(), json!("compact"));
    }
    // The hover used to share the card's waves (and `viz.popover`): its own copy starts from them.
    if !o.get("hover").and_then(Value::as_object).is_some_and(|h| h.contains_key("viz")) {
        let read = crate::widgets::schemas::media().read(&Value::Object(o.clone()));
        let z = read.obj("viz");
        let popover = o.get("viz").and_then(|z| z.get("popover")).and_then(Value::as_bool).unwrap_or(true);
        let mut hv = Map::new();
        hv.insert("on".into(), Value::Bool(z.flag("on") && popover));
        for k in ["style", "color", "custom", "bands", "gain", "smooth", "fps"] {
            hv.insert(k.into(), z.value(k).clone());
        }
        let mut hover = o.get("hover").and_then(Value::as_object).cloned().unwrap_or_default();
        hover.insert("viz".into(), Value::Object(hv));
        o.insert("hover".into(), Value::Object(hover));
    }
    if let Some(z) = o.get_mut("viz").and_then(Value::as_object_mut) {
        // "Hidden" was a place too: the switch does it.
        if z.get("place").and_then(Value::as_str) == Some("none") {
            z.insert("on".into(), Value::Bool(false));
            z.insert("place".into(), json!("beside"));
        }
        z.remove("popover");
    }
    o.remove("waveStyle");
}

/// Every part of the panel is off (widgets/media/opts.rs `Hover::empty`): it won't show. Read
/// after `migrate`, which gives the panel its own `viz`.
fn pop_empty(o: &Opts) -> bool {
    let h = o.obj("hover");
    let b = h.obj("buttons");
    let parts = ["cover", "title", "artist", "album", "app", "progress", "time", "lyrics", "detach"];
    !parts.iter().any(|k| h.flag(k)) && !["prev", "play", "next"].iter().any(|k| b.flag(k)) && !h.obj("viz").flag("on")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrated(mut v: Value) -> Value {
        migrate(&mut v);
        let once = v.clone();
        migrate(&mut v);
        assert_eq!(v, once, "a second pass changes nothing");
        v
    }

    #[test]
    fn old_formats() {
        let v = migrated(json!({"format": "controls", "buttons": {"prev": false}}));
        assert_eq!((v["format"].as_str(), &v["buttons"]), (Some("compact"), &json!({"prev": false, "on": true})));
        // Its buttons' switch, if saved, stays as it was.
        assert_eq!(migrated(json!({"format": "controls", "buttons": {"on": false}}))["buttons"]["on"], json!(false));
        let v = migrated(json!({"format": "waves", "waveStyle": "bars", "viz": {"bands": 40}}));
        assert_eq!((v["format"].as_str(), v["viz"]["place"].as_str(), v["viz"]["style"].as_str(), v["viz"]["bands"].as_f64()), (Some("compact"), Some("replace"), Some("bars"), Some(40.0)));
        assert!(v.get("waveStyle").is_none());
    }

    #[test]
    fn the_panel_gets_its_own_waves() {
        let v = migrated(json!({"viz": {"on": true, "popover": false, "style": "dots", "gain": 1.5}}));
        let hv = &v["hover"]["viz"];
        assert_eq!((hv["on"].as_bool(), hv["style"].as_str(), hv["gain"].as_f64(), hv["color"].as_str()), (Some(false), Some("dots"), Some(1.5), Some("accent")));
        assert!(v["viz"].get("popover").is_none() && hv.get("place").is_none());
        // Saved already: left alone.
        let v = migrated(json!({"hover": {"viz": {"style": "line"}, "width": 300}}));
        assert_eq!(v["hover"], json!({"viz": {"style": "line"}, "width": 300}));
    }

    #[test]
    fn the_none_place_is_the_switch() {
        let v = migrated(json!({"viz": {"place": "none"}}));
        assert_eq!((v["viz"]["on"].as_bool(), v["viz"]["place"].as_str()), (Some(false), Some("beside")));
        // As the old Settings did, the panel's copy was taken before: on, as the card's switch was.
        assert_eq!(v["hover"]["viz"]["on"], json!(true));
    }

    #[test]
    fn empty_panel() {
        let read = |v: Value| crate::widgets::schemas::media().read(&migrated(v));
        assert!(!pop_empty(&read(json!(null))));
        let off = json!({"hover": {"cover": false, "title": false, "artist": false, "album": false, "app": false, "progress": false, "time": false,
            "buttons": {"prev": false, "play": false, "next": false}, "lyrics": false, "detach": false, "viz": {"on": false}}});
        assert!(pop_empty(&read(off.clone())));
        // The panel's waves follow the card's when it has none of its own.
        let mut waves = off;
        waves["hover"].as_object_mut().unwrap().remove("viz");
        assert!(!pop_empty(&read(waves)));
    }

    #[test]
    fn nothing_saved_is_the_defaults() {
        let v = migrated(json!(null));
        let o = crate::widgets::schemas::media().read(&v);
        assert!(o.value("coverRadius").is_null() && o.obj("hover").obj("viz").flag("on"));
    }
}
