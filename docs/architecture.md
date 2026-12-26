# Arquitectura

El dock (`apps/dock/`, Slint 1.19.1, software renderer en ventanas layered) mide hoy **~11 MB privados, ~48 MB WS y 0,00 % de CPU en reposo**. Cada `Event::Windows` relee la lista de ventanas con `list_windows_with` y la caché de AUMID por HWND del dock. El barrido sintético del magnificador da ~4,3 % de un núcleo en el dock primario a la frecuencia del monitor; la cifra del prototipo (1,6 %) no se volvió a medir en esta máquina.

**Requisito del usuario para toda la migración:** que todo siga funcionando, que se vea igual o mejor que hoy, y optimización extrema. En reposo no hay ningún despertar, no se hace polling donde exista un evento del SO, las asignaciones son mínimas y solo se redibuja lo que cambia y mientras algo se anima.

## Decisiones
- **Procesos**: `ZLagDock.exe` (instalado como `Z LAG Dock.exe`) es la UI Slint más el backend, con su propio bucle de mensajes Win32. Ajustes es el mismo exe con `--settings` (`src/settings_app/`, Slint sobre el kit `ui/kit/`) como proceso aparte: se abre bajo demanda y termina al cerrarse.
- **Renderer**: el software renderer de Slint pinta en un DIB de 32 bits, que pasa a `UpdateLayeredWindowIndirect` solo con el rect sucio. No hay GPU ni winit (el cristal de detrás de la barra lo pinta el DWM: ver Glass). Los píxeles con alpha 0 dejan pasar el clic, y una zona de hover con alpha 1 sustituye a `set_hover`/`clip_dock`/`SetWindowRgn`.
- **Ritmo** (`App::frame`): a la frecuencia del monitor (`DwmFlush`) mientras la barra se mueve, el puntero está encima o hay un popup animándose. Lo que se anima solo (el anillo de un widget hacia su siguiente muestra) va como mucho a 60 fps, con un timer de alta resolución. Un dock oculto por una app a pantalla completa no se dibuja ni cuenta como animado. En reposo, `MsgWaitForMultipleObjectsEx(INFINITE)`.
- **Glass** (`platform/backdrop.rs`): una ventana de composición propia, dueña de la del dock y justo debajo, que pinta el DWM; la barra solo dibuja encima su tinte y sus bordes. Desenfoque: `CreateBackdropBrush`, que sigue solo a lo que pasa detrás. Efecto líquido (`platform/lens.rs`, `lens.hlsl`): una imagen en vivo de cada ventana de detrás y del escritorio (dwmapi 147, sin documentar), colocadas en un visual que no está en ninguna ventana; Windows Graphics Capture lo fotografía solo cuando algo cambia (120 veces por segundo como mucho) y un shader de Direct3D 11 dibuja de una pasada todas las burbujas, con el borde doblado y su luz, así que la barra no pinta otro borde encima. Las imágenes no se enteran de que una ventana se mueve: `Watch` se lo dice con eventos de Windows, en un hilo propio (`on_glass`): en el de la barra, cada movimiento la despertaba y la redibujaba entera si algo suyo se animaba. Al primer aviso de que una ventana se mueve suelta los eventos (Windows manda cientos por segundo) y la mira él mismo 120 veces por segundo, hasta que lleva 12 miradas quieta. Donde algo de eso falta (Windows 10, u otra versión que lo cambie), se cae al recorte del wallpaper (WIC, desenfoque, saturación y tinte una vez por cambio). Medido en una RX 6600 con dos pantallas a 240 Hz: con todo quieto, lo mismo que sin cristal; con algo moviéndose detrás sin parar, 1,3-2 % de la gráfica, un 8 % de un núcleo y el escritorio a 240 fps. No volver a dos cosas que parecen más simples: doblarlo con visuales (un anillo por píxel) deja todo el escritorio a 60 fps, y la copia de varias ventanas a la vez (dwmapi 163/164) parpadea cada vez que una se mueve. Para comparar, multiplicar el % de GPU por su reloj: en reposo baja y el % solo engaña.
- **Popovers**: el panel del tray, los popovers de widgets, los menús, el Inicio propio y las previews son **ventanas `platform::Layered` aparte**. La ventana del dock no crece por ellos; mide `barH + ceil(icon·(scale−1)) + 6 + 34 + EDGE_GAP`.
- **Entrar y salir** (`Layered::come`, `Layered::go`, `Layered::passing`): Windows desvanece y mueve la ventana ya pintada (`UpdateLayeredWindowIndirect` sin contenido); Slint no vuelve a dibujar nada. Un panel nuevo no lleva `animate opacity` ni `y` en su raíz: pide `come(lado de la barra, px)` tras `place`, y al cerrarse `go()` y se guarda hasta que ya no está `passing()`. Lo que sale vertido de una isla (`popups/pour.rs`) o crece de su burbuja (`widgets/grow.rs`) sí se dibuja en cada fotograma.
- **Slint propio en `vendor/`**: `i-slint-renderer-software` y `i-slint-core` son los de la 1.19.1 con arreglos (el segundo, los del PR 15230 y el commit 8dae287e09 de Slint, que ya no reservan memoria por cada propiedad leída, más dos marcados `Z LAG Dock:`). `i-slint-core` se va al pasar a la 1.20.
- **Lo que cuesta un fotograma de la barra** es sobre todo recorrer su árbol de elementos, cambie lo que cambie: lo barato es no dibujarlo. Por eso las filas de `refresh` solo se escriben si son otras (y, con la misma forma, solo sus números), un anillo o una barra que se mueve menos de 2 px cambia de golpe y el resto dura lo que mide su recorrido (`Glide`, `ring.slint`), y lo que se anima solo va a un divisor de los Hz del monitor (`Dock::animating`). Mientras otra cosa tiene el bucle a los Hz del monitor (un menú que se abre), la barra sigue a su ritmo (`Dock::render`). Las ondas del reproductor, 30 veces por segundo, no pasan por Slint: `Dock::waves` las pone encima con `Layered::lay`, que guarda lo de debajo (0,75 Mciclos cada vez en lugar de 3,2).

## Estructura

```
Cargo.toml                 workspace: un Cargo.lock y un target/ para los dos crates
crates/core/               zlagdock-core: backend sin UI (lo usan el dock y Ajustes)
  src/bus.rs               Event + trait Sink + emit()/alive()
  src/settings.rs          Settings, parse/load/get/watch,
                           DockState (state.json); escritura atómica. state.json solo se
                           cambia con `update_state` (relee, cambia y guarda bajo un cerrojo);
                           un JSON ilegible se guarda aparte como `<nombre>.json.bad`
  src/watch.rs, secrets.rs suscripciones a productores; API keys en el Credential Manager
  src/update.rs            actualizaciones desde GitHub Releases (nightly / estable)
  src/shell/               apps (ventanas, iconos, activar/lanzar, Inicio de Windows, energía, hooks,
                           pantalla completa), taskbar (ocultar/restaurar, appbar), tray (Shell_TrayWnd
                           propio; al cerrar guarda los iconos en `tray.json`, que solo vale 2 minutos, para las apps
                           que no vuelven a poner el suyo), taskband (progreso / overlay / parpadeo de los botones: ITaskbarList3
                           reenviado a Explorer, HSHELL_FLASH; su ventana va en un hilo propio, para que una app que
                           manda su progreso no espere a la UI), autostart, startdata (lo que lista el Inicio propio),
                           appsearch (la búsqueda del Inicio), sysicons (los iconos de red y batería que Windows 11
                           pinta dentro de su barra), flyouts (los flyouts de Windows: Configuración rápida, centro
                           de notificaciones…), dragdrop (destino OLE), dock (el dock en marcha visto desde Ajustes:
                           cerrarlo / pararlo)
  src/media/               now_playing (sesión de medios: las etiquetas y la carátula se leen al cambiar de
                           pista; que la posición avance como se esperaba no es noticia), levels (niveles de audio, las ondas), volume (mezclador)
  src/sources/             agenda (Outlook clásico por COM, la copia sin conexión del Outlook nuevo, enlaces iCal
                           con sus recurrencias, Microsoft Graph), ai (ai/: un archivo por proveedor, con su `Source`
                           y cómo se le pregunta; mod.rs tiene la lista `SOURCES` y lo común, login.rs instala e
                           inicia o cierra sesión en la app de un proveedor; una segunda cuenta es `<id>#2` y su
                           sesión vive en %APPDATA%\Z LAG Dock\accounts hasta que switch.rs la intercambia con la que
                           usa la app), battery (carga, tiempos, potencia, modo
                           de energía de Windows, lo que más CPU usa), display (brillo, DDC/CI, HDR, Hz por
                           monitor), bluetooth (la radio, los dispositivos conectados y su batería; `watch` sigue sus
                           eventos), idb (IndexedDB de WebView2 en disco: LevelDB, Snappy, V8; solo lectura),
                           network (la conexión: nombre del Wi-Fi, señal, Internet, IPv4, bytes), receiver (los
                           periféricos USB, con cable o con receptor de 2,4 GHz, y los mandos de Xbox: su batería con
                           HID++ de Logitech, el protocolo de RK, el de cada marca (brands/: un archivo por marca o
                           chip; hid: el E/S HID), la batería HID estándar, Windows.Gaming.Input o XInput; también la
                           de los mandos Bluetooth que Windows no da; solo consultas de lectura, salvo los receptores
                           que cambian de modo para darla (`SWITCH`), que piden la opción `modeSwitch`; `watch` sigue
                           su conexión), ghub (la lectura de batería de G HUB por su API local, 127.0.0.1:9010),
                           keyboard (distribuciones de teclado, el indicador de idioma), notifications
                           (las del centro de notificaciones y No molestar; sus cambios llegan por WNF), toast (lo que
                           lleva un toast además del texto: imagen, botones, respuesta rápida y su activador
                           COM), system, toggles (interruptores de Windows: silencios, modo oscuro, iconos del escritorio, radios, no suspender), wallpaper, weather
apps/dock/                 el dock (ZLagDock.exe, instalado como Z LAG Dock.exe)
  src/main.rs              flags, DPI PMv2, COM STA, modo shell (hide/restore/panic hook)
  src/app.rs               App: docks, enrutado de Event/Msg/Action, frame(), run()
  ui/                      zlagdock-ui: slint! { export … from "**/*.slint" } (lib.rs). Un crate aparte: un cambio en el Rust del dock no lo recompila
  src/crash.rs             cada panic, a `%APPDATA%\Z LAG Dock\crash.log`
  src/lang.rs              idioma de los textos propios del dock (is_es, tr, locale)
  src/awake.rs             «No suspender»: estado de la sesión (menú de la barra, clic en la batería, su icono en la bandeja y el panel de este)
  src/keyhook.rs           hook LL de teclado: la tecla Windows sola abre el Inicio propio; Win+C, los charms; Win+1…0, los botones de la barra;
                           las teclas de volumen, el indicador propio (osd)
  src/platform/            plataforma Slint multiventana, Layered (+ forward a Slint), cola de Msg, wake;
                           resample (iconos 1:1); backdrop (el cristal de detrás de la barra), lens (su
                           efecto líquido, con lens.hlsl)
  src/bar/                 dock (un dock por monitor: geometría, appbar; dock/input.rs: puntero y
                           hit-tests; si las apps no caben, `view`/`scroll`: un tramo de huecos enteros con
                           rueda y flechas), layout (orden y posición de las burbujas), monitors, magnify, glass
  src/apps/                lista de apps (pins + ventanas agrupadas) y tiles (modelo, fades, arrastrar;
                           `pin_files`: lo soltado sobre la barra se ancla; el destino OLE es
                           core `shell/dragdrop.rs`, que `Layered::accept_files` registra en cada dock)
  src/popups/              menu/ (items.rs: comandos y contenido; window.rs: la ventana), preview
                           (previews y peek; un arrastre sostenido sobre una app, una miniatura o
                           "mostrar escritorio" trae esa ventana o el escritorio: `drag_hover`), start (el Inicio propio: classic, grid, full, search, board, side, win10, win8;
                           start/: layout, lists, search, input, view),
                           notify (el panel de notificaciones propio), banners (los avisos propios),
                           osd (el indicador de volumen, micrófono e interruptores), charms (la barra de
                           Windows 8.1)
  src/tray.rs              la bandeja (dibujo, clics, pins, panel de ocultos, tooltips; el hover del volumen, la
                           red, la batería y el Bluetooth abre el popover de su tipo de widget: widgets/mod.rs
                           `HOSTED`; esos y la campana de notificaciones (sin panel) se pueden sacar de la bandeja a
                           la barra: son entonces una instancia de su tipo, que la bandeja dibuja igual
                           (`take_glyphs`), opciones en `traySystem`; dibujos propios de lo que Windows 11 pinta en su
                           barra: red, batería, Bluetooth, idioma del teclado, la campana; iconos de estado propios: micrófono
                           silenciado, no suspender); tray/: look, system (esos iconos propios), input, panel,
                           draw, clicks
  src/settings_proc.rs     lanzar Ajustes (el mismo exe con --settings) + el icono propio del dock en la bandeja
  src/settings_app/        Ajustes: una página por archivo (ui/settings/), sobre el kit ui/kit/. Todo control
                           lleva un `KitFocus` (Tab llega a él, Enter o Espacio lo pulsan); headless.rs lo
                           dibuja en memoria, sin ventana: la prueba del teclado y `shots`, sus páginas en PNG
  src/popups/quick/        el editor de un widget (la barra y Ajustes): un archivo por tipo + ui/quick/
  assets/                  icon.ico, news.json (Novedades)
  dev/widgets/             fixture de settings.json con un widget de cada tipo (--config-dir apps/dock/dev/widgets)
  src/widgets/             mod.rs (trait Widget, TYPES, Registry, layout, popovers), schema.rs (lee
                           `options/<tipo>.json`: `Schema`, `OPTS.read`), util.rs (color, acento, hora), cols.rs (paneles que crecen a lo ancho:
                           listas en columnas, secciones en dos columnas, `Room`), grow.rs (la burbuja que crece hasta
                           ser su panel, en el diseño Islands), un módulo por tipo
                           (media/ en tres)
  ui/                      los .slint con las mismas carpetas (bar/, apps/, popups/, widgets/, tray.slint);
                           panel.slint (el aspecto común de menús y paneles), fluent.slint (el de los
                           flyouts de Windows 11), aero.slint (el botón de Windows 7)
installer/                 script NSIS (makensis) e imagen lateral (ver installer.md)
```

Todo se construye desde la raíz: `cargo check --workspace`, `cargo test -p zlagdock-core -p zlagdock-dock`.
Para probar: `cargo run -p zlagdock-dock --profile quick -- --dev-overlay` (la barra) y `-- --settings` (Ajustes).

### Cómo funciona el dock nativo
- **Hilo de UI = hilo principal.** `app::run`: vacía la cola Win32 → `platform::take_msgs()` (lo que encolaron los wndproc) → `platform::drain()` (closures de `slint::invoke_from_event_loop` y `Event`s del bus) → `App::frame()` (pasos de animación, `update_timers_and_animations`, render de cada dock) → `Sleeper::sleep(wait)`.
- **Los wndproc nunca tocan el estado de la app**: encolan `platform::Msg` (`Move/Leave/Down/Up/Wheel/Displays/TaskbarCreated/Appbar/TimeChanged`, y `Key/Char/Deactivate` para la ventana que toma el foco: menú e Inicio). No hay reentrada.
- **Desde otros hilos**: `zlagdock_core::bus::emit(Event)` o `slint::invoke_from_event_loop(f)`. Ambos encolan y hacen un único `PostMessage` a una ventana message-only (las ráfagas se coalescen) y el bucle se despierta. **No hace falta ninguna otra vía.**
- **Una ventana Slint por componente**: `platform::create(|| X::new().unwrap())` devuelve `(componente, MinimalSoftwareWindow)` → `Layered::new(win)` → `layered.place(pos, size, scale)` → `layered.render()` en `frame()`. Sirve igual para los popups: son topmost, NOACTIVATE y layered.
- **Animación**: `Dock::step` solo trabaja si algo cambió (puntero, tiles) o sigue easing. `frame()` duerme un periodo del monitor mientras algún dock anima (`Dock::animating`, que incluye las animaciones de Slint), y si no, hasta el próximo timer de Slint o `Widget::next_wake`, o para siempre.
- **Monitores.** `dock::monitors()` recoge rectángulo físico, escala, frecuencia y dispositivo. El layout sigue usando las claves `main` y `dock:x:y`. `App::sync_docks` reutiliza las ventanas y sus suscripciones al cambiar la escala o la resolución. Una secundaria desplazada puede conservar la ventana por dispositivo. Si falla la enumeración se conserva la distribución anterior y se realizan hasta tres reintentos.
- **Cambios de pantalla y escritorio remoto.** La ventana oculta del icono recibe `WM_DISPLAYCHANGE`, reanudación, reconexiones de sesión y desbloqueos. `WM_DPICHANGED` solo afecta a la distribución si cambia la escala de un dock. Los avisos se agrupan durante 250 ms, con un máximo de un segundo por ráfaga. Los programas que comparten la sesión local pueden cambiar la resolución o añadir un monitor virtual sin generar un evento de sesión. El dock procesa esos cambios de pantalla por la misma vía.
- **Modo shell.** `taskbar::hide()` oculta las barras de Windows. Cada dock reserva espacio según el monitor, borde y grosor. Durante la transición se suspenden las correcciones de área de trabajo y de ventanas maximizadas. `TaskbarCreated` también puede llegar al cambiar la escala o al recuperar iconos. Solo se vuelven a registrar todas las barras si cambió el HWND de la bandeja de Explorer. La salida normal, el panic hook y `WM_CLOSE` restauran la barra de Windows. Al apagar o cerrar sesión (`WM_ENDSESSION`) solo se devuelve lo que Windows guardaría (su ocultación automática y Bing), en otro hilo y un segundo como mucho: Explorer puede no contestar ya, y a los 5 s Windows avisa de que Z LAG Dock impide apagar. `--restore-taskbar` restaura y sale. Con `--dev-overlay` se conservan las barras existentes y sus reservas.
- **Pantalla completa**: `apps::watch_fullscreen(hwnd)` → `Event::Fullscreen{dock, full}` → `Dock::set_hidden`. No hay poll de respaldo: F11 de un navegador llega por `ABN_FULLSCREENAPP`. Con `--dev-overlay` (sin appbar) se detecta al siguiente evento de ventana.
- **Ajustes**: `zlagdock_core::settings::get()` → `Arc<Settings>`, leído desde `%APPDATA%\Z LAG Dock\settings.json`. `settings::watch()` (`FindFirstChangeNotificationW` en el directorio, sin polling) compara los bytes, reparsea y emite `Event::Settings(Arc<Settings>)`; `App` llama a `Dock::configure` y a `widgets.sync`. El parseo (`settings::parse`; `settings::load()` lee el archivo sin caché) pone los valores sobre los defaults **clave a clave** (un valor erróneo conserva su default), widgets erróneos o de tipo desconocido (o retirado: `toggles`) descartados uno a uno, con sus burbujas en `bubbleOrder`, migración de schema<1 (reloj del tray) y glass ausente → preset del estilo. `settings.json` lo escriben Ajustes (`settings::save`: tmp + rename) y los interruptores rápidos del menú del dock (`settings::update`: guarda, actualiza `get()` y emite `Event::Settings` sin esperar al watcher). Ajustes guarda con debounce y relee el archivo cuando la barra lo cambia. Lo que es del dock (pins, layout(s), trayPins, trayOrder, chevronAt) va en `state.json` (`DockState`, `load_state`/`save_state`).

### Flags de native
`--dev-overlay`, `--settings [página] [id]` (abre Ajustes; si la barra ya corre, un `Z LAG Dock.exe` sin flags también), `--updated` (tras una actualización: Ajustes en Novedades), `--restore-taskbar`, `--autostart`, `--logon` (lo lanza la tarea "al iniciar sesión": sale si Iniciar con Windows está apagado), `--config-dir <ruta>` (settings.json y state.json en esa carpeta en lugar de `%APPDATA%\Z LAG Dock`), `--lift <px>` (separa el dock del borde), `--sweep-after <s> --sweep-secs <s>` (hover sintético en el dock primario, para medir), `--frame-times` (escribe en stderr lo que tarda cada fotograma mientras una burbuja crece), `--quit-after <s>`.

### Reglas
- Nada bloqueante en el hilo de UI (red, WinRT, `system_stats`, extracción masiva de iconos): usa un hilo worker y vuelve con `slint::invoke_from_event_loop` o con un `Event`.
- Prohibido el polling si existe un evento del SO. Si de verdad no lo hay, deja un comentario `ponytail:` con el techo y la alternativa.
- `crates/core/` lo comparten el dock y Ajustes: un cambio de lógica ahí afecta a los dos.
- Pruebas: `cargo check --workspace` y `cargo test -p zlagdock-core -p zlagdock-dock` desde la raíz. El exe nativo solo se ejecuta con `--dev-overlay --quit-after N`. Nunca se mata ni se interfiere con el Z LAG Dock.exe instalado.
- Al medir o probar, comprueba al terminar que no queda ningún proceso tuyo.
- `cargo test -p zlagdock-dock mixed_dpi_overlay -- --ignored` abre ventanas reales de prueba sin tomar el control de la barra de Windows. Simula cambios de resolución, escala, posición y desconexión de monitores. Ejecutar por separado en un escritorio interactivo.

## Cómo añadir un widget
**Empieza con el generador** (desde la raíz):

```sh
.\scripts\new-widget.ps1 <tipo> "English name" "Nombre en español"   # -DryRun para ver qué haría
cargo run -p zlagdock-dock --profile quick -- --dev-overlay --config-dir apps/dock/dev/widgets   # un widget de cada tipo
```

`<tipo>` va en minúsculas, letras y dígitos (`uptime`, `cpu2`). El script copia la plantilla `scripts/widget-template/` (un widget mínimo que muestra un texto: el modelo a copiar) y registra el tipo en sus listas por las anclas `new-widget:` y en el fixture; si falta un ancla no escribe nada. Después solo editas tus tres archivos: `widgets/<tipo>.rs` (qué muestra), `ui/widgets/<tipo>.slint` (cómo se dibuja) y `widgets/options/<tipo>.json` (sus opciones).

**Archivos de un tipo** (lo que hace el generador, por si lo haces a mano):
- Dock: `apps/dock/src/widgets/<tipo>.rs` y `apps/dock/ui/widgets/<tipo>.slint`, más su registro: `mod <tipo>;` y una línea `WidgetType { kind, en, es, icon, new }` en `widgets::TYPES` (`widgets/mod.rs`; de ahí salen `create` y el nombre e icono del menú del widget), y el `import` y la línea `if d.kind == "<tipo>"` de `WidgetView` y de `WidgetPop` en `ui/widgets/mod.slint`.
- Core: el tipo en `WIDGET_TYPES` (`crates/core/src/settings.rs`); si no está, `parse` descarta sus instancias.
- Opciones: `apps/dock/src/widgets/options/<tipo>.json`.
- Editor (opcional): `apps/dock/src/popups/quick/<tipo>.rs` + `ui/quick/<tipo>.slint`, su `Port` en `popups/quick/mod.rs`. Sin él, "Configurar widget…" abre Ajustes en el widget.

**Opciones: `options/<tipo>.json`, una sola vez.** Clave → campo, en el orden del formulario:
`bool` · `string` (`max` caracteres) · `number` (`min` y `max` obligatorios; `int` redondea; `step` y `unit` solo para la UI) · `enum` (`values`) · `list` (`of: "string"` filtra) · `object` (`fields` anidados) · `any` (JSON opaco, p. ej. un lugar geocodificado). Todos llevan `default` salvo `object`; `hidden: true` lo saca del formulario automático.
- Dock: `static OPTS: LazyLock<Schema> = LazyLock::new(|| Schema::parse(include_str!("options/<tipo>.json")));` y en `configure` `let o = OPTS.read(&inst.opts);` → `o.flag`, `o.str`, `o.num`, `o.pick` (índice del enum), `o.list`, `o.strings`, `o.obj`, `o.value`. Cada clave está presente y es válida.
- La normalización: tipo erróneo → default, números al rango, enum fuera de `values` → default; las claves que no están en el esquema se ignoran. El test `widget_schemas_parse` valida cada `options/<tipo>.json` (tipos, rangos, defaults).
- Todos los tipos usan ya `options.json`. Ejemplo con editor propio: `display` (`widgets/display.rs` + `popups/quick/display.rs`).
- Fixture: una instancia `<tipo>-dev` en `apps/dock/dev/widgets/settings.json`.

El test `widgets::tests::widget_types_agree` (`cargo test -p zlagdock-dock`) comprueba que las listas coinciden (`TYPES`, `WIDGET_TYPES`, `mod.slint`, `widgets/options/`) y dice qué archivo arreglar. Un tipo desconocido en `create` se avisa por stderr en lugar de desaparecer en silencio.

No edites `card.slint`, `dock.rs`, `dock.slint` ni `app.rs`. Modelo mínimo: la plantilla; uno completo: `widgets/clock.rs` + `ui/widgets/clock.slint` + `widgets/options/clock.json`.

**Rust (`widgets/<tipo>.rs`)**: `pub fn new(inst: &WidgetInstance) -> Option<Box<dyn Widget>>` y un struct que implementa `Widget` (en `widgets/mod.rs`):
- `configure(&mut self, inst, s: &Settings)` (obligatorio). Llega al crear la instancia y en cada cambio de ajustes. Lee `inst.opts` con `OPTS.read` (ver `options.json` arriba): un valor que falta o tiene un tipo erróneo conserva su default. `widgets::scale(s)` (el tile, `icon_size + 10`) escala la vista y el idioma sale de `crate::lang::is_es(&s.lang)` (`lang::tr(es)` para los textos).
- `view(&self) -> WData` (obligatorio). Es el contenido de la card: `widgets::data(w, &[textos], &[números])`, más `img` si hace falta una imagen.
  - `w` es el **ancho del contenido en px lógicos** que necesita la card, sin el padding de 4 px por lado que añade el dock. Mídelo con `widgets::text_w(texto, px, peso)`, que mide con el mismo `Text` de Slint que dibuja, y súmale tus constantes de layout.
  - `w = 0` significa que no hay nada que mostrar: la card no ocupa sitio, ni ella ni su separador (como `.widget:empty`), y una burbuja con todos sus widgets a 0 desaparece. Si cambia `w`, los docks recolocan las burbujas.
  - No rellenes `kind` (lo pone el registro).
  - Se pide después de `configure` y cada vez que un método devuelve `true`. Guarda lo calculado y devuélvelo con `clone()`: `view()` no debe hacer trabajo caro.
- `on_event(&mut self, &Event) -> bool`: cada `Event` del bus llega a todos los widgets. Filtra el tuyo, guárdalo y devuelve `true` solo si cambia lo que se ve.
- `next_wake(&self) -> Option<Instant>` / `on_wake(&mut self) -> bool`: refrescos a una hora (el minuto del reloj, el refresco del tiempo o de la IA). El bucle duerme hasta el más próximo. **No uses `slint::Timer` periódicos ni hilos con `sleep` para refrescar.** Si el reloj del sistema salta (reanudación tras suspender, `WM_TIMECHANGE`), `on_wake` llega también fuera de hora a todos los widgets con `next_wake` = `Some`.
- `input(&mut self, WIn) -> bool`: el puntero sobre tu card. Los eventos son `Move(x, y)`, `Leave`, `Down(Button, x, y)`, `Up(Button, x, y)` (el clic es el `Up` izquierdo) y `Wheel(delta, x, y)` (120 por muesca, positivo hacia arriba). x, y van en px lógicos desde la esquina superior izquierda del contenido, y el alto es el de la barra (`bar_h`). El clic derecho está reservado: cierra el popover y abre el menú del widget.
- `pop(&self, room: &Room) -> Option<PopView>`: tu popover, como `PopView { d: WData, w, h }` (el contenido y su tamaño en px lógicos). El marco oscuro con borde y padding 12/10 lo pone `WidgetPop`. `None` = sin popover.
  - **Crece a lo ancho, no a lo alto** (`widgets/cols.rs`; Slint dibuja con el global `Cols` de `ui/widgets/cols.slint`): una lista larga sigue en otra columna tras N filas (`Grid`, la opción del panel `<lista>Rows`, "Filas por columna"), y un panel cuyas secciones apiladas pasarían de `MAX_H` (440 px) las reparte en dos columnas en su orden (`flow`). `room` vive mientras el popover está abierto: `room.grid` y `room.flow` no dejan que el panel abierto se estreche si su contenido mengua.
  - Se abre tras 200 ms de hover sobre la card, centrado sobre ella a 18 px de la barra (debajo si el dock está arriba) y dentro del área de trabajo del monitor en los dos ejes.
  - Se cierra 250 ms después de que el puntero salga de la card y del popover, con un clic derecho, o si se ocultan todos los docks.
  - Es una ventana `Layered` propia, creada al abrir y destruida al cerrar. Mientras está abierto, `pop()` se vuelve a pedir tras cada `true`, así que su contenido se refresca solo.
- `pop_action(&mut self, id: &str, v: f32) -> bool`: **la forma sencilla de reaccionar en el popover.** Tu `<Tipo>Pop` llama a `action("id", valor)` (p. ej. `TouchArea { clicked => { root.action("mute", 0); } }`) y te llega aquí; devuelve `true` si cambia lo que se ve. La llamada se encola y se entrega después del evento de puntero, nunca dentro de Slint, así que no hay reentrada. Así no repites en Rust la geometría del `.slint`. Ejemplo real: el popover de `sound` (clics, filas de dispositivos y arrastre de sliders con `pointer-event` / `moved`). Un `TouchArea` que deba sobrevivir a los refrescos durante un arrastre va fuera de `if` / `for` (con `enabled`), porque un elemento recreado pierde el puntero.
- `pop_input(&mut self, WIn) -> bool`: el puntero sobre el popover, con coordenadas desde su caja de contenido, para lo que `action` no cubre (arrastrar un slider, la rueda). Los eventos llegan también a Slint, así que `TouchArea { has-hover }` sirve para los estados visuales. Los dos caminos pueden usarse a la vez.
- `seen(&mut self, on: bool)`: llega una vez al crearse (tras `configure`) y luego en cada cambio. Vale `false` cuando todos los docks están ocultos (una app a pantalla completa). Arranca o para aquí lo que solo debe correr mientras se ve (`media_levels_watch`).
- **Hilos**: nada bloqueante en el hilo de UI (red, WinRT, `system_stats`, `media_now`, `ai_usage`). Lanza un hilo y trae el resultado con `widgets::Inbox<T>`: guarda un `Inbox` en tu widget y pásale un `clone()` al hilo, que hace `put(v)` (guarda el valor y despierta el bucle). En `next_wake` combina `self.inbox.due()` con tu propia hora (`[a, b].into_iter().flatten().min()`), y en `on_wake` haz `if let Some(v) = self.inbox.take() { … }`. `due()` solo vence mientras hay un valor esperando, así que el bucle nunca gira en vacío. No devuelvas un `Instant` vencido mientras esperas: el bucle giraría al 100 %. Si tras `on_wake` tu `next_wake` sigue vencido, el registro lo avisa una vez por stderr (`next_wake() is still due after on_wake()`).
- **Suscripciones** (`system_watch` / `media_levels_watch`): **una por widget, no por dock**. Los datos son los mismos en todos los monitores y todos los docks dibujan la misma fila. Usa `to = "native/<widget id>"` e `id = 0`. Desuscribe en `Drop` (`system_unwatch(to, 0)`, `media_levels_unwatch(to, 0)`): el registro suelta el widget cuando se borra de los ajustes, y como el `alive()` del dock siempre devuelve `true`, sin ese `Drop` el productor no para nunca.

**Slint (`ui/widgets/<tipo>.slint`)**: exporta `<Tipo>View` y `<Tipo>Pop`, los dos `inherits Rectangle`, con **exactamente** estas propiedades (las pasan los despachadores de `mod.slint`):
- `<Tipo>View`: `in property <WData> d; in property <color> fg; in property <color> accent; in property <length> icon; in property <bool> top; in property <bool> hot; in property <bool> button;`. Mide lo que el contenido de la card: ancho `d.w` y alto el de la barra. `fg` es el color del texto del dock (oscuro sobre un glass claro), `icon` el tamaño de icono, `top` dice si el dock está arriba, `hot` si el puntero está encima (el `:hover`) y `button` si el diseño pide el hover como botón de Windows 7 (dibújalo si encaja, como el reloj).
- `<Tipo>Pop`: `in property <WData> d; in property <color> accent; callback action(string, float);`. Mide `w × h` del `PopView`. El fondo es oscuro y el texto `#fff`. `action` llega a `Widget::pop_action`.
- Documenta al principio del archivo qué significa cada índice de `d.s` / `d.n`, como hace `clock.slint`. Un índice fuera de rango vale `""` o `0`.
- Importa `WData` de `"card.slint"`. Nada de `for` sobre datos que cambien en cada frame. Las animaciones de Slint (`animate`) funcionan: el bucle pinta mientras están activas y luego vuelve a dormir.

**Colocación (ya hecha, para que sepas qué esperar)**:
- `place: "dock"`: dentro de la barra principal, tras los iconos, con un separador delante.
- `"tray"`: en la fila del tray, tras sus iconos.
- `"bubble"`: una burbuja de glass propia, o compartida con los widgets del mismo `group`. La clave en `bubbleOrder` es `w:<id>` o `g:<group>`, y dentro de la card van en el orden de la lista, con separadores.

El dock hace el hit-test y escala por DPI; tú solo trabajas en px lógicos de tu card.

**Comprobación**: `cargo check` y `cargo test -p zlagdock-core -p zlagdock-dock` (incluye `widget_types_agree`), con un test pequeño de tu lógica no trivial (parseo de opts, formato, layout). Para verlo: `cargo run -p zlagdock-dock --profile quick -- --dev-overlay --config-dir apps/dock/dev/widgets`, que arranca el dock y lee y escribe ahí `settings.json` y `state.json`, sin tocar `%APPDATA%\Z LAG Dock` (el `.gitignore` de esa carpeta solo deja versionado el fixture). Edita ese `settings.json` con el dock abierto y verás el cambio al momento. "Configurar widget…" abre el editor rápido, que escribe en la misma carpeta. Para medir: `target/release/ZLagDock.exe --dev-overlay --lift 90 --quit-after N`.
