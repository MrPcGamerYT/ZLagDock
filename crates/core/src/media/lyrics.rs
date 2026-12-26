//! Song lyrics from LRCLIB (lrclib.net: free, no key, community-made), for the media widget's
//! lyrics view. Nothing is asked until the user turns that view on; each song is asked once: the
//! answer (its lyrics, or that there are none, for a few days) is kept in
//! %LOCALAPPDATA%\ZLagDock\lyrics, one small JSON file per song.
//!
//! Timing: LRC lines (`[mm:ss.xx] text`, `<mm:ss.xx>` word tags too), and when the record has them
//! (`hasWordSync`) each word's start from its Lyricsfile (YAML: `lines[].words[].start_ms`).
//! Plain lyrics have no times at all.
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const API: &str = "https://lrclib.net/api";
/// LRCLIB asks clients to name themselves: app, version and project page.
const UA: &str = concat!("Z LAG Dock/", env!("CARGO_PKG_VERSION"), " (https://github.com/MrPcGamerYT/ZLagDock)");
/// "No lyrics" is asked again after this long: LRCLIB's users keep adding songs.
const MISSING_TTL: u64 = 3 * 24 * 3600;
/// A search result whose length differs more than this (s) is another recording.
const DUR_SLACK: f64 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// As sung, with its trailing space ("feel ").
    pub text: String,
    /// Its start, s (None: only the line is timed).
    pub t: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its start, s.
    pub t: f64,
    /// When the singing ends, s, if the source says so.
    pub end: Option<f64>,
    /// Empty: a break (an LRC timestamp with no text ends the line before it).
    pub words: Vec<Word>,
}

impl Line {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lyrics {
    /// Timed lines, sorted (some with timed words).
    Synced(Vec<Line>),
    /// Lines with no times.
    Plain(Vec<String>),
    Instrumental,
    /// LRCLIB has nothing for this song.
    Missing,
}

/// The lyrics of a song. Err: LRCLIB couldn't be asked (offline, busy): nothing is remembered, the
/// next look asks again.
pub fn find(title: &str, artist: &str, album: &str, duration: Option<f64>) -> Result<Lyrics, String> {
    if title.trim().is_empty() {
        return Ok(Lyrics::Missing);
    }
    let path = cache_path(title, artist, duration);
    if let Some(v) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        let at = v.get("at").and_then(Value::as_u64).unwrap_or(0);
        match v.get("rec") {
            Some(r) if r.is_object() => return Ok(from_record(r)),
            _ if now() < at + MISSING_TTL => return Ok(Lyrics::Missing),
            _ => {}
        }
    }
    let rec = ask(title, artist, album, duration)?;
    if let Some(p) = path {
        // Only what the view reads: not the whole record.
        let keep = rec.as_ref().map(|r| {
            let words = r.get("hasWordSync").and_then(Value::as_bool) == Some(true);
            let file = if words { r.get("lyricsfile").cloned().unwrap_or(Value::Null) } else { Value::Null };
            json!({
                "instrumental": r.get("instrumental"),
                "hasWordSync": r.get("hasWordSync"),
                "syncedLyrics": r.get("syncedLyrics"),
                "plainLyrics": r.get("plainLyrics"),
                "lyricsfile": file,
            })
        });
        if let Some(dir) = p.parent() {
            _ = std::fs::create_dir_all(dir);
        }
        _ = std::fs::write(&p, json!({ "at": now(), "rec": keep }).to_string());
    }
    Ok(rec.as_ref().map_or(Lyrics::Missing, from_record))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// %LOCALAPPDATA%\ZLagDock\lyrics\<hash of artist, title and length>.json
fn cache_path(title: &str, artist: &str, duration: Option<f64>) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let key = format!("{}\u{1}{}\u{1}{}", title.trim().to_lowercase(), artist.trim().to_lowercase(), duration.map_or(0, |d| d.round() as i64));
    // FNV-1a: stable across runs and versions (std's hasher isn't).
    let h = key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    Some(PathBuf::from(base).join("ZLagDock").join("lyrics").join(format!("{h:016x}.json")))
}

/// The record for a song: by its exact signature first, then a looser search (the title without
/// "- Remastered" / "(feat. …)", the first artist) whose length matches. Ok(None): none.
fn ask(title: &str, artist: &str, album: &str, duration: Option<f64>) -> Result<Option<Value>, String> {
    let mut url = format!("{API}/get?track_name={}&artist_name={}", enc(title), enc(artist));
    if !album.trim().is_empty() {
        url += &format!("&album_name={}", enc(album));
    }
    if let Some(d) = duration.filter(|d| (1.0..=3600.0).contains(d)) {
        url += &format!("&duration={}", d.round() as u64);
    }
    match get_json(&url) {
        Ok(v) if usable(&v) => return Ok(Some(v)),
        Ok(_) | Err(Some(404)) => {}
        Err(Some(c)) => return Err(format!("lrclib_http:{c}")),
        Err(None) => return Err("lrclib_net".into()),
    }
    let (t, a) = (clean_title(title), first_artist(artist));
    let mut url = format!("{API}/search?track_name={}", enc(&t));
    if !a.is_empty() {
        url += &format!("&artist_name={}", enc(&a));
    }
    match get_json(&url) {
        Ok(Value::Array(list)) => Ok(best(&list, duration).cloned()),
        Ok(_) | Err(Some(404)) => Ok(None),
        Err(Some(c)) => Err(format!("lrclib_http:{c}")),
        Err(None) => Err("lrclib_net".into()),
    }
}

/// Err(Some(status)) for an HTTP error, Err(None) when it couldn't be asked or read.
fn get_json(url: &str) -> Result<Value, Option<u16>> {
    match ureq::get(url).header("User-Agent", UA).call() {
        Ok(mut r) => r.body_mut().read_json::<Value>().map_err(|_| None),
        Err(ureq::Error::StatusCode(c)) => Err(Some(c)),
        Err(_) => Err(None),
    }
}

/// A record that has lyrics, or says the song has none (instrumental).
fn usable(r: &Value) -> bool {
    let has = |k: &str| r.get(k).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
    r.get("instrumental").and_then(Value::as_bool) == Some(true) || has("syncedLyrics") || has("plainLyrics")
}

/// The search result to use: the right length (when known), timed lyrics before plain ones.
fn best(list: &[Value], duration: Option<f64>) -> Option<&Value> {
    let off = |r: &Value| match (duration, r.get("duration").and_then(Value::as_f64)) {
        (Some(d), Some(x)) => (d - x).abs(),
        _ => 0.0,
    };
    let synced = |r: &Value| r.get("syncedLyrics").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
    list.iter().filter(|r| usable(r) && off(r) <= DUR_SLACK).min_by(|a, b| (!synced(a), off(a)).partial_cmp(&(!synced(b), off(b))).unwrap_or(std::cmp::Ordering::Equal))
}

fn from_record(r: &Value) -> Lyrics {
    if r.get("instrumental").and_then(Value::as_bool) == Some(true) {
        return Lyrics::Instrumental;
    }
    let s = |k: &str| r.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    if r.get("hasWordSync").and_then(Value::as_bool) == Some(true)
        && let Some(lines) = s("lyricsfile").and_then(parse_lyricsfile)
    {
        return Lyrics::Synced(lines);
    }
    if let Some(lines) = s("syncedLyrics").map(parse_lrc).filter(|l| l.iter().any(|l| !l.words.is_empty())) {
        return Lyrics::Synced(lines);
    }
    match s("plainLyrics") {
        Some(p) => Lyrics::Plain(p.lines().map(|l| l.trim().to_string()).collect()),
        None => Lyrics::Missing,
    }
}

/// Query-string escaping: everything but RFC 3986's unreserved characters, as UTF-8 bytes.
fn enc(s: &str) -> String {
    s.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// "Song - Remastered 2011" / "Song (feat. X)" / "Song [Live]" -> "Song": what players add to a
/// title that a lyrics site doesn't have.
pub fn clean_title(t: &str) -> String {
    const NOISE: [&str; 14] = ["remaster", "live", "version", "edit", "mix", "mono", "stereo", "deluxe", "bonus", "feat", "with ", "acoustic", "demo", "instrumental"];
    let noisy = |s: &str| {
        let s = s.to_lowercase();
        NOISE.iter().any(|n| s.contains(n))
    };
    let mut out = t.to_string();
    // Bracketed parts with any of those words.
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let Some(a) = out.find(open) {
            let Some(b) = out[a..].find(close).map(|b| a + b) else { break };
            if !noisy(&out[a..=b]) {
                break;
            }
            out.replace_range(a..=b, "");
        }
    }
    // " - Remastered 2011", " - Live at ...".
    if let Some(i) = out.find(" - ")
        && noisy(&out[i..])
    {
        out.truncate(i);
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { t.trim().to_string() } else { out }
}

/// The first of several artists ("A, B", "A & B", "A feat. B", "A; B").
pub fn first_artist(a: &str) -> String {
    let low = a.to_lowercase();
    let cut = [", ", " & ", " feat. ", " feat ", " ft. ", " x ", "; ", " / "].iter().filter_map(|s| low.find(s)).min();
    a[..cut.unwrap_or(a.len())].trim().to_string()
}

/// A word list from a line's text: each word keeps the spaces after it.
fn words_of(text: &str, t: Option<f64>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for piece in text.split_inclusive(' ') {
        if piece.trim().is_empty() {
            if let Some(w) = out.last_mut() {
                w.text.push_str(piece);
            }
            continue;
        }
        let first = out.is_empty();
        out.push(Word { text: piece.to_string(), t: if first { t } else { None } });
    }
    out
}

/// "mm:ss.xx", "mm:ss.xxx", "mm:ss", "mm:ss:xx" -> s.
fn stamp(s: &str) -> Option<f64> {
    let (m, rest) = s.trim().split_once(':')?;
    let m: f64 = m.trim().parse().ok()?;
    let sec = match rest.split_once(':') {
        Some((a, b)) => a.parse::<f64>().ok()? + format!("0.{b}").parse::<f64>().ok()?,
        None => rest.parse::<f64>().ok()?,
    };
    (m >= 0.0 && sec >= 0.0).then_some(m * 60.0 + sec)
}

/// LRC: `[mm:ss.xx]text` lines (several stamps share a text), `[offset:±ms]`, and A2's
/// `<mm:ss.xx>` word stamps. Sorted by time; a stamp with no text is a break.
pub fn parse_lrc(text: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut offset = 0.0;
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times: Vec<f64> = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some(end) = r.find(']') else { break };
            let tag = &r[..end];
            if let Some(t) = stamp(tag) {
                times.push(t);
            } else if let Some(v) = tag.strip_prefix("offset:") {
                // + shows the lyrics sooner.
                offset = v.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
            }
            rest = &r[end + 1..];
        }
        if times.is_empty() {
            continue;
        }
        let words = word_stamps(rest).unwrap_or_else(|| words_of(rest.trim(), None));
        for t in times {
            let mut words = words.clone();
            if let Some(w) = words.first_mut().filter(|w| w.t.is_none()) {
                w.t = Some(t);
            }
            out.push(Line { t, end: None, words });
        }
    }
    for l in &mut out {
        l.t = (l.t - offset).max(0.0);
        for w in &mut l.words {
            w.t = w.t.map(|t| (t - offset).max(0.0));
        }
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// A2 ("enhanced") LRC: `<00:12.00>word <00:12.50>word`. None when the text has no word stamps.
fn word_stamps(text: &str) -> Option<Vec<Word>> {
    if !text.contains('<') {
        return None;
    }
    let mut out: Vec<Word> = Vec::new();
    let mut rest = text;
    let mut t: Option<f64> = None;
    loop {
        let (before, after) = match rest.find('<') {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        // A stamp between a word and its space ("word<00:01.00> next"): the space stays with the word.
        if before.starts_with(' ')
            && let Some(prev) = out.last_mut()
            && !prev.text.ends_with(' ')
        {
            prev.text.push(' ');
        }
        for (k, mut w) in words_of(before, None).into_iter().enumerate() {
            if k == 0 {
                w.t = t.take();
            }
            out.push(w);
        }
        let Some(after) = after else { break };
        let Some(end) = after.find('>') else { break };
        t = stamp(&after[..end]);
        rest = &after[end + 1..];
    }
    out.iter().any(|w| w.t.is_some()).then_some(out)
}

/// A Lyricsfile's timed lines (YAML, as LRCLIB writes it): `lines:` items with `text`,
/// `start_ms`, `end_ms` and `words:` items with `text` and `start_ms`. Only that much YAML is read:
/// block mappings and sequences, plain / 'single' / "double" quoted scalars. None: no timed line.
pub fn parse_lyricsfile(y: &str) -> Option<Vec<Line>> {
    struct L {
        text: String,
        t: Option<f64>,
        end: Option<f64>,
        words: Vec<Word>,
    }
    let mut out: Vec<L> = Vec::new();
    let mut in_lines = false;
    // Column of the line items' "- ", and of the current line's word items' "- ".
    let (mut line_col, mut word_col): (Option<usize>, Option<usize>) = (None, None);
    let mut in_words = false;
    let mut on_word = false;
    for raw in y.lines() {
        let col = raw.len() - raw.trim_start_matches(' ').len();
        let s = raw.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if !in_lines {
            in_lines = col == 0 && s == "lines:";
            continue;
        }
        if col == 0 && !s.starts_with('-') {
            break; // the next top-level key (`plain:`)
        }
        let (item, kv, kcol) = match s.strip_prefix("- ") {
            Some(r) => (true, r.trim_start(), col + 2),
            None => (false, s, col),
        };
        if item {
            let lc = *line_col.get_or_insert(col);
            if col <= lc {
                out.push(L { text: String::new(), t: None, end: None, words: Vec::new() });
                (in_words, on_word, word_col) = (false, false, None);
            } else if in_words {
                word_col.get_or_insert(col);
                out.last_mut()?.words.push(Word { text: String::new(), t: None });
                on_word = true;
            } else {
                continue;
            }
        } else if on_word && word_col.is_some_and(|wc| kcol <= wc) {
            on_word = false; // back to the line's own keys
            in_words = false;
        }
        let Some((k, v)) = kv.split_once(':') else { continue };
        let v = scalar(v);
        let Some(l) = out.last_mut() else { continue };
        if on_word && (item || word_col.is_some_and(|wc| kcol > wc)) {
            let w = l.words.last_mut()?;
            match k.trim() {
                "text" => w.text = v,
                "start_ms" => w.t = v.parse::<f64>().ok().map(|ms| ms / 1000.0),
                _ => {}
            }
        } else {
            match k.trim() {
                "text" => l.text = v,
                "start_ms" => l.t = v.parse::<f64>().ok().map(|ms| ms / 1000.0),
                "end_ms" => l.end = v.parse::<f64>().ok().map(|ms| ms / 1000.0),
                "words" => in_words = true,
                _ => {}
            }
        }
    }
    let mut lines: Vec<Line> = out
        .into_iter()
        .filter_map(|l| {
            let t = l.t?;
            let mut words: Vec<Word> = l.words.into_iter().filter(|w| !w.text.trim().is_empty()).collect();
            if words.is_empty() {
                words = words_of(l.text.trim(), Some(t));
            } else if words[0].t.is_none() {
                words[0].t = Some(t);
            }
            Some(Line { t, end: l.end, words })
        })
        .collect();
    lines.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    lines.iter().any(|l| !l.words.is_empty()).then_some(lines)
}

/// A YAML flow scalar: 'single' ('' is '), "double" (\" \\ \n \t \uXXXX), or plain.
fn scalar(v: &str) -> String {
    let v = v.trim();
    if let Some(s) = v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return s.replace("''", "'");
    }
    if let Some(s) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::new();
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let hex: String = it.by_ref().take(4).collect();
                    if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                }
                Some(c) => out.push(c),
                None => {}
            }
        }
        return out;
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(l: &[Line]) -> Vec<String> {
        l.iter().map(Line::text).collect()
    }

    #[test]
    fn lrc_lines_offsets_and_breaks() {
        let l = parse_lrc("[ti:Example]\n[00:12.50]Hello  world\n[00:05.00][01:00.0]Again we go\n[00:20.00]\n");
        assert_eq!(texts(&l), ["Again we go", "Hello  world", "", "Again we go"]);
        assert_eq!(l.iter().map(|l| l.t).collect::<Vec<_>>(), [5.0, 12.5, 20.0, 60.0]);
        // Each word keeps its spaces; the first has the line's time.
        assert_eq!(l[1].words, [Word { text: "Hello  ".into(), t: Some(12.5) }, Word { text: "world".into(), t: None }]);
        assert!(l[2].words.is_empty());
        // +500 ms shows them sooner; mm:ss:xx too.
        let o = parse_lrc("[offset:+500]\n[00:01:50]a b");
        assert_eq!(o[0].t, 1.0);
        // Word stamps (A2).
        let w = parse_lrc("[00:10.00]<00:10.00>One <00:10.80>two<00:11.20> three");
        assert_eq!(w[0].words.iter().map(|w| (w.text.as_str(), w.t)).collect::<Vec<_>>(), [("One ", Some(10.0)), ("two ", Some(10.8)), ("three", Some(11.2))]);
    }

    #[test]
    fn lyricsfile_words() {
        let y = "version: '1.0'\nmetadata:\n  title: Example\n  artist: ACME\n  duration_ms: 200000\nlines:\n- text: Hello there world\n  start_ms: 1200\n  end_ms: 2800\n  words:\n  - text: 'Hello '\n    start_ms: 1200\n  - text: \"there \"\n    start_ms: 1500\n  - text: world\n    start_ms: 1900\n- text: 'It''s plain'\n  start_ms: 4000\nplain: |-\n  Hello there world\n";
        let l = parse_lyricsfile(y).unwrap();
        assert_eq!(texts(&l), ["Hello there world", "It's plain"]);
        assert_eq!((l[0].t, l[0].end, l[1].end), (1.2, Some(2.8), None));
        assert_eq!(l[0].words.iter().map(|w| w.t).collect::<Vec<_>>(), [Some(1.2), Some(1.5), Some(1.9)]);
        // A line without words: its own words, the first at the line's time.
        assert_eq!(l[1].words.iter().map(|w| (w.text.as_str(), w.t)).collect::<Vec<_>>(), [("It's ", Some(4.0)), ("plain", None)]);
        // Indented sequences (another writer) read the same.
        let y2 = "lines:\n  - text: a b\n    start_ms: 0\n    words:\n      - text: 'a '\n        start_ms: 0\n      - text: b\n        start_ms: 500\n    end_ms: 900\n";
        let l2 = parse_lyricsfile(y2).unwrap();
        assert_eq!((l2[0].end, l2[0].words.len(), l2[0].words[1].t), (Some(0.9), 2, Some(0.5)));
        assert!(parse_lyricsfile("version: '1.0'\nplain: |-\n  x\n").is_none());
    }

    #[test]
    fn records_and_names() {
        let r = json!({"instrumental": false, "syncedLyrics": "[00:01.00]La la", "plainLyrics": "La la"});
        assert!(matches!(from_record(&r), Lyrics::Synced(ref l) if l.len() == 1));
        assert_eq!(from_record(&json!({"plainLyrics": "a\n b "})), Lyrics::Plain(vec!["a".into(), "b".into()]));
        assert_eq!(from_record(&json!({"instrumental": true})), Lyrics::Instrumental);
        assert_eq!(from_record(&json!({"plainLyrics": " "})), Lyrics::Missing);
        // The closest length wins among timed ones; a far one is another recording.
        let list = [json!({"id": 1, "duration": 200.0, "plainLyrics": "x"}), json!({"id": 2, "duration": 202.0, "syncedLyrics": "[00:01.00]x"}), json!({"id": 3, "duration": 260.0, "syncedLyrics": "[00:01.00]x"})];
        assert_eq!(best(&list, Some(200.5)).and_then(|r| r["id"].as_u64()), Some(2));
        assert!(best(&list[2..], Some(200.0)).is_none());
        assert_eq!(clean_title("Song Name - Remastered 2011"), "Song Name");
        assert_eq!(clean_title("Song (feat. Someone) [Live]"), "Song");
        assert_eq!(clean_title("Rock - Paper (Scissors)"), "Rock - Paper (Scissors)");
        assert_eq!(first_artist("ACME, The Placeholders & Jane Doe"), "ACME");
        assert_eq!(enc("a b&ñ"), "a%20b%26%C3%B1");
    }
}
