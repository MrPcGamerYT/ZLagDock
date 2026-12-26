//! Now playing (Windows media session: Spotify, browsers, …) and its transport controls.
//! One thread follows the session's events and emits `Event::Media` on a change.
use base64::Engine;
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, MediaPropertiesChangedEventArgs, PlaybackInfoChangedEventArgs,
    TimelinePropertiesChangedEventArgs,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::core::RuntimeType;

#[derive(Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MediaNow {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app: String,
    /// The session's AppUserModelId (what `shell::apps::source_icon` resolves).
    pub source: String,
    pub playing: bool,
    pub cover: Option<String>,
    pub position: Option<f64>,
    pub duration: Option<f64>,
}

/// Last cover, keyed by (title, artist), so the thumbnail is read once per track.
static COVER: Mutex<Option<((String, String), Option<String>)>> = Mutex::new(None);

fn app_name(id: &str) -> String {
    let l = id.to_lowercase();
    for (k, v) in [("spotify", "Spotify"), ("msedge", "Edge"), ("chrome", "Chrome"), ("firefox", "Firefox")] {
        if l.contains(k) {
            return v.into();
        }
    }
    let base = id.split('!').next().unwrap_or(id);
    base.strip_suffix(".exe").unwrap_or(base).to_string()
}

fn session() -> windows::core::Result<Session> {
    // MTA for this pool thread; "already initialized" is fine.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    Manager::RequestAsync()?.join()?.GetCurrentSession()
}

fn read_cover(p: &Properties) -> windows::core::Result<String> {
    let stream = p.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf)?;
    let mut ct = stream.ContentType()?.to_string();
    if ct.is_empty() {
        ct = "image/png".into();
    }
    Ok(format!("data:{ct};base64,{}", base64::engine::general_purpose::STANDARD.encode(buf)))
}

fn now() -> windows::core::Result<MediaNow> {
    let s = session()?;
    let mut m = track(&s)?;
    times(&s, &mut m)?;
    Ok(m)
}

/// The cheap half, what changes while a track plays: whether it plays, and where it is.
fn times(s: &Session, m: &mut MediaNow) -> windows::core::Result<()> {
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let (mut position, mut duration) = (None, None);
    if let Ok(t) = s.GetTimelineProperties() {
        let end = t.EndTime()?.Duration;
        if end > 0 {
            duration = Some(end as f64 / 1e7);
            let mut pos = t.Position()?.Duration;
            // Players (Spotify...) only update the timeline on events: add the time since then.
            if playing {
                let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                let now = unix.as_nanos() as i64 / 100 + 116_444_736_000_000_000; // 100 ns since 1601
                pos += (now - t.LastUpdatedTime()?.UniversalTime).max(0);
            }
            position = Some((pos.min(end) as f64 / 1e7).max(0.));
        }
    }
    (m.playing, m.position, m.duration) = (playing, position, duration);
    Ok(())
}

/// What stays the same for a whole track: its tags and its cover (`times` fills in the rest).
fn track(s: &Session) -> windows::core::Result<MediaNow> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (p.Title()?.to_string(), p.Artist()?.to_string());
    let key = (title.clone(), artist.clone());
    // The thumbnail read blocks (two WinRT joins into the player's process): never under the lock,
    // or a slow player stalls every other media read behind it.
    let cached = COVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(k, _)| *k == key).map(|(_, c)| c.clone());
    let cover = match cached {
        Some(c) => c,
        None => {
            // Only a cover that was read is kept: browsers send the artwork a moment after the title.
            let c = read_cover(&p).ok();
            if c.is_some() {
                *COVER.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, c.clone()));
            }
            c
        }
    };
    let source = s.SourceAppUserModelId()?.to_string();
    Ok(MediaNow {
        title,
        artist,
        album: p.AlbumTitle()?.to_string(),
        app: app_name(&source),
        source,
        playing: false,
        cover,
        position: None,
        duration: None,
    })
}

/// Nothing to tell since `last` was, `secs` ago: the same track in the same state, where playing on
/// has taken it. Browsers report their timeline several times a second; whoever shows the position
/// counts on from the last one told, so only a jump (a seek, a stall) is news.
fn as_expected(last: &MediaNow, now: &MediaNow, secs: f64) -> bool {
    let there = match (last.position, now.position) {
        (Some(from), Some(at)) => {
            let to = if last.playing { from + secs } else { from };
            (to.min(last.duration.unwrap_or(f64::MAX)) - at).abs() < 0.08
        }
        (a, b) => a == b,
    };
    fn rest(m: &MediaNow) -> ([&str; 4], bool, Option<f64>, &Option<String>) {
        ([&m.title, &m.artist, &m.album, &m.source], m.playing, m.duration, &m.cover)
    }
    there && rest(last) == rest(now)
}

/// A command went to a player: whoever sent it already shows its effect, so what Windows says next
/// is told even if it's what was expected before (a player that ignored it).
static ASKED: AtomicBool = AtomicBool::new(false);

/// Why the watch thread wakes.
#[derive(Clone, Copy, PartialEq)]
enum Ping {
    /// Another current session: hook that one.
    Session,
    /// Its track, or its cover.
    Track,
    /// Playback or timeline.
    Times,
}

/// A handler that wakes the watch thread.
fn ping<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: &Sender<Ping>, why: Ping) -> TypedEventHandler<S, A> {
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        _ = tx.send(why);
        Ok(())
    })
}

/// Emits `Event::Media` whenever the current session, its track, playback or timeline
/// changes. Runs for good once started; a failure (no media service) lets the next media_now retry.
pub fn watch() {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        let run = || -> windows::core::Result<()> {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let manager = Manager::RequestAsync()?.join()?;
            let (tx, rx) = channel();
            manager.CurrentSessionChanged(&ping::<Manager, CurrentSessionChangedEventArgs>(&tx, Ping::Session))?;
            let mut hooked: Option<(Session, [i64; 3])> = None;
            let (mut rehook, mut retrack) = (true, true);
            let mut m: Option<MediaNow> = None;
            let mut told: Option<(Option<MediaNow>, Instant)> = None;
            let mut since = Instant::now(); // this track
            loop {
                if rehook {
                    if let Some((s, [a, b, c])) = hooked.take() {
                        _ = s.RemoveMediaPropertiesChanged(a);
                        _ = s.RemovePlaybackInfoChanged(b);
                        _ = s.RemoveTimelinePropertiesChanged(c);
                    }
                    if let Ok(s) = manager.GetCurrentSession()
                        && let (Ok(a), Ok(b), Ok(c)) = (
                            s.MediaPropertiesChanged(&ping::<Session, MediaPropertiesChangedEventArgs>(&tx, Ping::Track)),
                            s.PlaybackInfoChanged(&ping::<Session, PlaybackInfoChangedEventArgs>(&tx, Ping::Times)),
                            s.TimelinePropertiesChanged(&ping::<Session, TimelinePropertiesChangedEventArgs>(&tx, Ping::Times)),
                        )
                    {
                        hooked = Some((s, [a, b, c]));
                    }
                }
                if rehook || retrack {
                    since = Instant::now();
                }
                let s = hooked.as_ref().map(|h| &h.0);
                // The tags only when they changed; and while a new track has no cover yet, which
                // can take a moment to be readable.
                if rehook || retrack || m.as_ref().is_none_or(|m| m.cover.is_none() && since.elapsed().as_secs() < 10) {
                    m = s.and_then(|s| track(s).ok());
                }
                if let (Some(s), Some(now)) = (s, &mut m)
                    && times(s, now).is_err()
                {
                    m = None;
                }
                let asked = ASKED.swap(false, Relaxed);
                let news = asked || match (&told, &m) {
                    (Some((Some(last), at)), Some(now)) => !as_expected(last, now, at.elapsed().as_secs_f64()),
                    (Some((None, _)), None) => false,
                    _ => true,
                };
                if news {
                    crate::bus::emit(crate::bus::Event::Media(m.clone()));
                    told = Some((m.clone(), Instant::now()));
                }
                // Asleep until the next event; a new track fires a burst of them: coalesced.
                let first = rx.recv().unwrap_or(Ping::Times);
                std::thread::sleep(std::time::Duration::from_millis(150));
                (rehook, retrack) = (false, false);
                for why in std::iter::once(first).chain(rx.try_iter()) {
                    rehook |= why == Ping::Session;
                    retrack |= why == Ping::Track;
                }
            }
        };
        if run().is_err() {
            ON.store(false, Relaxed);
        }
    });
}

/// The state now, and starts the watcher that emits `Event::Media` from then on.
/// Blocks (WinRT calls): not on a UI thread.
pub fn media_now() -> Option<MediaNow> {
    watch();
    now().ok()
}

/// One app's media session (any of them, not only the current one): what a window preview's
/// transport buttons need.
#[derive(Clone, PartialEq, Debug)]
pub struct AppMedia {
    /// The session's AppUserModelId (what [`app_control`] takes back).
    pub source: String,
    pub playing: bool,
    /// The player takes these now (a first track has no "previous"...).
    pub prev: bool,
    pub toggle: bool,
    pub next: bool,
}

/// Whether media session `source` (an AUMID: "Spotify.exe", "MSEdge", "Chrome",
/// "<family>!<app>") belongs to the dock's app `app` (`shell:AppsFolder\<AUMID>` or an exe path)
/// whose windows run from the exe `exe` (its path). Desktop players name their session after their
/// exe ("Spotify.exe"), browsers after themselves ("MSEdge" from msedge.exe), packaged apps by
/// their AUMID, which is their key.
pub fn source_matches(source: &str, app: &str, exe: &str) -> bool {
    let s = source.to_ascii_lowercase();
    if s.is_empty() {
        return false;
    }
    let app = app.to_ascii_lowercase();
    if app.strip_prefix(r"shell:appsfolder\").is_some_and(|id| id == s) {
        return true;
    }
    let file = |p: &str| -> String {
        let f = p.rsplit(['\\', '/']).next().unwrap_or(p).to_ascii_lowercase();
        f.strip_suffix(".exe").map(str::to_string).unwrap_or(f)
    };
    let e = file(exe);
    !e.is_empty() && (file(&s) == e || s.split(['.', '!']).next() == Some(e.as_str()))
}

/// Every app's media session now. Blocks (WinRT): not on a UI thread.
pub fn app_sessions() -> Vec<AppMedia> {
    let read = || -> windows::core::Result<Vec<AppMedia>> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let list = Manager::RequestAsync()?.join()?.GetSessions()?;
        let mut out = Vec::new();
        for i in 0..list.Size()? {
            let Ok(s) = list.GetAt(i) else { continue };
            let Ok(info) = s.GetPlaybackInfo() else { continue };
            let Ok(c) = info.Controls() else { continue };
            let on = |r: windows::core::Result<bool>| r.unwrap_or(false);
            out.push(AppMedia {
                source: s.SourceAppUserModelId()?.to_string(),
                playing: info.PlaybackStatus().is_ok_and(|p| p == Status::Playing),
                prev: on(c.IsPreviousEnabled()),
                toggle: on(c.IsPlayPauseToggleEnabled()) || on(c.IsPlayEnabled()) || on(c.IsPauseEnabled()),
                next: on(c.IsNextEnabled()),
            });
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// `action` on the session of `source` (an [`AppMedia::source`]), not the current one. Blocks.
pub fn app_control(source: &str, action: MediaAction) -> Result<(), String> {
    let run = || -> windows::core::Result<bool> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let list = Manager::RequestAsync()?.join()?.GetSessions()?;
        for i in 0..list.Size()? {
            let s = list.GetAt(i)?;
            if s.SourceAppUserModelId()? != source {
                continue;
            }
            return match action {
                MediaAction::PlayPause => s.TryTogglePlayPauseAsync(),
                MediaAction::Next => s.TrySkipNextAsync(),
                MediaAction::Previous => s.TrySkipPreviousAsync(),
                MediaAction::Seek(pos) => s.TryChangePlaybackPositionAsync((pos * 1e7) as i64),
            }?
            .join();
        }
        Ok(false)
    };
    let done = run();
    ASKED.store(true, Relaxed);
    match done {
        Ok(true) => Ok(()),
        Ok(false) => Err("no such session, or command rejected".into()),
        Err(e) => Err(e.message()),
    }
}

#[derive(Clone, Copy, Debug)]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
    /// To this position, s.
    Seek(f64),
}

/// Blocks: not on a UI thread.
pub fn media_control(action: MediaAction) -> Result<(), String> {
    let s = session().map_err(|_| "no media session".to_string())?;
    let ok = match action {
        MediaAction::PlayPause => s.TryTogglePlayPauseAsync(),
        MediaAction::Next => s.TrySkipNextAsync(),
        MediaAction::Previous => s.TrySkipPreviousAsync(),
        MediaAction::Seek(pos) => s.TryChangePlaybackPositionAsync((pos * 1e7) as i64),
    }
    .and_then(|a| a.join());
    ASKED.store(true, Relaxed);
    let ok = ok.map_err(|e| e.message())?;
    if ok { Ok(()) } else { Err("command rejected".into()) }
}

#[cfg(test)]
mod tests {
    use super::{MediaNow, app_name, as_expected, source_matches};
    #[test]
    fn only_a_jump_is_news() {
        let at = |position, playing| MediaNow {
            title: "Song".into(),
            artist: "Band".into(),
            album: String::new(),
            app: "Edge".into(),
            source: "MSEdge".into(),
            playing,
            cover: None,
            position: Some(position),
            duration: Some(200.),
        };
        assert!(as_expected(&at(10., true), &at(12.05, true), 2.)); // played on
        assert!(!as_expected(&at(10., true), &at(12.2, true), 2.)); // off enough for the lyrics to show it
        assert!(!as_expected(&at(10., true), &at(60., true), 2.)); // a seek
        assert!(!as_expected(&at(10., true), &at(10., true), 2.)); // stalled
        assert!(!as_expected(&at(10., true), &at(12., false), 2.)); // paused
        assert!(as_expected(&at(10., false), &at(10., false), 60.)); // still paused
        assert!(as_expected(&at(199., true), &at(200., true), 30.)); // waits at its end
        let mut other = at(12., true);
        other.title = "Next".into();
        assert!(!as_expected(&at(10., true), &other, 2.));
    }
    #[test]
    fn sources_to_apps() {
        let spotify = r"C:\Users\Jane\AppData\Roaming\Spotify\Spotify.exe";
        assert!(source_matches("Spotify.exe", spotify, spotify));
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        assert!(source_matches("MSEdge", edge, edge));
        assert!(!source_matches("MSEdge", spotify, spotify));
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        assert!(source_matches("Chrome", chrome, chrome));
        // A packaged app: by its AUMID, whatever its exe.
        let pkg = r"shell:AppsFolder\Contoso.Player_abc123!App";
        assert!(source_matches("Contoso.Player_abc123!App", pkg, r"C:\Program Files\WindowsApps\Contoso.Player_1.0_x64__abc123\Player.exe"));
        assert!(!source_matches("Other.App_xyz!App", pkg, ""));
        assert!(!source_matches("", spotify, spotify));
    }
    #[test]
    fn names() {
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_name("MSEdge"), "Edge");
        assert_eq!(app_name("vlc.exe"), "vlc");
        assert_eq!(app_name("Foo.App!Main"), "Foo.App");
    }
}
