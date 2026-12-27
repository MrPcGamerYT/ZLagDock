use super::*;

#[test]
fn system_icons() {
    assert_eq!(System::of("7820ae73-23e3-4229-82c1-e41cb67d5b9c"), Some(System::Volume));
    assert_eq!(System::of("7820AE75-23E3-4229-82C1-E41CB67D5B9C"), Some(System::Power));
    assert_eq!(System::of(r"C:\app.exe:1"), None);
    assert!(System::of(MIC).is_some_and(System::status) && !System::Volume.status());
    assert_eq!((sys_name(AWAKE), sys_name(HARDWARE)), (Some("awake"), Some("hardware")));
    // Every icon's settings name round-trips; the default system icons pin themselves on the bar,
    // the bell at the end.
    for s in System::ALL {
        assert_eq!(System::named(s.name()), Some(s));
    }
    assert_eq!(
        (System::of(NOTIFY).and_then(System::auto_pin), System::Bluetooth.auto_pin(), System::Volume.auto_pin(), System::Network.auto_pin(), System::Power.auto_pin(), System::Mic.auto_pin()),
        (Some(true), Some(false), Some(false), Some(false), Some(false), Some(false))
    );
    assert_eq!(sys_name(BLUETOOTH), Some("bluetooth"));
}

/// The hidden icons come out of the island the arrow is in, and go back into it.
#[test]
fn the_hidden_icons_pour_out_of_their_island() {
    crate::settings_app::headless::in_memory();
    let mut t = Tray::new(false, 1.0);
    let rect = RECT { left: 1500, top: 1030, right: 1700, bottom: 1070 };
    let ctx = TrayCtx { mon: RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, scale: 1.0, edge: Position::Bottom, bar: rect, left: 1520 };
    let island = (Seg::Tray, Origin { dock: Default::default(), rect, radius: 18.0, bg: slint::Color::from_rgb_u8(24, 25, 30) });
    let t0 = Instant::now();
    let mut n = 0;
    let mut run = |t: &mut Tray, frames: usize| {
        for _ in 0..frames {
            n += 7;
            t.pour_step(t0 + Duration::from_millis(n));
            slint::platform::update_timers_and_animations();
            t.frame();
        }
    };
    t.from = Some(island);
    t.open(ctx);
    run(&mut t, 100);
    let p = t.panel.as_ref().unwrap();
    assert!(p.pour.is_some() && !t.animating(), "nothing runs once it's open");
    let r = t.panel.as_ref().unwrap().rect;
    assert!(r.bottom < rect.top && r.left < rect.right && r.right > rect.left);
    if let Some(out) = std::env::var_os("ZLAGDOCK_SHOTS") {
        _ = out;
        crate::popups::pour::tests::picture("hidden-icons", (1920, 1080), rect, Some(rect), &t.panel.as_ref().unwrap().layer);
    }
    t.close();
    run(&mut t, 100);
    assert!(t.panel.is_none() && t.closing.is_none() && !t.animating());
    // Another design: the ordinary panel.
    t.open(ctx);
    assert!(t.panel.as_ref().unwrap().pour.is_none());
    t.close();
}

#[test]
fn bell_tips() {
    use notifications::NotifyNow;
    assert_eq!(bell_tip(NotifyNow { count: Some(3), dnd: false }, true), "3 notificaciones");
    assert_eq!(bell_tip(NotifyNow { count: Some(1), dnd: false }, false), "1 notification");
    assert_eq!(bell_tip(NotifyNow { count: Some(0), dnd: false }, true), "No hay notificaciones");
    assert_eq!(bell_tip(NotifyNow { count: Some(2), dnd: true }, true), "No molestar activado · 2 notificaciones");
    assert_eq!(bell_tip(NotifyNow { count: None, dnd: true }, false), "Do not disturb is on");
    assert_eq!(bell_tip(NotifyNow { count: None, dnd: false }, true), "Centro de notificaciones");
}

#[test]
fn the_row_changes_only_what_changed() {
    let k = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // One icon comes: only it is made.
    assert_eq!(patch(&k(&["a", "b", ""]), &k(&["a", "dnd", "b", ""])), Some(vec![Patch::Insert(1)]));
    // One goes: only it is dropped.
    assert_eq!(patch(&k(&["a", "dnd", "b", ""]), &k(&["a", "b", ""])), Some(vec![Patch::Remove(1)]));
    // One goes and another comes.
    assert_eq!(patch(&k(&["a", "b", ""]), &k(&["b", "c", ""])), Some(vec![Patch::Remove(0), Patch::Insert(1)]));
    // A drag: the same icons, rewritten in place.
    assert_eq!(patch(&k(&["a", "b", ""]), &k(&["b", "a", ""])), Some(vec![]));
    // Reordered while one comes: made again.
    assert_eq!(patch(&k(&["a", "b", ""]), &k(&["b", "a", "c", ""])), None);
    // The first time: everything comes.
    assert_eq!(patch(&[], &k(&["a", ""])), Some(vec![Patch::Insert(0), Patch::Insert(1)]));
}

#[test]
fn mic_tips() {
    let call = ["Contoso Meet".to_string()];
    assert_eq!(mic_tip(false, &call, true), "Contoso Meet está usando el micrófono · clic para silenciarlo");
    assert_eq!(mic_tip(true, &call, false), "Microphone muted (Contoso Meet) · click to unmute");
    assert_eq!(mic_tip(true, &[], true), "Micrófono silenciado · clic para activarlo");
    // Shown always: nobody uses it.
    assert_eq!(mic_tip(false, &[], true), "Micrófono activado · clic para silenciarlo");
}

#[test]
fn net_tips() {
    use sysicons::Net;
    let wifi = network::NetNow { kind: Net::Wifi, name: "Home-WiFi".into(), bars: Some(4), internet: Some(true), ..Default::default() };
    assert_eq!(net_tip(Net::Wifi, Some(&wifi), false), "Home-WiFi\nWi-Fi, excellent signal");
    assert_eq!(net_tip(Net::Wifi, Some(&wifi), true), "Home-WiFi\nWi-Fi, señal excelente");
    // Details of another connection: the kind alone.
    assert_eq!(net_tip(Net::Wired, Some(&wifi), false), "Connected by cable");
    let lost = network::NetNow { kind: Net::Wired, name: "Ethernet".into(), internet: Some(false), ..Default::default() };
    assert_eq!(net_tip(Net::Wired, Some(&lost), true), "Ethernet\nConectado por cable\nSin acceso a Internet");
    assert_eq!(net_tip(Net::Off, None, true), "Sin conexión");
}

#[test]
fn battery_tips() {
    let b = |charging, plugged, left| sysicons::BatteryNow { pct: 87, plugged, charging, saver: false, left };
    assert_eq!(battery_tip(&b(true, true, None), false), "Battery: 87% (charging)");
    assert_eq!(battery_tip(&b(false, true, None), true), "Batería: 87% (enchufada, sin cargar)");
    assert_eq!(battery_tip(&sysicons::BatteryNow { pct: 100, ..b(false, true, None) }, true), "Batería: 100% (cargada)");
    assert_eq!(battery_tip(&sysicons::BatteryNow { saver: true, ..b(false, false, None) }, false), "Battery: 87% · energy saver");
    assert_eq!(battery_tip(&b(false, false, Some(12_000)), false), "Battery: 87%, 3 h 20 min left");
    assert_eq!(battery_tip(&b(false, false, None), false), "Battery: 87%");
    // The text with the icon (taken out too: Settings' previews draw it the same way).
    assert_eq!(power_label(IconText::Time, &b(false, false, Some(7800))), ("2 h 10 min".to_string(), false, (0.0, 0.0)));
    assert_eq!(power_label(IconText::Time, &b(true, true, Some(7800))).0, "87%");
    assert_eq!(power_label(IconText::Inside, &b(false, false, None)), ("87".to_string(), true, (0.5 / 30.0, 26.0 / 30.0)));
    assert_eq!(volume_tip(Some(45), false, true), "Volumen: 45%");
    assert_eq!(volume_tip(Some(45), true, false), "Volume: muted");
    assert_eq!(volume_tip(None, false, true), "Volumen");
    let waves: Vec<u8> = [None, Some(0), Some(1), Some(33), Some(34), Some(66), Some(67), Some(100)].map(sysicons::volume_waves).into();
    assert_eq!(waves, [3, 0, 1, 1, 2, 2, 3, 3]);
    let icon = sysicons::volume_icon(3, false);
    assert!((icon.w, icon.h) == (32, 32) && icon.px.chunks(4).any(|p| p[3] > 0));
    assert_eq!(hours(45 * 60), "45 min");
}

#[test]
fn windows_8_1_look() {
    let l = Look::of("win8");
    assert_eq!(l, Look::WIN8);
    assert!(l.win8 && !l.win7 && !l.win10);
    assert_eq!((l.pin_icon, l.pin_w, l.chev_w), (16.0, 24.0, 24.0)); // 16 px icons every 24 px
    // 4 columns of 24 px cells, 12 px in: 12 + 96 + 12 wide; one row, no footer.
    assert_eq!(l.panel(3), (120.0, 12.0 + 24.0 + 12.0));
    assert_eq!(l.cell_at(12.0 + 25.0, 13.0, 3), Some(1));
    assert_eq!(l.cell_at(12.0 + 73.0, 13.0, 3), None); // no fourth icon
    // The other styles don't take it.
    assert!(!Look::of("win10").win8 && !Look::of("modern").win8 && !Look::of("").win8);
}

#[test]
fn halo_rings_a_glyph() {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(3, 3);
    buf.make_mut_slice()[4] = Rgba8Pixel { r: 255, g: 255, b: 255, a: 255 }; // the middle pixel
    halo(&mut buf, 1);
    let px = buf.as_slice();
    assert_eq!((px[4].r, px[4].a), (255, 255)); // the glyph is untouched
    assert!(px.iter().enumerate().all(|(i, p)| i == 4 || (p.r == 0 && p.a == 89))); // 0.35 black all round
    let mut empty = SharedPixelBuffer::<Rgba8Pixel>::new(2, 2);
    halo(&mut empty, 1);
    assert!(empty.as_slice().iter().all(|p| p.a == 0));
}

#[test]
fn ink_darkens_white_glyphs() {
    let px = |r, g, b| Rgba8Pixel { r, g, b, a: 255 };
    let of = |own, all: [Rgba8Pixel; 2]| {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(2, 1);
        buf.make_mut_slice().copy_from_slice(&all);
        ink(&mut buf, own);
        [buf.as_slice()[0], buf.as_slice()[1]]
    };
    let (white, green, dark) = (px(255, 255, 255), px(60, 200, 90), px(0x15, 0x17, 0x1c));
    assert_eq!(of(true, [white, green]), [dark, green]); // the battery's level keeps its colour
    assert_eq!(of(false, [white, white]), [dark, dark]);
    assert_eq!(of(false, [white, green]), [white, green]); // an app's icon in colour
}

#[test]
fn panel_cells() {
    let m = Look::MODERN;
    assert_eq!(m.cell_at(10.0, 10.0, 5), Some(0));
    assert_eq!(m.cell_at(8.0 + 42.0 + 1.0, 9.0, 5), Some(1));
    assert_eq!(m.cell_at(8.0 + 38.5, 9.0, 5), None); // the gap between cells
    assert_eq!(m.cell_at(9.0, 8.0 + 42.0 + 1.0, 5), Some(4));
    assert_eq!(m.cell_at(9.0, 8.0 + 42.0 + 1.0, 4), None); // no fifth icon
    assert_eq!(m.cell_at(2.0, 2.0, 5), None); // padding
    assert_eq!(m.panel(5), (180.0, 8.0 + 80.0 + 22.0));
    // Windows 7's: 6 + 8 px in, 32 px cells, 3 columns; 6 + 8 + 96 + 8 + 6 wide.
    let w = Look::WIN7;
    assert_eq!(w.cell_at(14.0 + 33.0, 15.0, 5), Some(1));
    assert_eq!(w.cell_at(15.0, 14.0 + 33.0, 5), Some(3));
    assert_eq!(w.panel(4).0, 124.0);
}
