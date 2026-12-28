//! The search in the sidebar: every page's
//! rows and group titles, matched in the language shown. Every typed word must be found (in any
//! order, accents and case aside) in the label, the hint, the group or the page's name; ranked
//! label-prefix, then label word-start, then in the label, then elsewhere; grouped by page.
//! Picking one shows its page and lights the row up (the kit's KitFind), scrolled into view.
//!
//! The labels here are the rows' own texts (ui/settings/<page>.slint): a row is found by its
//! label, so the two change together. Every page is also a result itself (its name and line).
//! What lights nothing of its own (an option of a segmented, a button) lights
//! its group's title ([`E::Part`]); a row the page shows only sometimes lights, while hidden, what
//! shows it ([`E::When`]); a widget type opens the gallery on it ([`E::Kind`]); a tray icon's option
//! opens its editor on it ([`E::Editor`]).
use super::themes::section_name;
use crate::ui::{Cfg, Kit, KitFind, Nav, Search, SearchHit, SettingsUi, Themes, Tray, WidgetsOpts};
use zlagdock_core::presets::{Section, THEMES};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Whether a row is on its page now (it's in a KitFold or an `if`), read from the settings as the
/// page reads them (Cfg): None, it is; else what lights instead (en, es): the row or the group
/// title that shows it.
type Hidden = fn(&SettingsUi) -> Option<(&'static str, &'static str)>;

/// One line of a page's index, in English and Spanish.
enum E {
    /// A group's title: a result itself, and the group of the rows after it.
    Group(&'static str, &'static str),
    /// Rows after it are in no group.
    NoGroup,
    /// Rows after it, to the next group, are folded away under this line (a KitMore: "More
    /// options", "Adjust this style"), which opens to show one.
    More(&'static str, &'static str),
    /// A row: its label and its hint.
    Row(&'static str, &'static str, &'static str, &'static str),
    /// A row (or a group's title) the page shows only sometimes.
    When(Hidden, &'static E),
    /// Something on the page that lights nothing itself (an option of a segmented, a button), as a
    /// row: found, its group's title lights.
    Part(&'static str, &'static str, &'static str, &'static str),
    /// "Add widget": the widget gallery, which it opens; the group of the types after it.
    Gallery(&'static str, &'static str),
    /// A widget type, as a row: found, the gallery opens searched for it.
    Kind(&'static str, &'static str, &'static str, &'static str),
    /// Tray icon (its `traySystem` key, its name): the rows after it, to the next one, are in its
    /// editor, on this tab (tray.slint `Tray.tab`). The last of the page's.
    Editor(&'static str, i32, &'static str, &'static str),
}
use E::*;

/// Setting `k` as the pages read it (Cfg).
fn s(ui: &SettingsUi, k: &str) -> String {
    ui.global::<Cfg>().invoke_read_str(k.into()).to_string()
}
fn b(ui: &SettingsUi, k: &str) -> bool {
    ui.global::<Cfg>().invoke_read_bool(k.into())
}
/// How many items list setting `k` has.
fn n(ui: &SettingsUi, k: &str) -> usize {
    ui.global::<Cfg>().invoke_read_list(k.into()).row_count()
}

// What lights instead of a hidden row: the row or group title that shows it.
const SHAPE: (&str, &str) = ("Shape", "Forma");
const MAGNIFY: (&str, &str) = ("Enlarge icons on hover", "Agrandar iconos al pasar el ratón");
const THUMBS: (&str, &str) = ("Show on hover", "Mostrar al pasar el ratón");
const MENU: (&str, &str) = ("Menu", "Menú");
const FOLDERS: (&str, &str) = ("Folders Z LAG Dock searches", "Carpetas que busca Z LAG Dock");
const CONTENT: (&str, &str) = ("Search inside files", "Buscar dentro de los archivos");
const START_ICON: (&str, &str) = ("Icon", "Icono");
const PANEL: (&str, &str) = ("Panel", "Panel");
const BANNERS: (&str, &str) = ("Notification banners", "Banners de notificación");
const TRAY_SIZES: (&str, &str) = ("Size and layout", "Tamaño y disposición");
const WHEEL: (&str, &str) = ("The wheel changes the volume", "La rueda cambia el volumen");
const CHARMS: (&str, &str) = ("Charms bar", "Barra de accesos");
const TABS: (&str, &str) = ("Use Z LAG Dock's Alt + Tab", "Usar el Alt + Tab de Z LAG Dock");
const OPTIMIZATIONS: (&str, &str) = ("Optimizations", "Optimizaciones");

/// dock.slint: the bubbles only on the centred and spread out shapes.
fn no_bubbles(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "floating") || b(u, "fullWidth")).then_some(SHAPE)
}
/// dock.slint: a bar at the left or right edge has a width, not a height.
fn side(u: &SettingsUi) -> bool {
    matches!(s(u, "position").as_str(), "left" | "right")
}
/// start.slint: Windows' own Start has no search of Z LAG Dock's.
fn windows_start(u: &SettingsUi) -> bool {
    s(u, "startMenu") == "windows"
}
/// start.slint: the rows of Z LAG Dock's own folders (only with one).
fn no_folders(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    if windows_start(u) { Some(MENU) } else { (n(u, "searchFolders") == 0).then_some(FOLDERS) }
}
/// start.slint: the charms, only with their bar on.
fn no_charms(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "charms")).then_some(CHARMS)
}
/// alttab.slint: everything else, only with Z LAG Dock's on.
fn no_tabs(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "altTab")).then_some(TABS)
}
/// hosted.slint: a volume wheel's step, only with that wheel on (the icon's, the panel's).
fn no_wheel(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "traySystem.volume.opts.wheel")).then_some(WHEEL)
}
fn no_panel_wheel(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "traySystem.volume.opts.hover.wheel")).then_some(WHEEL)
}
/// hosted.slint: the volume mixer's rows, only with it on.
fn no_mixer(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "traySystem.volume.opts.hover.apps")).then_some(("Volume mixer", "Mezclador de volumen"))
}
/// hosted.slint: the battery panel's programs, only with their list on.
fn no_programs(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    (!b(u, "traySystem.power.opts.hover.top")).then_some(("Programs using the most CPU", "Programas que más CPU usan"))
}
/// hosted.slint: Bluetooth's device rows, only with a list of them on.
fn no_devices(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    let on = |k: &str| b(u, &format!("traySystem.bluetooth.opts.hover.{k}"));
    (!on("devices") && !on("paired")).then_some(("Connected devices", "Dispositivos conectados"))
}
/// tray.slint: with Do not disturb the bell has no number.
fn dnd_only(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    b(u, "traySystem.notifications.opts.dndOnly").then_some(("When it shows", "Cuándo aparece"))
}
/// tray.slint: out on the bar, keep awake's icon is always there.
fn awake_out(u: &SettingsUi) -> Option<(&'static str, &'static str)> {
    u.global::<Tray>().invoke_read_out("awake".into()).then_some(("Where", "Ubicación"))
}
/// notify.slint: the panel's look, as the page names it.
fn panel(u: &SettingsUi) -> String {
    if s(u, "notifyPanel") == "windows" {
        return "windows".into();
    }
    match s(u, "notifyStyle").as_str() {
        "modern" => "Z LAG Dock".into(),
        k => k.into(),
    }
}

/// Per page (its id), its rows as they appear on it. The Templates page's are the templates
/// themselves ([`entries`]).
const INDEX: &[(&str, &[E])] = &[

    (
        "look",
        &[
            // A custom style's title says so ("Style · Custom"): its first card lights then.
            When(|u| (s(u, "style") == "custom").then_some(("Liquid Glass", "Cristal líquido")), &Group("Style", "Estilo")),
            Row("Liquid Glass", "Cristal líquido", "", ""),
            Row("Clear", "Transparente", "", ""),
            Row("Frosted", "Esmerilado", "", ""),
            Row("Midnight", "Medianoche", "", ""),
            Row("Black", "Negro", "", ""),
            Row("White", "Blanco", "", ""),
            Row(
                "Accent color",
                "Color de énfasis",
                "Open-app dots, highlights, menus and the neon (Adjust this style → Neon)",
                "Puntos de apps abiertas, resaltados, menús y el neón (Ajustar este estilo → Neón)",
            ),
            More("Adjust this style", "Ajustar este estilo"),
            Row("Tint color", "Color del tinte", "", ""),
            Row("Tint opacity", "Opacidad del tinte", "How much the color covers what's behind", "Cuánto tapa el color lo que hay detrás"),
            Row("Blur", "Desenfoque", "", ""),
            Row("Liquid effect", "Efecto líquido", "Bends what's behind at the edges and lights the rim, like a drop. Windows 11; it uses the graphics card a little more", "Curva lo que hay detrás en los bordes e ilumina el filo, como una gota. Windows 11; usa un poco más la gráfica"),
            Row("Background vividness", "Viveza del fondo", "", ""),
            Row("Top highlight", "Brillo superior", "Light along the top edge", "Luz en el borde de arriba"),
            Row("Edge line", "Línea de borde", "The thin 1 px rim", "El filo fino de 1 px"),
            Row("Neon", "Neón", "A glow around the bar in the accent color", "Un brillo alrededor de la barra en el color de énfasis"),
            Group("Windows Explorer", "Explorador de Windows"),
            Row(
                "Windows Explorer transparency",
                "Transparencia del Explorador de Windows",
                "How see-through the taskbar and the shell surfaces are (menus, the notifications panel and banners). The icons stay sharp, and where the background is fully transparent, clicks pass through to the windows behind. Also called shell transparency.",
                "Qué tan transparentes son la barra de tareas y las superficies del shell (menús, el panel de notificaciones y los banners). Los íconos se mantienen nítidos y, donde el fondo es totalmente transparente, los clics pasan a las ventanas detrás. También llamada transparencia del shell.",
            ),
            Group("Menus and panels", "Menús y paneles"),
            Row(
                "Opacity",
                "Opacidad",
                "Menus, window thumbnails, the notifications panel and the widget and tray panels. Their corners follow the bar's.",
                "Los menús, las miniaturas de ventanas, el panel de notificaciones y los paneles de widgets y de la bandeja. Sus esquinas siguen a las de la barra.",
            ),
        ],
    ),
    (
        "icons",
        &[
            Row("Global look", "Aspecto global", "Every app you don't give a look of its own takes it.", "Lo toman todas las apps a las que no des un aspecto propio."),
            Group("Customized", "Personalizadas"),
            Group("Add an app", "Añadir una app"),
            Part("On the bar", "En la barra", "", ""),
            Part("Open now", "Abiertas ahora", "", ""),
            Part("All apps", "Todas las apps", "", ""),
            Row("From a file", "Desde un archivo", "Any program (.exe) or shortcut (.lnk), even one Start doesn't list.", "Cualquier programa (.exe) o acceso directo (.lnk), aunque Inicio no lo liste."),
        ],
    ),
    (
        "dock",
        &[
            Group("Designs", "Diseños"),
            Row("Bar", "Barra", "", ""),
            Row("Dock", "Dock", "", ""),
            Row("Minimal", "Mínimo", "", ""),
            Row("Islands", "Islands", "", ""),
            Group("Layout", "Disposición"),
            Row("Lock the bar", "Bloquear la barra", "Unlocked, drag a widget or a bubble along the bar to move it", "Desbloqueada, arrastra un widget o una burbuja por la barra para moverlos"),
            Row("Position", "Posición", "", ""),
            Row("Automatically hide the bar", "Ocultar automáticamente la barra", "It comes back when you take the pointer to its edge of the screen", "Vuelve al llevar el puntero a su borde de la pantalla"),
            When(|u| (s(u, "hideMode") != "auto").then_some(("Automatically hide the bar", "Ocultar automáticamente la barra")), &Row("Also over full screen apps", "También sobre las apps a pantalla completa", "Videos, the browser with F11 and games", "Vídeos, el navegador con F11 y juegos")),
            Row("Shape", "Forma", "Like the Windows taskbar: side to side, no margins or corners", "Como la barra de Windows: de lado a lado, sin márgenes ni esquinas"),
            Row("Line after Start", "Línea tras Inicio", "Separates the Start button from the apps", "Separa el botón Inicio de las apps"),
            Row("Open apps", "Apps abiertas", "Not available while the magnifier is on", "No disponible con la lupa activada"),
            Row("Show desktop", "Mostrar escritorio", "A strip at the end of the bar, as in Windows: click it to minimize everything.", "Una franja al final de la barra, como en Windows: al pulsarla se minimiza todo."),
            Row("Icon size", "Tamaño de los iconos", "", ""),
            // One row, named for the bar's direction.
            When(|u| side(u).then_some(("Bar width", "Ancho de la barra")), &Row("Bar height", "Alto de la barra", "Icons keep their size", "Los iconos mantienen su tamaño")),
            When(|u| (!side(u)).then_some(("Bar height", "Alto de la barra")), &Row("Bar width", "Ancho de la barra", "Icons keep their size", "Los iconos mantienen su tamaño")),
            Row("Corners", "Esquinas", "The edge-to-edge bar is always square", "La barra pegada siempre es recta"),
            When(no_bubbles, &Group("Bubbles", "Burbujas")),
            When(no_bubbles, &Row("Start apart", "Inicio aparte", "The Start button in its own bubble", "El botón Inicio en su propia burbuja")),
            When(no_bubbles, &Row("Tray and clock apart", "Bandeja y reloj aparte", "", "")),
            Group("When pointing", "Al pasar el ratón"),
            Row("Enlarge icons on hover", "Agrandar iconos al pasar el ratón", "Magnification", "Efecto lupa"),
            When(|u| (!b(u, "magnify")).then_some(MAGNIFY), &Row("Magnify size", "Tamaño de la lupa", "", "")),
            // Not with the magnifier, nor with Windows 8.1's boxes (Open apps: Box).
            When(
                |u| if b(u, "magnify") { Some(MAGNIFY) } else { (s(u, "indicator") == "flat").then_some(("Open apps", "Apps abiertas")) },
                &Row("Highlight", "Resaltado", "Button: the app under the pointer lights up like on Windows 7", "Botón: la app bajo el ratón se ilumina como en Windows 7"),
            ),
            Row("Name on hover", "Nombre al pasar", "", ""),
            Group("Thumbnails", "Miniaturas"),
            Row("Show on hover", "Mostrar al pasar el ratón", "Rest the pointer on an open app to see its windows", "Deja el ratón sobre una app abierta para ver sus ventanas"),
            When(|u| (!b(u, "previews")).then_some(THUMBS), &Row("Wait before showing", "Espera antes de mostrarlas", "", "")),
            When(|u| (!b(u, "previews")).then_some(THUMBS), &Row("Peek", "Vistazo", "Pointing at a thumbnail shows that window and fades the rest", "Al pasar por una miniatura se ve esa ventana entera y el resto se atenúa")),
            When(
                |u| (!b(u, "previews")).then_some(THUMBS),
                &Row(
                    "Media controls",
                    "Controles multimedia",
                    "Previous, play or pause and next under apps that are playing something",
                    "Anterior, reproducir o pausar y siguiente bajo las apps que reproducen algo",
                ),
            ),
            When(
                |u| (!b(u, "previews")).then_some(THUMBS),
                &Row("Volume", "Volumen", "A slider for each app with sound, like the Volume mixer's", "Un control deslizante para cada app con sonido, como el del Mezclador de volumen"),
            ),
            Group("Space and wheel on what's playing", "Espacio y rueda sobre lo que suena"),
            Row(
                "Space plays or pauses",
                "Espacio reproduce o pausa",
                "Only while the pointer is over it; anywhere else Space types as always",
                "Solo con el ratón encima; en el resto, Espacio escribe como siempre",
            ),
            Row("The wheel changes the volume", "La rueda cambia el volumen", "That app's own volume, as in the Volume mixer. With its thumbnail open, over its icon on the bar too", "El volumen de esa app, como en el Mezclador de volumen. Con su miniatura abierta, también sobre su icono en la barra"),
            Group("Keyboard", "Teclado"),
            Row("Win + 1 to Win + 0 open the bar's apps", "Win + 1 a Win + 0 abren las apps de la barra", "In their order on the bar. Off, they open what's pinned to the Windows taskbar", "En su orden en la barra. Desactivado, abren lo anclado en la barra de tareas de Windows"),
            Group("Context menu", "Menú contextual"),
            Row("End task", "Finalizar tarea", "Closes the app without asking", "Cierra la app sin preguntar"),
            Row("Properties", "Propiedades", "", ""),
            Group("Several screens", "Varias pantallas"),
            Row("Show the bar on", "Mostrar la barra en", "", ""),
            Row("Each screen, its own windows", "Cada pantalla, sus ventanas", "Pinned apps show on all", "Las apps ancladas salen en todas"),
        ],
    ),
    (
        "folders",
        &[
            Group("Look", "Aspecto"),
            Row("Grid", "Cuadrícula", "", ""),
            Row("Stack", "Pila", "", ""),
            Row("Fan", "Abanico", "", ""),
            Row("Icon", "Icono", "", ""),
            Row("Show the number of apps", "Mostrar el número de apps", "", ""),
            Row("Open apps", "Apps abiertas", "", ""),
            Group("Opening", "Apertura"),
            Row("Opens", "Dónde se abre", "", ""),
            Row("Open when pointed at", "Abrir al pasar el ratón", "", ""),
            Row("One folder open at a time", "Solo una carpeta abierta a la vez", "", ""),
            Row("Close when an app is opened", "Cerrar al abrir una app", "", ""),
            Group("Your folders", "Tus carpetas"),
            Part("New folder", "Nueva carpeta", "", ""),
        ],
    ),
    (
        "start",
        &[
            Group("Menu", "Menú"),
            Row("Windows", "Windows", "", ""),
            Row("Windows 7", "Windows 7", "", ""),
            Row("Windows 8.1", "Windows 8.1", "", ""),
            Row("Windows 10", "Windows 10", "", ""),
            Row("Grid", "Cuadrícula", "", ""),
            Row("Full screen", "Pantalla completa", "", ""),
            Row("Quick search", "Búsqueda rápida", "", ""),
            Row("Dashboard", "Tablero", "", ""),
            Row("Blocks", "Bloques", "", ""),
            Row("Side panel", "Panel lateral", "", ""),
            // Only the menus that are a box over the bar, and the side panel but beside a bar at a side.
            When(|u| (!(matches!(s(u, "startMenu").as_str(), "classic" | "win10" | "grid" | "board" | "bento") || s(u, "startMenu") == "side" && !matches!(s(u, "position").as_str(), "left" | "right"))).then_some(MENU), &Row("Where it opens", "Dónde se abre", "", "")),
            // Only the menus that have a most used list.
            When(
                |u| (matches!(s(u, "startMenu").as_str(), "windows" | "full" | "bento")).then_some(MENU),
                &Row("Show most used apps", "Mostrar las aplicaciones más usadas", "", ""),
            ),
            When(|u| windows_start(u).then_some(MENU), &Row("Show recently added apps", "Mostrar aplicaciones agregadas recientemente", "", "")),
            When(|u| (s(u, "startMenu") != "board").then_some(MENU), &Row("Show recent files", "Mostrar archivos recientes", "", "")),
            // Z LAG Dock's own menus' search: Windows' Start has its own.
            When(|u| windows_start(u).then_some(MENU), &Group("Start search", "Búsqueda")),
            When(
                |u| windows_start(u).then_some(MENU),
                &Row(
                    "Search with the Windows index",
                    "Buscar con el índice de Windows",
                    "What Windows indexes: your user folders and any you add in Settings > Privacy & security > Searching Windows.",
                    "Lo que Windows indexa: tus carpetas de usuario y las que añadas en Configuración > Privacidad y seguridad > Buscar en Windows.",
                ),
            ),
            When(
                |u| windows_start(u).then_some(MENU),
                &Row(
                    "Folders Z LAG Dock searches",
                    "Carpetas que busca Z LAG Dock",
                    "Z LAG Dock reads them itself, even if Windows doesn't index them, and keeps up as their files change.",
                    "Z LAG Dock las lee por su cuenta, aunque Windows no las indexe, y se actualizan solas cuando cambian sus archivos.",
                ),
            ),
            When(
                no_folders,
                &Row(
                    "Leave out",
                    "Excluir",
                    "Names or paths in Z LAG Dock's folders, separated by commas; * matches anything (*.tmp).",
                    "Nombres o rutas de las carpetas de Z LAG Dock, separados por comas; * vale por cualquier texto (*.tmp).",
                ),
            ),
            When(no_folders, &Row("Include hidden and system files", "Incluir archivos ocultos y del sistema", "", "")),
            When(|u| windows_start(u).then_some(MENU), &Row("Search inside files", "Buscar dentro de los archivos", "", "")),
            When(|u| if windows_start(u) { Some(MENU) } else { (!b(u, "searchContent")).then_some(CONTENT) }, &Row("Prefix", "Prefijo", "", "")),
            When(
                |u| no_folders(u).or_else(|| (!b(u, "searchContent")).then_some(CONTENT)),
                &Row("Largest file to read", "Tamaño máximo por archivo", "In Z LAG Dock's folders; Windows' index already read its own.", "En las carpetas de Z LAG Dock; el índice de Windows ya leyó las suyas."),
            ),
            Group("Button", "Botón"),
            Row("Icon", "Icono", "Pick one, or + for your own image (PNG, SVG, JPG…)", "Elige uno, o + para usar tu propia imagen (PNG, SVG, JPG…)"),
            // Z LAG Dock's icon and your own image keep their colors.
            When(|u| matches!(s(u, "startIcon").as_str(), "Z LAG Dock" | "custom").then_some(START_ICON), &Row("Icon color", "Color del icono", "", "")),
            // Its group has no title: its first row is what lights.
            Group("Charms bar", "Barra de accesos"),
            When(no_charms, &Row("Search", "Buscar", "Opens Windows' search.", "Abre la búsqueda de Windows.")),
            When(no_charms, &Row("Start", "Inicio", "", "")),
            When(no_charms, &Row("Devices", "Dispositivos", "Opens Bluetooth & devices in Windows' Settings.", "Abre Bluetooth y dispositivos, en la Configuración de Windows.")),
            When(no_charms, &Row("Settings", "Configuración", "", "")),
        ],
    ),
    (
        "widgets",
        &[
            NoGroup,
            Row(
                "Open panels only on click",
                "Abrir los paneles solo al hacer clic",
                "Not when pointing at them. The tray's panels too; it replaces what a click on each widget did.",
                "No al pasar el ratón. También los de la bandeja; sustituye lo que hacía el clic en cada widget.",
            ),
            // The list's sections, while they hold widgets.
            Row("In bubbles", "En burbujas", "", ""),
            Row("Before Start", "Antes de Inicio", "", ""),
            Row("After the apps", "Después de las apps", "", ""),
            Row("In the tray", "En la bandeja", "", ""),
            Gallery("Add widget", "Añadir widget"),
            Kind("AI usage", "Uso de IA", "Plan limits, spend and balance of more than 40 AI providers", "Límites, gasto y saldo de más de 40 proveedores de IA"),
            Kind("Clock", "Reloj", "Time and date, with an optional second time zone", "Hora y fecha, con una segunda zona horaria opcional"),
            Kind("Now playing", "Reproduciendo", "What's playing in Spotify, your browser or any media app, with controls", "Lo que suena en Spotify, el navegador o cualquier app, con controles"),
            Kind("Weather", "Tiempo", "Current weather and the next hours (Open-Meteo)", "El tiempo actual y las próximas horas (Open-Meteo)"),
            Kind("System", "Sistema", "CPU, GPU, temperatures, memory, disk, network and battery at a glance", "CPU, GPU, temperaturas, memoria, disco, red y batería de un vistazo"),
            Kind("Display", "Pantalla", "Brightness, contrast, input, refresh rate and HDR of every monitor", "Brillo, contraste, entrada, frecuencia y HDR de cada monitor"),
            Kind(
                "Meetings",
                "Reuniones",
                "Your next meeting with a countdown, today's agenda and one-click Join (Outlook, Microsoft 365, Google...)",
                "Tu próxima reunión con cuenta atrás, la agenda del día y Unirse con un clic (Outlook, Microsoft 365, Google...)",
            ),
            Kind(
                "Peripheral battery",
                "Batería de periféricos",
                "The battery of your mouse, keyboard, headset or controller: Bluetooth, USB or its wireless receiver",
                "La batería de tu ratón, teclado, auriculares o mando: por Bluetooth, USB o su receptor inalámbrico",
            ),
            Kind("Show desktop", "Mostrar escritorio", "Windows' button to show the desktop, wherever you want it", "El botón de Windows para ver el escritorio, donde quieras"),
            Kind("Privacy", "Privacidad", "Shows when an app uses your microphone or camera, and mutes the microphone in one click", "Avisa cuando una app usa el micrófono o la cámara, y silencia el micrófono con un clic"),
            Kind("Clipboard", "Portapapeles", "What you've copied, to pin it and paste it again, also as plain text", "Lo que has copiado, para anclarlo y volver a pegarlo, también como texto sin formato"),
            Kind("Command", "Comando", "The output of a command or script of yours, refreshed every few seconds", "La salida de un comando o script tuyo, actualizada cada pocos segundos"),
        ],
    ),
    (
        "tray",
        &[
            Group("Style", "Estilo"),
            Row("Z LAG Dock", "Z LAG Dock", "", ""),
            Row("Windows 7", "Windows 7", "", ""),
            Row("Windows 8.1", "Windows 8.1", "", ""),
            Row("Windows 10", "Windows 10", "", ""),
            Group("Size and layout", "Tamaño y disposición"),
            Row("Icon size", "Tamaño de los iconos", "", ""),
            Row("Columns of the hidden-icons menu", "Columnas del menú de iconos ocultos", "", ""),
            // Not where the bar draws its own hover (tray.slint's condition).
            When(
                |u| {
                    let own = matches!(s(u, "trayStyle").as_str(), "win10" | "win8")
                        || matches!(s(u, "indicator").as_str(), "line" | "flat")
                        || (s(u, "hoverStyle") == "button" && !b(u, "magnify"));
                    own.then_some(TRAY_SIZES)
                },
                &Row("Hover highlight", "Resalte al pasar el ratón", "", ""),
            ),
            Row(
                "Icons can be moved",
                "Los iconos se pueden mover",
                "Drag icons to pin, reorder or hide them, and slide the arrow along the row. Off: they stay where they are.",
                "Arrastra los iconos para fijarlos, ordenarlos u ocultarlos, y desliza la flecha por la fila. Desactivado: se quedan donde están.",
            ),
            Group("System icons", "Iconos del sistema"),
            Row("Volume", "Volumen", "Speakers and headphones: its volume, outputs and apps", "Altavoces y auriculares: su volumen, salidas y apps"),
            Row("Network", "Red", "Connection, Wi-Fi signal, speed and Wi-Fi networks", "Conexión, señal Wi-Fi, velocidad y redes Wi-Fi"),
            Row("Battery", "Batería", "Charge, time left, power mode and what drains it", "Carga, tiempo restante, modo de energía y lo que más gasta"),
            Row("Bluetooth", "Bluetooth", "On or off, the connected devices and their battery", "Activado o no, los dispositivos conectados y su batería"),
            Row("Notifications", "Notificaciones", "Windows 11's bell: how many notifications wait, and Do not disturb", "La campana de Windows 11: cuántas notificaciones hay y No molestar"),
            Row("Microphone", "Micrófono", "A click mutes or unmutes it; its tooltip says which app is using it", "Un clic lo silencia o lo activa; su texto emergente dice qué aplicación lo usa"),
            Row("Keep awake", "No suspender el PC", "Keeps the PC from sleeping for a while, until a time or until you turn it off", "Evita que el PC se suspenda un rato, hasta una hora concreta o hasta que lo desactives"),
            Row("Keyboard layout", "Distribución del teclado", "The language of the keyboard layout in use", "El idioma de la distribución del teclado en uso"),
            Row("Safely remove hardware", "Quitar hardware de forma segura", "", ""),
            // The icons' editors (hosted.slint's rows).
            Editor("volume", 0, "Volume", "Volumen"),
            Row("Beside the icon", "Junto al icono", "", ""),
            Row("The wheel changes the volume", "La rueda cambia el volumen", "Scroll the mouse wheel over the icon", "Haz scroll con la rueda del ratón sobre el icono"),
            When(no_wheel, &Row("Step per notch", "Paso por muesca", "With the pointer on the icon", "Con el ratón sobre el icono")),
            Editor("volume", 1, "Volume · Panel", "Volumen · Panel"),
            Row("Choose the output in the panel", "Elegir la salida en el panel", "", ""),
            Row("Device in use", "Dispositivo en uso", "", ""),
            Row("Click the speaker to mute", "Clic en el altavoz para silenciar", "", ""),
            Row("Percentage", "Porcentaje", "", ""),
            Row("Slider", "Control deslizante", "", ""),
            Row("Microphone switch", "Interruptor del micrófono", "", ""),
            Row(
                "The wheel changes the volume",
                "La rueda cambia el volumen",
                "Scroll the mouse wheel over the panel; over an app, its volume",
                "Haz scroll con la rueda del ratón sobre el panel; encima de una aplicación, su volumen",
            ),
            When(no_panel_wheel, &Row("Step per notch", "Paso por muesca", "", "")),
            Row("Volume mixer", "Mezclador de volumen", "", ""),
            When(no_mixer, &Row("Click an app's icon to mute it", "Clic en el icono de una aplicación para silenciarla", "", "")),
            When(no_mixer, &Row("Percentages", "Porcentajes", "", "")),
            When(no_mixer, &Row("Apps shown", "Aplicaciones mostradas", "", "")),
            When(no_mixer, &Row("Apps in view", "Aplicaciones a la vista", "", "")),
            Row("Link to more volume settings", "Enlace a más opciones de configuración del volumen", "", ""),
            Editor("network", 1, "Network · Panel", "Red · Panel"),
            Row("Connection and signal", "Conexión y señal", "", ""),
            Row("IPv4 address", "Dirección IPv4", "", ""),
            Row("Speed", "Velocidad", "Download and upload, live while the panel is open", "Descarga y subida, en directo mientras el panel está abierto"),
            Row("Wi-Fi on / off button", "Botón para activar o desactivar el Wi-Fi", "", ""),
            Row("Wi-Fi networks button", "Botón de redes Wi-Fi", "", ""),
            Row("Link to Network & Internet settings", "Enlace a la configuración de red e Internet", "", ""),
            Editor("power", 1, "Battery · Panel", "Batería · Panel"),
            Row("Charge and state", "Carga y estado", "", ""),
            Row("Level bar", "Barra de nivel", "", ""),
            Row("Time left / until full", "Tiempo restante / hasta cargar", "", ""),
            Row("Power", "Potencia", "Watts it charges or draws at", "Los vatios a los que carga o consume"),
            Row("Energy saver", "Ahorro de energía", "", ""),
            Row("Time on", "Tiempo encendido", "Since Windows started", "Desde que arrancó Windows"),
            Row("Power mode", "Modo de energía", "", ""),
            Row("Programs using the most CPU", "Programas que más CPU usan", "", ""),
            When(no_programs, &Row("Programs shown", "Programas mostrados", "", "")),
            When(no_programs, &Row("Programs in view", "Programas a la vista", "", "")),
            Row("Link to battery settings", "Enlace a la configuración de batería", "", ""),
            Editor("bluetooth", 1, "Bluetooth · Panel", "Bluetooth · Panel"),
            Row("State and switch", "Estado e interruptor", "", ""),
            Row("Connected devices", "Dispositivos conectados", "", ""),
            Row("Paired devices", "Dispositivos emparejados", "", ""),
            When(no_devices, &Row("Battery of each device", "Batería de cada dispositivo", "", "")),
            When(no_devices, &Row("Rows per column", "Filas por columna", "", "")),
            Row("Link to Bluetooth & devices settings", "Enlace a la configuración de Bluetooth y dispositivos", "", ""),
            Editor("keyboard", 1, "Keyboard layout · Panel", "Distribución del teclado · Panel"),
            Row("Keyboard of each layout", "Teclado de cada distribución", "", ""),
            Row("Link to more keyboard settings", "Enlace a más opciones de teclado", "", ""),
            Editor("notifications", 0, "Notifications", "Notificaciones"),
            Row("When it shows", "Cuándo aparece", "Only with Do not disturb", "Solo con No molestar"),
            When(dnd_only, &Row("Number of notifications on the bell", "Número de notificaciones en la campana", "", "")),
            Editor("mic", 0, "Microphone", "Micrófono"),
            Row("When it shows", "Cuándo aparece", "Only while in use or muted", "Solo mientras se usa o está silenciado"),
            Editor("awake", 0, "Keep awake", "No suspender el PC"),
            When(awake_out, &Row("When it shows", "Cuándo aparece", "Only while it's on", "Solo mientras está activado")),
            Row("Beside the icon", "Junto al icono", "Only while it's on for a while or until a time", "Solo mientras está activado por un tiempo o hasta una hora concreta"),
            Editor("awake", 1, "Keep awake · Panel", "No suspender el PC · Panel"),
            Row("State and switch", "Estado e interruptor", "", ""),
            Row("Durations", "Duraciones", "30 min, 1 h, 2 h, 4 h or indefinitely", "30 min, 1 h, 2 h, 4 h o indefinidamente"),
            Row("Until a time", "Hasta una hora", "", ""),
            Row("Screen switch", "Interruptor de la pantalla", "", ""),
            Row("Link to Power & battery settings", "Enlace a la configuración de energía y batería", "", ""),
        ],
    ),
    (
        "notify",
        &[
            Group("Panel", "Panel"),
            Row("Windows", "Windows", "", ""),
            Row("Windows 7", "Windows 7", "", ""),
            Row("Windows 8.1", "Windows 8.1", "", ""),
            Row("Windows 10", "Windows 10", "", ""),
            Row("Z LAG Dock", "Z LAG Dock", "", ""),
            // Z LAG Dock's panel and Windows 10's (whose animation is its own); its quick actions.
            When(|u| (!matches!(panel(u).as_str(), "Z LAG Dock" | "win10")).then_some(PANEL), &Row("Side", "Lado", "", "")),
            When(|u| (panel(u) != "Z LAG Dock").then_some(PANEL), &Row("Opening animation", "Animación al abrir", "", "")),
            When(|u| (!matches!(panel(u).as_str(), "Z LAG Dock" | "win10")).then_some(PANEL), &Row("Show calendar", "Mostrar calendario", "", "")),
            When(
                |u| (panel(u) != "win10").then_some(PANEL),
                &Row(
                    "Quick actions",
                    "Acciones rápidas",
                    "The ones in Windows 10's notification panel. The first four always show; the rest when you click Expand.",
                    "Las del panel de notificaciones de Windows 10. Las cuatro primeras se ven siempre; el resto, al pulsar Expandir.",
                ),
            ),
            Group("Notification banners", "Banners de notificación"),
            // Only Z LAG Dock's own banners take a corner.
            When(
                |u| (s(u, "notifyBanners") == "windows" || s(u, "notifyBannerStyle") != "modern").then_some(BANNERS),
                &Row("Position", "Posición", "", ""),
            ),
            Row("Test notification", "Notificación de prueba", "", ""),
            Row("Notification sound", "Sonido de notificación", "While Z LAG Dock is running.", "Mientras Z LAG Dock está abierto."),
            Group("On-screen indicator", "Indicador en pantalla"),
            Row(
                "When the volume changes",
                "Al cambiar el volumen",
                "Z LAG Dock takes the volume keys and shows its indicator instead of Windows'",
                "Z LAG Dock responde a las teclas de volumen y muestra su indicador en lugar del de Windows",
            ),
            Row(
                "When the microphone is muted or unmuted",
                "Al silenciar o activar el micrófono",
                "From anywhere: its icon, a key, the sound panel",
                "Desde cualquier sitio: su icono, una tecla, el panel de sonido",
            ),
            Row(
                "When something is turned on or off",
                "Al activar o desactivar algo",
                "Wi-Fi, Bluetooth, Keep awake, dark mode and desktop icons, from the bar or its menu",
                "Wi-Fi, Bluetooth, No suspender el PC, modo oscuro e iconos del escritorio, desde la barra o su menú",
            ),
        ],
    ),
    (
        "alttab",
        &[
            Row(
                "Use Z LAG Dock's Alt + Tab",
                "Usar el Alt + Tab de Z LAG Dock",
                "Instead of Windows', which still appears while a program running as administrator is in front.",
                "En lugar del de Windows, que sigue apareciendo si delante hay un programa abierto como administrador.",
            ),
            When(no_tabs, &Group("Look", "Aspecto")),
            When(no_tabs, &Row("Size", "Tamaño", "With many windows open they shrink to fit.", "Con muchas ventanas abiertas se encogen para que quepan.")),
            When(no_tabs, &Row("Where it appears", "Dónde aparece", "", "")),
            When(no_tabs, &Row("Behind it", "Detrás", "", "")),
            When(no_tabs, &Group("Windows it shows", "Ventanas que muestra")),
            When(no_tabs, &Row("Minimized windows", "Ventanas minimizadas", "", "")),
            When(no_tabs, &Row("Only this monitor's windows", "Solo las ventanas de este monitor", "The monitor the pointer is on.", "El monitor donde está el ratón.")),
            When(no_tabs, &Row("One entry per app", "Una entrada por app", "It goes to the window of the app you used last.", "Lleva a la última ventana que usaste de esa app.")),
            When(no_tabs, &Group("Keyboard", "Teclado")),
            When(no_tabs, &Row("Type to search", "Escribir para buscar", "Without letting go of Alt, by the title or the app.", "Sin soltar Alt, por el título o la app.")),
            When(no_tabs, &Row("Alt + the key above Tab", "Alt + la tecla de encima de Tab", "Goes only through the windows of the app you're using.", "Pasa solo por las ventanas de la app que estás usando.")),
            When(no_tabs, &Row("Show the keys", "Mostrar las teclas", "At the bottom, what each one does.", "Abajo, qué hace cada una.")),
        ],
    ),
    (
        "debloat",
        &[
            Row("RAM these parts of Windows take now", "RAM que ocupan ahora estas partes de Windows", "", ""),
            Group("Optimizations", "Optimizaciones"),
            // Only with Z LAG Dock's Start (debloat.slint `offered`).
            When(
                |u| windows_start(u).then_some(OPTIMIZATIONS),
                &Row("Optimize Windows Start", "Optimizar el Inicio de Windows", "You use Z LAG Dock's: Windows' sleeps, without RAM or CPU.", "Usas el de Z LAG Dock: el de Windows duerme, sin RAM ni CPU."),
            ),
            When(
                |u| (s(u, "notifyPanel") != "Z LAG Dock").then_some(OPTIMIZATIONS),
                &Row("Optimize Windows notifications", "Optimizar las notificaciones de Windows", "You use Z LAG Dock's: Windows' sleep, without RAM.", "Usas las de Z LAG Dock: las de Windows duermen, sin RAM."),
            ),
            Row("Optimize Windows Search", "Optimizar la búsqueda de Windows", "Win + S still opens it; the first time takes a little longer.", "Win + S la sigue abriendo; la primera vez tarda un poco más."),
            Row("Optimize Windows Widgets", "Optimizar los widgets de Windows", "The news and weather board on Win + W.", "El panel de noticias y tiempo de Win + W."),
            Row("Optimize Copilot", "Optimizar Copilot", "Still works if you open it.", "Sigue funcionando si lo abres."),
            Row("Remove Bing from Windows Search", "Quitar Bing de la búsqueda de Windows", "No more web results and suggestions in it.", "Deja de mostrar resultados y sugerencias de internet."),
        ],
    ),
    (
        "general",
        &[
            Row("Language", "Idioma", "Automatic uses the Windows one", "Automático usa el de Windows"),
            Row(
                "Start with Windows",
                "Iniciar con Windows",
                "Starts as soon as you sign in, before the other startup apps",
                "Arranca nada más iniciar sesión, antes que el resto de apps de inicio",
            ),
            Row(
                "Updates",
                "Actualizaciones",
                "Stable versions are the tested ones; previews bring every change as soon as it lands",
                "Las estables son las probadas; las preliminares traen cada cambio en cuanto sale",
            ),
            Row("What's new", "Novedades", "What each version brings.", "Lo que trae cada versión."),
            Row("Welcome tour", "Bienvenida", "The first-time tour: the basics and Optimizer.", "El recorrido de la primera vez: lo básico y Optimizer."),
            Group("Your setups", "Tus configuraciones"),
            Row(
                "Save this setup",
                "Guardar esta configuración",
                "Everything: look, bar, Start, tray, widgets and pinned apps. API keys aren't included",
                "Todo: aspecto, barra, Inicio, bandeja, widgets y apps ancladas. Las claves de API no se guardan",
            ),
            Row(
                "Backup or share",
                "Copia de seguridad o compartir",
                "Export everything to a .Z LAG Dock file, or bring one in from someone else",
                "Exporta todo a un archivo .Z LAG Dock, o carga el de otra persona",
            ),
            NoGroup,
            Row(
                "Restart Z LAG Dock",
                "Reiniciar Z LAG Dock",
                "Closes the bar and opens it again. Try this first when something gets stuck",
                "Cierra la barra y la vuelve a abrir. Pruébalo primero si algo se queda colgado",
            ),
            Row(
                "Reinstall Z LAG Dock",
                "Reinstalar Z LAG Dock",
                "Downloads this version again and installs it over the current one. Your settings are kept",
                "Descarga de nuevo esta versión y la instala encima de la actual. Tus ajustes se conservan",
            ),
            Row("Reset settings", "Restablecer ajustes", "Back to factory defaults, widgets included. What you have now is kept in Your setups", "Vuelve a los valores de fábrica, widgets incluidos. Lo que tienes ahora se guarda en Tus configuraciones"),
            Row("Quit Z LAG Dock", "Salir de Z LAG Dock", "The Windows taskbar comes back", "Vuelve la barra de tareas de Windows"),
        ],
    ),
];

/// Lower case without accents, so "medio" finds "Multimedia" and "tiempo" "Tiempo" (for the
/// languages Settings speaks).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// What picking a result lights up on its page.
#[derive(Clone, Copy)]
enum Land {
    /// Its own label (a row, a group's title, a card).
    Own,
    /// Its group's title.
    Group,
    /// Its own label while it's shown, else what `Hidden` names.
    When(Hidden),
    /// The widget gallery, searched for its label (`true`) or from the top.
    Gallery(bool),
    /// A template (or their section): its section shown, its card lit.
    Theme(i32),
    /// In tray icon `.0`'s editor, on tab `.1`: its own label, or what `Hidden` names.
    Icon(&'static str, i32, Option<Hidden>),
}

/// A searchable thing, in the language shown.
#[derive(Clone)]
struct Entry {
    /// Its page's index in `Nav.pages`.
    page: usize,
    label: String,
    hint: String,
    group: String,
    /// The folded line it's under ("": none).
    more: String,
    /// The page itself (no row to light up).
    whole: bool,
    land: Land,
}

/// Every page as itself, then its index. `pages`: (id, name, line).
fn entries(pages: &[(String, String, String)], es: bool) -> Vec<Entry> {
    let t = |en: &'static str, sp: &'static str| if es { sp } else { crate::lang::en(en) }.to_string();
    let mut out = Vec::new();
    for (page, (id, name, sub)) in pages.iter().enumerate() {
        out.push(Entry { page, label: name.clone(), hint: sub.clone(), group: String::new(), more: String::new(), whole: true, land: Land::Own });
        if id == "themes" {
            for (i, &sec) in Section::ALL.iter().enumerate() {
                let group = section_name(sec, es).to_string();
                let row = |label: String, hint: String, group: String| Entry { page, label, hint, group, more: String::new(), whole: false, land: Land::Theme(i as i32) };
                out.push(row(group.clone(), String::new(), String::new()));
                out.extend(THEMES.iter().filter(|th| th.section == sec).map(|th| row(t(th.words.0, th.words.1), t(th.words.2, th.words.3), group.clone())));
            }
        }
        let Some((_, index)) = INDEX.iter().find(|(p, _)| p == id) else { continue };
        let (mut group, mut more) = (String::new(), String::new());
        let mut editor: Option<(&'static str, i32)> = None;
        for e in index.iter() {
            let (e, hidden) = match e {
                When(hidden, e) => (*e, Some(*hidden)),
                e => (e, None),
            };
            let land = match (editor, hidden) {
                (Some((k, tab)), h) => Land::Icon(k, tab, h),
                (None, Some(h)) => Land::When(h),
                (None, None) => Land::Own,
            };
            let row = |label: String, hint: String, group: &str, more: &str, land: Land| Entry { page, label, hint, group: group.into(), more: more.into(), whole: false, land };
            match *e {
                Group(en, sp) | Gallery(en, sp) => {
                    group = t(en, sp);
                    more.clear();
                    let land = if matches!(e, Gallery(..)) { Land::Gallery(false) } else { land };
                    out.push(row(group.clone(), String::new(), "", "", land));
                }
                NoGroup => {
                    group.clear();
                    more.clear();
                }
                More(en, sp) => more = t(en, sp),
                Row(en, sp, hen, hsp) => out.push(row(t(en, sp), t(hen, hsp), &group, &more, land)),
                Part(en, sp, hen, hsp) => out.push(row(t(en, sp), t(hen, hsp), &group, &more, Land::Group)),
                Kind(en, sp, hen, hsp) => out.push(row(t(en, sp), t(hen, hsp), &group, &more, Land::Gallery(true))),
                Editor(k, tab, en, sp) => {
                    editor = Some((k, tab));
                    group = t(en, sp);
                    more.clear();
                }
                // Not nested.
                When(..) => {}
            }
        }
    }
    out
}

/// The matches for `query`, best first, then grouped by page (in the order of each page's best).
fn find(all: &[Entry], pages: &[(String, String, String)], query: &str) -> Vec<Entry> {
    let needle = fold(query.trim());
    if needle.is_empty() {
        return Vec::new();
    }
    let words: Vec<&str> = needle.split_whitespace().collect();
    let mut hits: Vec<(u8, &Entry)> = all
        .iter()
        .filter_map(|e| {
            let l = fold(&e.label);
            let text = format!("{l} {} {} {}", fold(&e.hint), fold(&e.group), fold(&pages[e.page].1));
            if !words.iter().all(|w| text.contains(w)) {
                return None;
            }
            let rank = if l.starts_with(&needle) {
                0
            } else if words.iter().all(|w| l.split(' ').any(|x| x.starts_with(w))) {
                1
            } else if words.iter().all(|w| l.contains(w)) {
                2
            } else {
                3
            };
            Some((rank, e))
        })
        .collect();
    hits.sort_by_key(|(r, _)| *r); // stable: a page's order among equals
    let mut order: Vec<usize> = Vec::new();
    for (_, e) in &hits {
        if !order.contains(&e.page) {
            order.push(e.page);
        }
    }
    order.iter().flat_map(|p| hits.iter().filter(move |(_, e)| e.page == *p).map(|(_, e)| (*e).clone())).collect()
}

/// The search's state: what's typed and its results.
#[derive(Clone)]
pub struct Finder {
    ui: Weak<SettingsUi>,
    query: Rc<RefCell<String>>,
    hits: Rc<RefCell<Vec<Entry>>>,
    /// The lit row's fade, waiting.
    timer: Rc<Timer>,
    /// The language the results are in.
    es: Rc<std::cell::Cell<bool>>,
}

impl Finder {
    /// `go`: show a page (the sidebar's own way).
    pub fn new(ui: &SettingsUi, go: impl Fn(i32) + 'static) -> Self {
        let es = Rc::new(std::cell::Cell::new(ui.global::<Kit>().get_es()));
        let f = Finder { ui: ui.as_weak(), query: Default::default(), hits: Default::default(), timer: Default::default(), es };
        let s = ui.global::<Search>();
        let me = f.clone();
        s.on_edited(move |q| {
            *me.query.borrow_mut() = q.to_string();
            me.refresh();
        });
        let me = f.clone();
        s.on_pick(move |i| {
            let Some(e) = me.hits.borrow().get(i as usize).cloned() else { return };
            go(e.page as i32);
            if e.whole {
                return;
            }
            let Some(ui) = me.ui.upgrade() else { return };
            match e.land {
                Land::Own => me.light(e.label, e.more),
                Land::Group => me.light(e.group, String::new()),
                Land::When(hidden) => match hidden(&ui) {
                    None => me.light(e.label, e.more),
                    Some((en, sp)) => {
                        let to = if me.es.get() { sp } else { crate::lang::en(en) };
                        me.light(to.into(), String::new());
                    }
                },
                Land::Theme(i) => {
                    ui.global::<Themes>().invoke_show(i + 1); // after the recommended ones
                    me.light(e.label, String::new());
                }
                Land::Icon(k, tab, hidden) => {
                    let tray = ui.global::<Tray>();
                    tray.invoke_open(k.into());
                    tray.set_tab(tab);
                    let to = match hidden.and_then(|h| h(&ui)) {
                        None => e.label,
                        Some((_, sp)) if me.es.get() => sp.to_string(),
                        Some((en, _)) => crate::lang::en(en).to_string(),
                    };
                    me.light(to, String::new());
                }
                // The page shows its list (`go`): the gallery over it.
                Land::Gallery(by) => {
                    let w = ui.global::<WidgetsOpts>();
                    w.invoke_gallery();
                    if by {
                        w.invoke_find(e.label.as_str().into());
                    }
                }
            }
        });
        f
    }

    /// The settings changed: the results again if the language did.
    pub fn changed(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if ui.global::<Kit>().get_es() != self.es.get() {
            self.refresh();
        }
    }

    /// Run the search: what's typed changed, or the language.
    fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let es = ui.global::<Kit>().get_es();
        self.es.set(es);
        let pages: Vec<(String, String, String)> = ui
            .global::<Nav>()
            .get_pages()
            .iter()
            .map(|p| (p.id.to_string(), if es { &*p.es } else { crate::lang::en(&p.en) }.to_string(), if es { &*p.sub_es } else { crate::lang::en(&p.sub_en) }.to_string()))
            .collect();
        let query = self.query.borrow().clone();
        let hits = find(&entries(&pages, es), &pages, &query);
        let rows: Vec<SearchHit> = hits
            .iter()
            .enumerate()
            .map(|(i, e)| SearchHit {
                page: e.page as i32,
                head: if i == 0 || hits[i - 1].page != e.page { SharedString::from(pages[e.page].1.as_str()) } else { SharedString::new() },
                label: e.label.as_str().into(),
                hint: e.hint.as_str().into(),
                group: e.group.as_str().into(),
                last: hits.get(i + 1).is_none_or(|n| n.page != e.page),
            })
            .collect();
        let s = ui.global::<Search>();
        s.set_active(!query.trim().is_empty());
        s.set_hits(ModelRc::new(VecModel::from(rows)));
        s.set_sel(0);
        *self.hits.borrow_mut() = hits;
    }

    /// The row (or group title) `label` on the page just shown: lit once the page is laid out,
    /// fading after a moment. `more`: the folded line it's under, opened.
    pub fn light(&self, label: String, more: String) {
        let weak = self.ui.clone();
        let timer = self.timer.clone();
        Timer::single_shot(Duration::from_millis(60), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.global::<KitFind>().set_more(more.into());
            ui.global::<KitFind>().set_label(label.into());
            let weak = weak.clone();
            timer.start(slint::TimerMode::SingleShot, Duration::from_millis(900), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<KitFind>().set_label(SharedString::new());
                    ui.global::<KitFind>().set_more(SharedString::new());
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<(String, String, String)> {
        vec![
            ("tray".into(), "Bandeja".into(), "Los iconos junto al reloj.".into()),
            ("general".into(), "General".into(), "Idioma y la propia aplicación.".into()),
        ]
    }

    #[test]
    fn folds_accents_and_case() {
        assert_eq!(fold("Configuración Ñu"), "configuracion nu");
    }

    #[test]
    fn every_word_matches_and_ranks() {
        let p = pages();
        let all = entries(&p, true);
        let labels = |q: &str| find(&all, &p, q).into_iter().map(|e| e.label).collect::<Vec<_>>();
        // A label starting with it first; then the page itself, found by its line.
        assert_eq!(labels("idioma")[0], "Idioma");
        assert!(labels("idioma").contains(&"General".to_string()));
        // Every word, in any order, accents aside.
        assert_eq!(labels("Z LAG Dock reiniciar"), ["Reiniciar Z LAG Dock"]);
        assert_eq!(labels("ACTUALIZACION"), ["Actualizaciones"]);
        assert!(labels("bandeja").contains(&"Bandeja".to_string()));
        // The options in a tray icon's editor: the volume's wheel, on the icon and on its panel.
        let wheel: Vec<_> = find(&all, &p, "rueda scroll").into_iter().filter(|e| e.label == "La rueda cambia el volumen").map(|e| e.land).collect();
        assert!(matches!(wheel[..], [Land::Icon("volume", 0, None), Land::Icon("volume", 1, None)]));
        assert_eq!(labels("rueda")[0], "La rueda cambia el volumen");
        assert!(labels("   ").is_empty() && labels("zzz").is_empty());
    }

    #[test]
    fn folded_rows_name_their_fold() {
        let p: Vec<(String, String, String)> = vec![("look".into(), "Apariencia".into(), String::new())];
        let all = entries(&p, true);
        let at = |l: &str| all.iter().find(|e| e.label == l).cloned().unwrap();
        let e = at("Desenfoque");
        assert_eq!((e.group.as_str(), e.more.as_str()), ("Estilo", "Ajustar este estilo"));
        // The next group isn't folded.
        assert!(at("Opacidad").more.is_empty() && at("Menús y paneles").more.is_empty());
    }

    #[test]
    fn what_lights_nothing_lands_elsewhere() {
        let p: Vec<(String, String, String)> =
            vec![("themes".into(), "Plantillas".into(), String::new()), ("widgets".into(), "Widgets".into(), String::new()), ("start".into(), "Inicio".into(), String::new())];
        let all = entries(&p, true);
        let at = |l: &str| all.iter().find(|e| e.label == l).cloned().unwrap();
        // Every template, on its section.
        let e = at("Dracula");
        assert!(matches!(e.land, Land::Theme(i) if Section::ALL[i as usize] == Section::Palettes) && e.group == "Paletas de color");
        assert!(THEMES.iter().all(|th| all.iter().any(|e| e.label == th.words.1 && matches!(e.land, Land::Theme(_)))));
        // A widget type: the gallery on it; "Add widget": the gallery.
        assert!(matches!(at("Portapapeles").land, Land::Gallery(true)) && matches!(at("Añadir widget").land, Land::Gallery(false)));
        // The widget editor's rows aren't on the page.
        assert!(!all.iter().any(|e| e.label == "Ubicación" || e.label == "Mostrar su panel"));
        // Rows Start hides with some menus, and the ones it had none for.
        for l in ["Dónde se abre", "Búsqueda", "Prefijo", "Excluir", "Incluir archivos ocultos y del sistema", "Tamaño máximo por archivo"] {
            assert!(matches!(at(l).land, Land::When(_)), "{l}");
        }
        // Start's own (a section of the templates has that name too).
        assert!(all.iter().any(|e| e.page == 2 && e.label == "Windows" && matches!(e.land, Land::Own)));
    }

    #[test]
    fn results_keep_their_page_together() {
        let p = pages();
        let all = entries(&p, false);
        let hits = find(&all, &p, "the");
        let pages: Vec<usize> = hits.iter().map(|e| e.page).collect();
        let mut seen = Vec::new();
        for (i, p) in pages.iter().enumerate() {
            if i == 0 || pages[i - 1] != *p {
                assert!(!seen.contains(p), "page {p} split in {pages:?}");
                seen.push(*p);
            }
        }
    }
}
