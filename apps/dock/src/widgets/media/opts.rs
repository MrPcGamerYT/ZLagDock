//! The media widget's options, from options.json (widgets/options/media.json) plus the old shapes.
use crate::widgets::schema::{self, Schema};
use serde_json::Value;
use std::sync::LazyLock;

/// This type's options (Settings reads the same file).
static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("../options/media.json")));

/// This type's options.json (media/mod.rs `schema`).
pub(super) fn options() -> &'static Schema {
    &OPTS
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Format {
    Cover,
    Compact,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Place {
    Beside,
    Below,
    Replace,
    Behind,
    None,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Style {
    Bars,
    Classic,
    Wave,
    Line,
    Dots,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Col {
    Accent,
    Cover,
    Text,
    Rainbow,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Click {
    None,
    PlayPause,
    Next,
    Previous,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum HPlace {
    Middle,
    Bottom,
    Behind,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Layout {
    Row,
    Stack,
}

/// One visualizer's settings: the card's (`viz`) or the hover card's (`hover.viz`). `place` and
/// `width` are the card's only; `height` is % of the bar in the card and px in the hover card.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Viz {
    pub(super) on: bool,
    pub(super) place: Place,
    pub(super) style: Style,
    pub(super) color: Col,
    pub(super) custom: [u8; 3],
    pub(super) bands: usize,
    pub(super) gain: f32,
    pub(super) smooth: f32,
    pub(super) fps: u32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) opacity: f32,
}

impl Viz {
    pub(super) fn card() -> Viz {
        Viz { on: true, place: Place::Beside, style: Style::Wave, color: Col::Accent, custom: [0xff, 0x5f, 0xa2], bands: 24, gain: 1.0, smooth: 0.5, fps: 30, width: 90.0, height: 70.0, opacity: 100.0 }
    }

    pub(super) fn hover() -> Viz {
        Viz { height: 28.0, opacity: 85.0, ..Viz::card() }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Hover {
    pub(super) layout: Layout,
    pub(super) width: f32,
    pub(super) cover: bool,
    pub(super) cover_size: f32,
    pub(super) cover_radius: f32,
    pub(super) title: bool,
    pub(super) title_lines: usize,
    pub(super) artist: bool,
    pub(super) album: bool,
    pub(super) app: bool,
    pub(super) progress: bool,
    pub(super) time: bool,
    pub(super) buttons: [bool; 3],
    pub(super) btn_size: f32,
    pub(super) backdrop: bool,
    pub(super) backdrop_op: f32,
    pub(super) viz_place: HPlace,
    pub(super) viz: Viz,
    /// The lyrics button (media/lyrics.rs), the view's height and letter size in px, the words'
    /// glow 0..1 and hop in px, and how much sooner (s) the lyrics run than the song.
    pub(super) lyrics: bool,
    pub(super) lyrics_h: f32,
    pub(super) lyrics_size: f32,
    pub(super) lyrics_glow: f32,
    pub(super) lyrics_jump: f32,
    pub(super) lyrics_offset: f64,
    /// The button that takes the panel off the bar to float on the desktop.
    pub(super) detach: bool,
}

impl Hover {
    /// Every part of the panel is off (the backdrop alone is no content): it doesn't open over the
    /// bar (the editor says so: quick/media.rs `pop_empty`).
    pub(super) fn empty(&self) -> bool {
        let parts = [self.cover, self.title, self.artist, self.album, self.app, self.progress, self.time, self.lyrics, self.detach, self.viz.on];
        !parts.iter().chain(&self.buttons).any(|&on| on)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Opts {
    pub(super) format: Format,
    pub(super) max_width: f32,
    pub(super) progress: bool,
    pub(super) show_app: bool,
    pub(super) idle_hide: bool,
    pub(super) show_title: bool,
    pub(super) show_artist: bool,
    pub(super) show_cover: bool,
    /// % of the cover's size; `None` = automatic.
    pub(super) cover_radius: Option<f32>,
    pub(super) scroll: bool,
    /// Master switch of the card's transport buttons (any format); `buttons` is which of them.
    pub(super) btn_on: bool,
    pub(super) buttons: [bool; 3],
    pub(super) click: Click,
    /// The popover is on (`opts.pop`, handled by the dock): no levels are captured for it otherwise.
    pub(super) pop: bool,
    pub(super) viz: Viz,
    pub(super) hover: Hover,
}

/// One visualizer from its schema object (the card's `viz` or the hover card's `hover.viz`). The
/// hover card's has no `width` in the schema (0 here, the caller sets it); an unparsable `custom`
/// colour keeps the default one.
fn viz_of(v: &schema::Opts<'_>) -> Viz {
    Viz {
        on: v.flag("on"),
        place: match v.str("place") {
            "below" => Place::Below,
            "replace" => Place::Replace,
            "behind" => Place::Behind,
            "none" => Place::None,
            _ => Place::Beside,
        },
        style: style_of(v.str("style")),
        color: match v.str("color") {
            "cover" => Col::Cover,
            "text" => Col::Text,
            "rainbow" => Col::Rainbow,
            "custom" => Col::Custom,
            _ => Col::Accent,
        },
        custom: crate::apps::hex(v.str("custom")).map_or(Viz::card().custom, |c| [c.red(), c.green(), c.blue()]),
        bands: v.num("bands") as usize,
        gain: v.num("gain"),
        smooth: v.num("smooth"),
        fps: v.num("fps") as u32, // the backend pushes 60 at most
        width: v.num("width"),
        height: v.num("height"),
        opacity: v.num("opacity"),
    }
}

fn btns(b: &schema::Opts<'_>) -> [bool; 3] {
    [b.flag("prev"), b.flag("play"), b.flag("next")]
}

/// The saved options over the defaults (options.json), key by key: a wrong type keeps the default.
/// Old shapes (read from the raw `opts`, the schema can't see them): the card's `viz.popover` and
/// the hover card sharing the card's waves (the hover's own `hover.viz` starts from them), the
/// first "waves" format and the "controls" format's buttons.
pub(super) fn parse(opts: &Value) -> Opts {
    let o = OPTS.read(opts);
    let raw = |k: &str| opts.get(k).and_then(Value::as_str);
    let mut v = viz_of(&o.obj("viz"));
    // The first visualizer was a "waves" format with only a style switch (the schema reads it as compact).
    if raw("format") == Some("waves") {
        v.place = Place::Replace;
        v.style = style_of(raw("waveStyle").unwrap_or(""));
    }
    let hz = o.obj("hover");
    let hvz = hz.obj("viz");
    let hviz = if opts.get("hover").and_then(|h| h.get("viz")).is_none() {
        let popover = opts.get("viz").and_then(|z| z.get("popover")).and_then(Value::as_bool).unwrap_or(true);
        Viz { on: v.on && popover, style: v.style, color: v.color, custom: v.custom, bands: v.bands, gain: v.gain, smooth: v.smooth, fps: v.fps, ..Viz::hover() }
    } else {
        Viz { width: Viz::hover().width, ..viz_of(&hvz) }
    };
    let hover = Hover {
        layout: if hz.str("layout") == "stack" { Layout::Stack } else { Layout::Row },
        width: hz.num("width"),
        cover: hz.flag("cover"),
        cover_size: hz.num("coverSize"),
        cover_radius: hz.num("coverRadius"),
        title: hz.flag("title"),
        title_lines: hz.num("titleLines") as usize,
        artist: hz.flag("artist"),
        album: hz.flag("album"),
        app: hz.flag("app"),
        progress: hz.flag("progress"),
        time: hz.flag("time"),
        buttons: btns(&hz.obj("buttons")),
        btn_size: hz.num("btnSize"),
        backdrop: hz.flag("backdrop"),
        backdrop_op: hz.num("backdropOpacity") / 100.0,
        viz_place: match hvz.str("place") {
            "bottom" => HPlace::Bottom,
            "behind" => HPlace::Behind,
            _ => HPlace::Middle,
        },
        viz: hviz,
        lyrics: hz.flag("lyrics"),
        lyrics_h: hz.num("lyricsHeight"),
        lyrics_size: hz.num("lyricsSize"),
        lyrics_glow: hz.num("lyricsGlow") / 100.0,
        lyrics_jump: hz.num("lyricsJump"),
        lyrics_offset: hz.num("lyricsOffset") as f64,
        detach: hz.flag("detach"),
    };
    Opts {
        format: if o.str("format") == "cover" { Format::Cover } else { Format::Compact },
        max_width: o.num("maxWidth"),
        progress: o.flag("progress"),
        show_app: o.flag("showApp"),
        idle_hide: o.str("idle") == "hide",
        show_title: o.flag("showTitle"),
        show_artist: o.flag("showArtist"),
        show_cover: o.flag("showCover"),
        // null / not a number = automatic (the schema passes it through as `any`).
        cover_radius: o.value("coverRadius").as_f64().map(|x| (x as f32).clamp(0.0, 50.0)),
        scroll: o.str("textOverflow") == "scroll",
        // Old saves had no `on`: the buttons were the Controls format's.
        // ("controls" is compact now: the buttons switch does it in every format.)
        btn_on: opts.get("buttons").and_then(|b| b.get("on")).and_then(Value::as_bool).unwrap_or(raw("format") == Some("controls")),
        buttons: btns(&o.obj("buttons")),
        click: match o.str("click") {
            "playpause" => Click::PlayPause,
            "next" => Click::Next,
            "previous" => Click::Previous,
            _ => Click::None,
        },
        // `opts.pop` is any widget's (handled by the dock), not in the schema.
        pop: opts.get("pop").and_then(Value::as_bool).unwrap_or(true),
        viz: v,
        hover,
    }
}

fn style_of(s: &str) -> Style {
    match s {
        "bars" => Style::Bars,
        "classic" => Style::Classic,
        "line" => Style::Line,
        "dots" => Style::Dots,
        _ => Style::Wave,
    }
}

/// Only the cover is shown on the card (Cover style, or no text line is on): the cover layout.
pub(super) fn cover_like(o: &Opts) -> bool {
    o.format == Format::Cover || !(o.show_title || o.show_artist || o.show_app)
}

/// `vizPlace`: where the waves really go; "below"/"replace" have no text to sit by in the cover layout.
pub(super) fn vplace(o: &Opts) -> Option<Place> {
    match o.viz.place {
        _ if !o.viz.on => None,
        Place::None => None,
        Place::Below | Place::Replace if cover_like(o) => Some(Place::Beside),
        p => Some(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_defaults() {
        let o = OPTS.read(&json!({}));
        assert_eq!((o.str("format"), o.pick("format"), o.num("maxWidth"), o.str("idle"), o.str("click"), o.str("textOverflow")), ("compact", 0, 180.0, "placeholder", "none", "ellipsis"));
        assert!(o.flag("progress") && o.flag("showTitle") && o.flag("showArtist") && o.flag("showCover") && !o.flag("showApp") && o.value("coverRadius").is_null());
        let b = o.obj("buttons");
        assert!(!b.flag("on") && b.flag("prev") && b.flag("play") && b.flag("next"));
        let v = o.obj("viz");
        assert_eq!((v.str("place"), v.str("style"), v.str("color"), v.str("custom")), ("beside", "wave", "accent", "#ff5fa2"));
        assert_eq!((v.num("bands"), v.num("gain"), v.num("smooth"), v.num("fps"), v.num("width"), v.num("height"), v.num("opacity")), (24.0, 1.0, 0.5, 30.0, 90.0, 70.0, 100.0));
        let h = o.obj("hover");
        assert_eq!((h.str("layout"), h.num("width"), h.num("coverSize"), h.num("coverRadius"), h.num("titleLines"), h.num("btnSize"), h.num("backdropOpacity")), ("row", 276.0, 72.0, 10.0, 2.0, 20.0, 35.0));
        assert!(h.flag("cover") && h.flag("title") && h.flag("artist") && h.flag("album") && h.flag("app") && h.flag("progress") && h.flag("time") && h.flag("backdrop"));
        let hv = h.obj("viz");
        assert_eq!((hv.str("place"), hv.str("style"), hv.num("height"), hv.num("opacity"), hv.num("bands"), hv.num("fps")), ("middle", "wave", 28.0, 85.0, 24.0, 30.0));
        assert!(hv.flag("on") && h.obj("buttons").flag("prev"));
        // Lyrics: asked only once their button is turned on; the detach button is there.
        assert!(!h.flag("lyrics") && h.flag("detach"));
        assert_eq!((h.num("lyricsHeight"), h.num("lyricsSize"), h.num("lyricsGlow"), h.num("lyricsJump")), (168.0, 16.0, 30.0, 2.0));
    }

    #[test]
    fn parse_edges() {
        // Unknown / wrong-typed values keep the defaults; an unparsable colour too; ranges clamp.
        let o = parse(&json!({"viz": {"place": "x", "style": 3, "custom": "red", "bands": 500, "gain": 0.1}, "hover": {"viz": {"custom": "#0a0b0c", "height": 0, "place": "bottom"}}, "pop": "no", "coverRadius": "x"}));
        assert_eq!((o.viz.place, o.viz.style, o.viz.custom, o.viz.bands, o.viz.gain, o.pop, o.cover_radius), (Place::Beside, Style::Wave, [0xff, 0x5f, 0xa2], 128, 0.5, true, None));
        assert_eq!((o.hover.viz.custom, o.hover.viz.height, o.hover.viz_place), ([0x0a, 0x0b, 0x0c], 1.0, HPlace::Bottom));
        // A card place "none" stays (the dock hides it); the hover's "behind" reads as such.
        assert_eq!(parse(&json!({"viz": {"place": "none"}})).viz.place, Place::None);
        assert_eq!(parse(&json!({"hover": {"viz": {"place": "behind"}}})).hover.viz_place, HPlace::Behind);
    }

    #[test]
    fn empty_panel() {
        assert!(!parse(&json!({})).hover.empty());
        let off = json!({"hover": {"cover": false, "title": false, "artist": false, "album": false, "app": false, "progress": false, "time": false,
            "buttons": {"prev": false, "play": false, "next": false}, "lyrics": false, "detach": false, "viz": {"on": false}}});
        assert!(parse(&off).hover.empty());
        let mut one = off.clone();
        one["hover"]["buttons"]["play"] = json!(true);
        assert!(!parse(&one).hover.empty());
    }
}
