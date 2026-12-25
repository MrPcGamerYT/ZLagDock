//! "AI usage" in the quick editor (ui/quick/ai.slint): its options into `AiData`, old saves brought
//! up to date (`migrate`), and what is its own (in the Widget and Panel tabs): the providers
//! list (add, order, remove, how each is doing), which ones the widget and the panel each show,
//! "% used / % left" per provider, and signing in: a pasted key goes to Windows' Credential Manager
//! (zlagdock_core `secrets`) and never into the options; a provider's own app is installed and signed
//! in to by zlagdock_core's `login`. The providers themselves are zlagdock_core's `SOURCES`.
//! The rest goes through the editor's generic setters, checked against its options.json
//! (widgets/ai.rs).
use super::{Port, sync};
use crate::lang::tr;
use crate::ui::{AiData, AiLook, AiProv, AiRow, KitItem, QuickSheet};
use crate::widgets::Inbox;
use crate::widgets::ai::{Role, Switched, fail_text, logo_of, long_name, role, told_at, used_text};
use crate::widgets::schema::Opts;
use i_slint_core::graphics::{GradientStop, LinearGradientBrush};
use zlagdock_core::secrets::{secret_has, secret_set};
use zlagdock_core::sources::ai::login::{self, Step, Why};
use zlagdock_core::sources::ai::switch::{switch, switched, switches};
use zlagdock_core::sources::ai::{Auth, Fail, SOURCES, Source, ai_usage, next_id, own, source};
use serde_json::{Map, Value, json};
use slint::{Brush, Color, ModelRc, VecModel};
use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub(super) const PORT: Port = Port {
    kind: "ai",
    schema: crate::widgets::schemas::ai,
    migrate,
    state,
    fill,
    act,
    tick,
    pop_empty: super::never,
    pop_opts: true,
};

/// The ones whose key is an organisation's Admin key.
const ADMIN: [&str; 2] = ["anthropic_admin", "openai_admin"];
/// How often a sign-in under way is looked at.
const POLL: Duration = Duration::from_millis(300);

/// How a provider answered when it was asked as the widget will.
#[derive(Clone, Default)]
struct Said {
    fail: Option<Fail>,
    /// Whose it is.
    account: Option<String>,
    /// Its command-line app is on this PC (true for those without one).
    installed: bool,
}

enum Ask {
    Waiting(Inbox<Said>),
    Said(Said),
}

/// What the AI widget keeps while its editor is open.
struct State {
    es: bool,
    /// The providers listed: `tick` asks each once, and again when its key or sign-in changes.
    list: Vec<String>,
    asked: HashMap<String, Ask>,
    /// Their sign-ins under way, or why the last one failed.
    steps: HashMap<String, Step>,
    /// The one whose sign-in is about to change in its app too (true: signing out), until it's
    /// confirmed.
    sure: Option<(String, bool)>,
    /// The account being put in use; how it went, and which one says it.
    using: Option<(String, Inbox<Switched>)>,
    used: Option<(String, Switched)>,
    /// When one was last switched, here or from the panel: their rows are asked again.
    switched: Option<std::time::SystemTime>,
    /// Whether each one's key is saved, asked once (the key itself never comes back).
    saved: HashMap<String, bool>,
    /// The lists' rows, updated in place (a key being typed stays as the rest changes).
    rows: Rc<VecModel<AiRow>>,
    more: Rc<VecModel<KitItem>>,
    provs: Rc<VecModel<AiProv>>,
}

fn state() -> Box<dyn Any> {
    Box::new(State {
        es: true,
        list: Vec::new(),
        asked: HashMap::new(),
        steps: HashMap::new(),
        sure: None,
        using: None,
        used: None,
        switched: switched(),
        saved: HashMap::new(),
        rows: Rc::new(VecModel::default()),
        more: Rc::new(VecModel::default()),
        provs: Rc::new(VecModel::default()),
    })
}

/// `v` without repeats, in its order.
fn unique<'a>(v: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for s in v {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// The providers "Add provider" offers, with the id each would get: those not listed yet, and
/// another account of those that can have several.
fn others(listed: &[&str]) -> Vec<(&'static Source, String)> {
    SOURCES.iter().copied().filter(|s| s.many() || !listed.contains(&s.id)).map(|s| (s, next_id(s, listed))).collect()
}

/// A logo's fill (widgets/ai.rs `logo_of`'s ink; ui/widgets/ai.slint `Logo` draws the same).
fn tint(ink: f32) -> Brush {
    match ink {
        -3.0 => {
            let stops = [(0x3186ff, 0.0), (0x00b95c, 0.38), (0xfbbc04, 0.66), (0xfc413d, 1.0)];
            Brush::LinearGradient(LinearGradientBrush::new(90.0, stops.map(|(c, position)| GradientStop { color: rgb(c), position })))
        }
        c if c < 0.0 => rgb(0xf2f3f6).into(), // Kit.text
        c => rgb(c as u32).into(),
    }
}

fn rgb(c: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | c)
}

/// What signing in to it takes, under its name in "Add provider".
fn hint(s: &Source, es: bool) -> String {
    let t = tr(es);
    match (s.id, &s.auth) {
        ("claude_local", _) => t("Tokens counted from Claude Code's logs", "Tokens contados de los registros de Claude Code").into(),
        ("gemini", _) => t("Workspace and Code Assist accounts", "Cuentas de Workspace y Code Assist").into(),
        (_, Auth::App(a)) => t("With {app}'s sign-in", "Con la sesión de {app}").replace("{app}", a),
        (_, Auth::Cli(_) | Auth::GitHub) => t("Sign in from here", "Inicia sesión desde aquí").into(),
        (id, Auth::Key(_)) if ADMIN.contains(&id) => t("This month's spend · Admin key", "Gasto del mes · clave Admin").into(),
        (_, Auth::Key(_)) => t("With an API key", "Con una clave de API").into(),
    }
}

/// Provider `id`'s line: how it's doing and what can be done about it. (Its place in the list and
/// whether it's shown are `fill`'s.) `sure`: it asks before changing the app's own sign-in.
fn row(id: &str, said: Option<&Said>, step: Option<&Step>, sure: bool, saved: bool, es: bool) -> AiRow {
    let t = tr(es);
    let (logo, ink) = logo_of(id);
    let mut r = AiRow { src: id.into(), name: long_name(id, es).into(), icon: logo.into(), tint: tint(ink), ..Default::default() };
    let Some(src) = source(id) else {
        r.note = fail_text(id, Fail::SignedOut, es).into();
        r.warn = true;
        return r;
    };
    let app = if let Auth::Cli(c) = src.auth { c.app } else { "GitHub" };
    let installed = said.is_none_or(|s| s.installed);
    // A 429 is a provider that knows us, and is asked too often.
    let fail = said.and_then(|s| s.fail).filter(|f| *f != Fail::Http(429));
    r.account = said.and_then(|s| s.account.as_deref()).unwrap_or_default().into();
    r.good = said.is_some() && fail.is_none();
    r.state = match fail {
        _ if said.is_none() => t("Checking…", "Comprobando…"),
        None => t("Connected", "Conectado"),
        Some(Fail::SignedOut | Fail::Expired) => t("Signed out", "Sin sesión"),
        Some(Fail::NoKey) => t("Key missing", "Falta la clave"),
        Some(_) => t("No data", "Sin datos"),
    }
    .into();
    if let Some(f) = fail {
        r.note = fail_text(id, f, es).into();
        r.warn = true;
    }
    match &src.auth {
        Auth::App(app) => {
            if r.good && id != "claude_local" {
                r.note = t("The account is {app}'s: change it there", "La cuenta es la de {app}: cámbiala allí").replace("{app}", app).into();
            }
        }
        Auth::Key(_) => {
            r.key = if ADMIN.contains(&id) { 2 } else { 1 };
            r.saved = saved;
            if !saved {
                r.note = t("Stored in Windows Credential Manager. Only its last 4 characters are shown", "Se guarda en el Administrador de credenciales de Windows. Solo se muestran sus 4 últimos caracteres").into();
                r.warn = false;
                r.button = t("Get a key", "Conseguir clave").into();
            }
        }
        Auth::Cli(_) | Auth::GitHub => {
            // Signed out: the button says it all.
            if fail == Some(Fail::SignedOut) {
                r.note = if installed { String::new() } else { t("{app} is missing: winget installs it", "Falta {app}: se instala con winget").replace("{app}", app) }.into();
                r.warn = false;
            }
            if matches!(fail, Some(Fail::SignedOut | Fail::Expired)) {
                r.button = if installed { t("Sign in", "Iniciar sesión") } else { t("Install and sign in", "Instalar e iniciar sesión") }.into();
            } else if said.is_some() {
                r.button = t("Switch account", "Cambiar de cuenta").into();
            }
            // GitHub's: the one Copilot's plugin keeps isn't ours to end.
            if said.is_some() && fail != Some(Fail::SignedOut) && (saved || matches!(src.auth, Auth::Cli(_))) {
                r.out = t("Sign out", "Cerrar sesión").into();
            }
        }
    }
    if sure {
        r.note = t("This sign-in is {app}'s on this PC: it changes there too", "Esta sesión es la de {app} en este PC: también cambiará allí").replace("{app}", app).into();
        r.warn = true;
        r.button = t("Continue", "Continuar").into();
        r.out = Default::default();
        r.cancel = true;
        return r;
    }
    let Some(step) = step else { return r };
    if *step == Step::Failed(Why::Stays) {
        r.note = t("Couldn't sign out: do it in {app}", "No se pudo cerrar la sesión: ciérrala en {app}").replace("{app}", app).into();
        r.warn = true;
        return r;
    }
    r.account = Default::default();
    r.out = Default::default();
    r.good = false;
    r.warn = false;
    r.state = t("Signing in…", "Iniciando sesión…").into();
    r.button = Default::default();
    r.cancel = true;
    if *step == Step::Leaving {
        r.state = t("Signing out…", "Cerrando sesión…").into();
        r.note = Default::default();
        r.cancel = false;
        return r;
    }
    let note = match step {
        Step::Installing => t("Installing {app}: it can take a few minutes", "Instalando {app}: puede tardar unos minutos"),
        Step::Starting | Step::Leaving | Step::Done => t("Opening the sign-in page…", "Abriendo la página de inicio de sesión…"),
        Step::Checking => t("Checking the code…", "Comprobando el código…"),
        Step::Browser { code, paste, .. } => {
            r.code = code.as_str().into();
            r.paste = *paste;
            r.button = if code.is_empty() { t("Open the page again", "Abrir la página otra vez") } else { t("Copy code and open", "Copiar código y abrir") }.into();
            if !code.is_empty() {
                t("Enter this code on GitHub's page", "Escribe este código en la página de GitHub")
            } else if *paste {
                t("Sign in on the page that opened. If it gives you a code, paste it here", "Inicia sesión en la página que se ha abierto. Si te da un código, pégalo aquí")
            } else {
                t("Finish on the page that opened", "Termina en la página que se ha abierto")
            }
        }
        Step::Failed(why) => {
            r.cancel = false;
            r.warn = true;
            r.state = t("Signed out", "Sin sesión").into();
            r.button = t("Try again", "Reintentar").into();
            match why {
                Why::Install => t("{app} couldn't be installed", "No se pudo instalar {app}"),
                Why::Stays => "",
                Why::Code => t("That code isn't valid: try again and paste the one from the page that opens", "Ese código no vale: reintenta y pega el de la página que se abra"),
                Why::Late => t("The sign-in wasn't finished in time", "El inicio de sesión no se terminó a tiempo"),
                Why::Said(s) if s.is_empty() => t("Couldn't sign in", "No se pudo iniciar sesión"),
                Why::Said(s) => {
                    r.note = format!("{}: {s}", t("Couldn't sign in", "No se pudo iniciar sesión")).into();
                    return r;
                }
            }
        }
    };
    r.note = note.replace("{app}", app).into();
    r
}

/// Its line `r`, with several accounts its app could use: whether it's the one, the button that
/// makes it so (`going`: pressed), and how that `went`.
fn in_use(r: &mut AiRow, fail: Option<Fail>, listed: &[&str], going: bool, went: Option<&Switched>, es: bool) {
    let t = tr(es);
    match role(&r.src, fail, listed) {
        Some(Role::InUse) if r.good => r.state = t("In use", "En uso").into(),
        Some(Role::Usable) if going => {
            r.state = t("Switching…", "Cambiando…").into();
            (r.good, r.button, r.out) = (false, Default::default(), Default::default());
        }
        // Instead of the button to sign in there with another: side by side they read the same.
        Some(Role::Usable) => (r.switch_to, r.button) = (t("Use this account", "Usar esta cuenta").into(), Default::default()),
        _ => {}
    }
    if let Some(w) = went {
        r.note = used_text(&r.src, w, es).into();
        r.warn = *w != Ok(None);
    }
}

/// This provider shows what is left.
fn is_left(l: &Opts, src: &str) -> bool {
    (l.str("emphasis") == "remaining") != l.strings("flip").contains(&src)
}

/// Whose "% used / % left" a look decides: the configured providers
/// it shows, once each.
fn emph_of<'a>(sources: &[&'a str], hide: &[&str]) -> Vec<&'a str> {
    unique(sources.iter().copied().filter(|s| !hide.contains(s)))
}

/// Which "Show" is picked for all of them: 0 used, 1 left, -1 some each way.
fn emphasis(l: &Opts, all: &[&str]) -> i32 {
    let left = all.iter().filter(|s| is_left(l, s)).count();
    match left {
        _ if all.is_empty() => l.pick("emphasis") as i32,
        0 => 0,
        n if n == all.len() => 1,
        _ => -1,
    }
}

/// A look's options for providers `all`.
fn look(l: &Opts, all: &[&str]) -> AiLook {
    AiLook {
        emphasis: emphasis(l, all),
        show_logo: l.flag("showLogo"),
        show_names: l.flag("showNames"),
        show_pct: l.flag("showPct"),
        show_reset: l.flag("showReset"),
        reset_style: l.pick("resetStyle") as i32,
        meters: l.pick("meters") as i32,
        color: l.pick("color") as i32,
        warn_at: l.num("warnAt"),
        crit_at: l.num("critAt"),
    }
}

fn fill(ui: &QuickSheet, o: &Opts, _raw: &Value, es: bool, st: &mut dyn Any) {
    let Some(st) = st.downcast_mut::<State>() else { return };
    st.es = es;
    let h = o.obj("hover");
    let sources = o.strings("sources");
    st.list = sources.iter().map(|s| (*s).to_owned()).collect();
    let hide = o.strings("hide");
    let pop_hide = h.strings("hide");
    let last = sources.len().checked_sub(1);
    let mut rows = Vec::with_capacity(sources.len());
    for (i, s) in sources.iter().enumerate() {
        let saved = *st.saved.entry((*s).to_owned()).or_insert_with(|| source(s).is_some_and(|x| matches!(x.auth, Auth::Key(_) | Auth::GitHub)) && secret_has((*s).to_owned()));
        let said = if let Some(Ask::Said(x)) = st.asked.get(*s) { Some(x) } else { None };
        let sure = st.sure.as_ref().is_some_and(|x| x.0 == *s);
        let mut r = row(s, said, st.steps.get(*s), sure, saved, es);
        if said.is_some() && !sure && !st.steps.contains_key(*s) {
            let going = st.using.as_ref().is_some_and(|u| u.0 == *s);
            let went = st.used.as_ref().filter(|u| u.0 == *s).map(|u| &u.1);
            in_use(&mut r, said.and_then(|x| x.fail), &sources, going, went, es);
        }
        rows.push(AiRow { shown: !hide.contains(s), first: i == 0, last: Some(i) == last, ..r });
    }
    sync(&st.rows, rows);
    let t = tr(es);
    let item = |(s, id): (&'static Source, String)| {
        let (logo, ink) = logo_of(s.id);
        KitItem {
            label: long_name(s.id, es).into(),
            hint: if own(&id) { t("Another account", "Otra cuenta").into() } else { hint(s, es).into() },
            group: if s.plan { t("Plans and apps", "Planes y apps") } else { t("API spend and balance", "Gasto y saldo de API") }.into(),
            icon: logo.into(),
            tint: tint(ink),
            evenodd: true,
            ..Default::default()
        }
    };
    sync(&st.more, others(&sources).into_iter().map(item).collect());
    let provs = unique(sources.iter().copied()).into_iter().map(|s| AiProv { src: s.into(), name: long_name(s, es).into(), on: !pop_hide.contains(&s) });
    sync(&st.provs, provs.collect());
    ui.set_ai(AiData {
        rows: ModelRc::from(st.rows.clone()),
        more: ModelRc::from(st.more.clone()),
        format: o.pick("format") as i32,
        card: look(o, &emph_of(&sources, &hide)),
        provs: ModelRc::from(st.provs.clone()),
        pop_style: h.pick("style") as i32,
        pop_emphasis: h.pick("emphasis") as i32,
        pop_meters: h.pick("meters") as i32,
        pop_reset: h.pick("resetStyle") as i32,
        pop_color: h.pick("color") as i32,
        account: h.flag("account"),
        width: h.num("width"),
    });
}

/// Ask provider `id` on its own thread, as the widget will (what it said lately is kept: opening
/// the editor doesn't ask twice).
fn ask(id: &str) -> Ask {
    // Tests don't read this PC's accounts.
    if cfg!(test) {
        return Ask::Said(Said { installed: true, ..Said::default() });
    }
    let (inbox, id) = (Inbox::new(), id.to_owned());
    let to = inbox.clone();
    std::thread::spawn(move || {
        let installed = source(&id).is_none_or(|s| if let Auth::Cli(c) = s.auth { c.installed() } else { true });
        let p = ai_usage(vec![id]).pop();
        to.put(Said { fail: p.as_ref().and_then(|p| p.error), account: p.and_then(|p| p.account), installed });
    });
    Ask::Waiting(inbox)
}

/// The providers' answers, those not asked yet, and their sign-ins under way.
fn tick(st: &mut dyn Any, now: Instant) -> (bool, Option<Instant>) {
    let Some(State { list, asked, steps, saved, using, used, switched: last, .. }) = st.downcast_mut::<State>() else { return (false, None) };
    let (mut refill, mut busy) = (false, false);
    if let Some((id, r)) = using.as_ref().and_then(|(id, inbox)| Some((id.clone(), inbox.take()?))) {
        *used = Some((told_at(&id, &r, list).into(), r));
        *using = None;
        refill = true;
    }
    if using.is_none() && switched() != *last {
        *last = switched();
        asked.retain(|id, _| !switches(id));
    }
    for id in list.iter() {
        match login::step(id) {
            Some(Step::Done) => {
                login::clear(id);
                steps.remove(id);
                saved.remove(id);
                asked.remove(id);
                refill = true;
            }
            Some(s) => {
                if matches!(s, Step::Failed(_)) {
                    login::clear(id); // said here, once
                } else {
                    busy = true;
                }
                if steps.get(id) != Some(&s) {
                    steps.insert(id.clone(), s);
                    refill = true;
                }
            }
            // Cancelled.
            None if steps.get(id).is_some_and(|s| !matches!(s, Step::Failed(_))) => {
                steps.remove(id);
                refill = true;
            }
            None => {}
        }
        match asked.get(id) {
            None => {
                asked.insert(id.clone(), ask(id));
                refill = true;
            }
            Some(Ask::Waiting(inbox)) => {
                if let Some(s) = inbox.take() {
                    asked.insert(id.clone(), Ask::Said(s));
                    refill = true;
                }
            }
            Some(Ask::Said(_)) => {}
        }
    }
    (refill, busy.then(|| now + POLL))
}

/// A string list option, owned.
fn owned(l: &Opts, k: &str) -> Vec<String> {
    l.strings(k).into_iter().map(str::to_owned).collect()
}

/// `Quick.act` (ai.slint):
/// - "add": the `i`th of [`others`]; "move": provider `i` goes `v` (-1 up, 1 down); "remove":
///   provider `i` goes;
/// - "shown": `text` shown (`i` 1) or not in the widget (`v` 0, `hide`) or the panel (`v` 1,
///   `hover.hide`);
/// - "emphasis": one "Show" for all the widget's (`i`: 0 used, 1 left);
/// - "key": provider `i`'s key saved (`v` 1, the key in `text`) or removed (`v` 0): Windows'
///   Credential Manager, not the options (nothing to write);
/// - "use": provider `i`'s account is the one its app uses from now on;
/// - "go": provider `i`'s button ([`go`]); "out": signing out of it; "code": the code its page gave
///   (`text`); "cancel": its sign-in (or what it asked) given up.
fn act(opts: &mut Value, o: &Opts, name: &str, i: i32, v: i32, text: &str, st: &mut dyn Any) -> Option<bool> {
    let st = st.downcast_mut::<State>()?;
    let mut sources = owned(o, "sources");
    let at = usize::try_from(i).ok();
    match name {
        "add" => {
            sources.push(others(&o.strings("sources")).into_iter().nth(at?)?.1);
        }
        "move" => {
            let at = at?;
            let to = at.checked_add_signed(v as isize)?;
            if at >= sources.len() || to >= sources.len() {
                return None;
            }
            sources.swap(at, to);
        }
        "remove" => {
            let at = at?;
            if at >= sources.len() {
                return None;
            }
            login::clear(&sources.remove(at));
        }
        "shown" => {
            let path = if v == 1 { "hover.hide" } else { "hide" };
            let mut hide = if v == 1 { owned(&o.obj("hover"), "hide") } else { owned(o, "hide") };
            match hide.iter().position(|x| x == text) {
                Some(k) if i == 1 => _ = hide.remove(k),
                None if i != 1 => hide.push(text.to_owned()),
                _ => return None,
            }
            super::set_path(opts, path, json!(hide));
            return Some(true);
        }
        "emphasis" => {
            super::set_path(opts, "emphasis", json!(if i == 1 { "remaining" } else { "used" }));
            super::set_path(opts, "flip", json!([]));
            return Some(true);
        }
        "key" => {
            let id = sources.get(at?)?;
            source(id).filter(|s| matches!(s.auth, Auth::Key(_)))?;
            let key = (v == 1).then(|| text.trim().to_owned()).filter(|k| !k.is_empty());
            if v == 1 && key.is_none() {
                return None;
            }
            set_secret(id, key, st);
            return None;
        }
        "use" => {
            let id = sources.get(at?)?;
            if st.using.is_none() {
                let (inbox, id) = (Inbox::new(), id.to_owned());
                (st.using, st.used) = (Some((id.clone(), inbox.clone())), None);
                std::thread::spawn(move || inbox.put(switch(&id)));
            }
            return None;
        }
        "go" => {
            go(sources.get(at?)?, st);
            return None;
        }
        "out" => {
            let id = sources.get(at?)?;
            // The app's own: said first.
            if matches!(source(id)?.auth, Auth::Cli(_)) && !own(id) {
                st.sure = Some((id.clone(), true));
            } else {
                out(id, st);
            }
            return None;
        }
        "code" => {
            login::paste(sources.get(at?)?, text);
            return None;
        }
        "cancel" => {
            let src = sources.get(at?)?;
            if st.sure.take().is_some_and(|s| s.0 == *src) {
                return None;
            }
            login::clear(src);
            st.steps.remove(src);
            return None;
        }
        _ => return None,
    }
    super::set_path(opts, "sources", json!(sources));
    Some(true)
}

/// A provider's key saved or removed: it's asked again.
fn set_secret(id: &str, key: Option<String>, st: &mut State) {
    if let Err(e) = secret_set(id.into(), key) {
        eprintln!("quick editor: the {id} key couldn't be saved: {e}");
    }
    st.saved.remove(id);
    st.asked.remove(id);
}

/// A provider's button, whatever it says now ([`row`]): the page where a key is made, the sign-in's
/// page again (with its code copied), going on with what it asked, or signing in (over what there
/// was, to switch accounts: it stays if that isn't finished).
fn go(id: &str, st: &mut State) {
    let Some(src) = source(id) else { return };
    if let Auth::Key(page) = src.auth {
        return login::open(page);
    }
    if let Some(Step::Browser { link, code, .. }) = st.steps.get(id) {
        if !code.is_empty() {
            crate::platform::clipboard_set(code);
        }
        return login::open(link);
    }
    let on = matches!(st.asked.get(id), Some(Ask::Said(s)) if !matches!(s.fail, Some(Fail::SignedOut | Fail::Expired)));
    match st.sure.take().filter(|s| s.0 == id) {
        Some((_, true)) => return out(id, st),
        // The app's own: said first.
        None if on && matches!(src.auth, Auth::Cli(_)) && !own(id) => return st.sure = Some((id.into(), false)),
        _ => {}
    }
    login::start(id);
    st.steps.insert(id.into(), Step::Starting);
}

/// Signing out of provider `id`.
fn out(id: &str, st: &mut State) {
    login::leave(id);
    st.steps.insert(id.into(), Step::Leaving);
}

/// Old saves: v1's switches (`claude`, `codex`, `text`) become `sources`; the widget's old "main"
/// meters are "all" (it draws up to 3).
fn migrate(v: &mut Value) {
    let truthy = |x: Option<&Value>| match x {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    };
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    let Some(o) = v.as_object_mut() else { return };
    // v1: { claude: boolean, codex: boolean, text: boolean }.
    if !o.get("sources").is_some_and(Value::is_array) && (o.contains_key("claude") || o.contains_key("codex")) {
        let mut sources = Vec::new();
        if truthy(o.get("claude")) {
            sources.push("claude_cli");
        }
        if truthy(o.get("codex")) {
            sources.push("codex_local");
        }
        let names = o.get("text").filter(|t| !t.is_null()).cloned().unwrap_or(Value::Bool(true));
        *o = Map::new();
        o.insert("sources".into(), json!(sources));
        o.insert("showNames".into(), names);
    }
    if o.get("meters").and_then(Value::as_str) == Some("main") {
        o.insert("meters".into(), json!("all"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zlagdock_core::sources::ai::switch::Stuck;

    fn migrated(mut v: Value) -> Value {
        migrate(&mut v);
        let once = v.clone();
        migrate(&mut v);
        assert_eq!(v, once, "a second pass changes nothing");
        v
    }

    fn read(v: &Value) -> Opts<'static> {
        crate::widgets::schemas::ai().read(v)
    }

    #[test]
    fn v1_switches() {
        let v = migrated(json!({"claude": true, "codex": 0, "text": false, "pop": false}));
        assert_eq!(v["sources"], json!(["claude_cli"]));
        assert_eq!(v["showNames"], json!(false));
        // As the old Settings did: v1's object is replaced whole.
        assert!(v.get("pop").is_none() && v.get("claude").is_none());
        assert_eq!(migrated(json!({"codex": true}))["showNames"], json!(true));
    }

    #[test]
    fn nothing_saved_is_the_defaults() {
        let v = migrated(json!(null));
        let o = read(&v);
        assert_eq!(o.strings("sources"), ["claude_cli", "codex_local"]);
        assert_eq!((o.str("emphasis"), o.obj("hover").str("emphasis")), ("used", "remaining"));
    }

    #[test]
    fn providers_are_edited_as_settings() {
        let mut v = json!({"sources": ["claude_cli", "codex_local"]});
        let run = |v: &mut Value, name: &str, i: i32, n: i32, text: &str| {
            let o = read(&v.clone());
            let mut st = state();
            act(v, &o, name, i, n, text, st.as_mut())
        };
        // The list's fourth: another Claude, its estimate, another Codex, Cursor.
        assert_eq!(run(&mut v, "add", 3, 0, ""), Some(true));
        assert_eq!(v["sources"], json!(["claude_cli", "codex_local", "cursor"]));
        assert_eq!(run(&mut v, "add", SOURCES.len() as i32, 0, ""), None);
        run(&mut v, "move", 2, -1, "");
        assert_eq!(v["sources"], json!(["claude_cli", "cursor", "codex_local"]));
        assert_eq!(run(&mut v, "move", 0, -1, ""), None);
        run(&mut v, "remove", 0, 0, "");
        assert_eq!(v["sources"], json!(["cursor", "codex_local"]));
        run(&mut v, "shown", 0, 0, "cursor");
        run(&mut v, "shown", 0, 1, "codex_local");
        assert_eq!((&v["hide"], &v["hover"]["hide"]), (&json!(["cursor"]), &json!(["codex_local"])));
        run(&mut v, "shown", 1, 0, "cursor");
        assert_eq!(v["hide"], json!([]));
        // It signs in with its app: it has no key.
        assert_eq!(run(&mut v, "key", 0, 1, "sk-test"), None);
        // Codex again (the list's third: Claude, its estimate, another Codex): its own account.
        run(&mut v, "add", 2, 0, "");
        assert_eq!(v["sources"], json!(["cursor", "codex_local", "codex_local#2"]));
    }

    /// Saved when each provider had its own: neither is picked, and picking one is for all.
    #[test]
    fn one_show_for_all() {
        let mut v = json!({"sources": ["claude_cli", "codex_local"], "flip": ["codex_local"]});
        let all = ["claude_cli", "codex_local"];
        assert_eq!(emphasis(&read(&v), &all), -1);
        let o = read(&v);
        act(&mut v, &o, "emphasis", 1, 0, "", state().as_mut());
        assert_eq!((&v["emphasis"], &v["flip"], emphasis(&read(&v), &all)), (&json!("remaining"), &json!([]), 1));
    }

    #[test]
    fn what_a_provider_needs() {
        let said = |fail, installed| Some(Said { fail, installed, account: Some("jane@example.com".into()) });
        let row = |id, s: Option<Said>, step: Option<Step>, saved| row(id, s.as_ref(), step.as_ref(), false, saved, true);
        let is = |r: &AiRow, state: &str, button: &str| assert_eq!((r.state.as_str(), r.button.as_str()), (state, button));
        is(&row("cursor", None, None, false), "Comprobando…", "");
        let r = row("cursor", said(Some(Fail::SignedOut), true), None, false);
        is(&r, "Sin sesión", "");
        assert!(r.warn && r.note.contains("Cursor"));
        // Its app is missing: installed too.
        is(&row("antigravity", said(Some(Fail::SignedOut), true), None, false), "Sin sesión", "Iniciar sesión");
        let r = row("antigravity", said(Some(Fail::SignedOut), false), None, false);
        is(&r, "Sin sesión", "Instalar e iniciar sesión");
        assert!(!r.warn && r.note.contains("Antigravity CLI"));
        let r = row("antigravity", said(None, true), None, false);
        is(&r, "Conectado", "Cambiar de cuenta");
        assert_eq!((r.account.as_str(), r.out.as_str()), ("jane@example.com", "Cerrar sesión"));
        // An expired one can be left too; Cursor's is changed in Cursor.
        assert_eq!(row("claude_cli#2", said(Some(Fail::Expired), true), None, false).out, "Cerrar sesión");
        let r = row("cursor", said(None, true), None, false);
        assert!(r.button.is_empty() && r.out.is_empty() && r.note.contains("Cursor") && !r.warn);
        let r = row("antigravity", said(None, true), Some(Step::Leaving), false);
        is(&r, "Cerrando sesión…", "");
        assert!(!r.cancel && r.out.is_empty());
        let r = row("antigravity", said(None, true), Some(Step::Failed(Why::Stays)), false);
        is(&r, "Conectado", "Cambiar de cuenta");
        assert!(r.warn && r.note.contains("Antigravity CLI"));
        // Asked too often is still connected.
        assert!(row("antigravity", said(Some(Fail::Http(429)), true), None, false).good);
        // Its page gives a code to paste; GitHub's takes one.
        let page = |code: &str, paste| Some(Step::Browser { link: "https://x.y".into(), code: code.into(), paste });
        let r = row("antigravity", said(Some(Fail::SignedOut), true), page("", true), false);
        assert!(r.paste && r.cancel && r.code.is_empty());
        let r = row("copilot", said(Some(Fail::SignedOut), true), page("AB-12", false), false);
        assert!(!r.paste && r.code == "AB-12");
        let r = row("copilot", said(None, true), None, true);
        is(&r, "Conectado", "Cambiar de cuenta");
        assert_eq!(r.out, "Cerrar sesión");
        // Its plugin's: not ours to end.
        assert!(row("copilot", said(None, true), None, false).out.is_empty());
        let r = row("claude_cli", said(Some(Fail::SignedOut), true), Some(Step::Failed(Why::Said("no luck".into()))), false);
        is(&r, "Sin sesión", "Reintentar");
        assert!(r.warn && !r.cancel && r.note.ends_with("no luck"));
        // Keys: an API's Admin one, a normal one, one turned down.
        let r = row("openai_admin", said(Some(Fail::NoKey), true), None, false);
        is(&r, "Falta la clave", "Conseguir clave");
        assert_eq!((r.key, r.warn), (2, false));
        let r = row("openrouter", said(Some(Fail::Rejected), true), None, true);
        is(&r, "Sin datos", "");
        assert!(r.key == 1 && r.saved && r.warn);
        // One an older or newer version had.
        assert!(row("gone", None, None, false).warn);
    }

    /// The app's own sign-in is only changed once that's been said.
    #[test]
    fn it_asks_before_its_app_is_signed_out() {
        let mut v = json!({"sources": ["claude_cli", "claude_cli#2"]});
        let mut s = state();
        let mut run = |name: &str, i: i32| {
            let o = read(&v.clone());
            assert_eq!(act(&mut v, &o, name, i, 0, "", s.as_mut()), None);
            let st = s.downcast_ref::<State>().unwrap();
            (st.sure.clone(), st.steps.len())
        };
        assert_eq!(run("out", 0), (Some(("claude_cli".into(), true)), 0));
        assert_eq!(run("cancel", 0), (None, 0));
        let r = row("claude_cli", Some(&Said { installed: true, ..Said::default() }), None, true, false, true);
        assert!(r.warn && r.cancel && r.out.is_empty() && r.button == "Continuar" && r.note.contains("Claude Code"));
    }

    /// Which account its app uses, the click that changes it, and how that went.
    #[test]
    fn one_account_is_the_one_in_use() {
        let listed = ["claude_cli", "claude_cli#2", "codex_local", "antigravity#2"];
        let row = |id: &str, fail, listed: &[&str], going, went: Option<Switched>| {
            let mut r = row(id, Some(&Said { fail, installed: true, account: None }), None, false, false, true);
            in_use(&mut r, fail, listed, going, went.as_ref(), true);
            (r.state.to_string(), r.switch_to.to_string(), r.note.to_string(), r.warn)
        };
        let is = |id, state: &str, button: &str| {
            let r = row(id, None, &listed, false, None);
            assert_eq!((r.0.as_str(), r.1.as_str()), (state, button), "{id}");
        };
        is("claude_cli", "En uso", "");
        is("claude_cli#2", "Conectado", "Usar esta cuenta");
        let mut r = AiRow { src: "claude_cli#2".into(), button: "Cambiar de cuenta".into(), out: "Cerrar sesión".into(), ..Default::default() };
        in_use(&mut r, None, &listed, false, None, true);
        assert!(r.button.is_empty() && !r.out.is_empty());
        // One account, or an app it can't be done with: nothing to choose.
        is("codex_local", "Conectado", "");
        is("antigravity#2", "Conectado", "");
        // A sign-in that's over would leave the app signed out.
        for f in [Fail::SignedOut, Fail::Expired] {
            assert_eq!(row("claude_cli#2", Some(f), &listed, false, None).1, "");
        }
        assert_eq!(row("claude_cli#2", None, &listed, true, None).0, "Cambiando…");
        // Done: said where it is now, and that a variable is in the way.
        assert_eq!((told_at("claude_cli#2", &Ok(None), &listed), told_at("claude_cli#2", &Err(Stuck::Failed), &listed), told_at("claude_cli#2", &Ok(None), &["claude_cli#2"])), ("claude_cli", "claude_cli#2", "claude_cli#2"));
        let r = row("claude_cli", None, &listed, false, Some(Ok(None)));
        assert!(r.2.contains("Reinicia") && !r.3);
        let r = row("claude_cli", None, &listed, false, Some(Ok(Some("ANTHROPIC_API_KEY"))));
        assert!(r.2.contains("Claude Code") && r.2.contains("ANTHROPIC_API_KEY") && r.3);
        for s in [Stuck::Expired, Stuck::Keyring, Stuck::Failed] {
            let r = row("codex_local#2", None, &listed, false, Some(Err(s)));
            assert!(r.3 && !r.2.is_empty() && !r.2.contains('{'), "{}", r.2);
        }
    }

    #[test]
    fn every_provider_is_offered_once() {
        let all: Vec<_> = others(&["codex_local", "cursor"]).into_iter().map(|s| s.1).collect();
        // Cursor has one sign-in; Codex, as many as wanted.
        assert!(all.len() == SOURCES.len() - 1 && !all.iter().any(|s| s == "cursor" || s == "codex_local") && all.contains(&"codex_local#2".to_string()));
        // Plans first: each group has one header.
        assert!(SOURCES.is_sorted_by_key(|s| !s.plan));
    }
}
