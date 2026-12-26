use super::*;

#[test]
fn hits_search_and_placement() {
    // Classic: rows, "All Programs", places past their line, shut down and its arrow.
    let c = Geo::CLASSIC;
    assert_eq!(c.hit(20.0, LIST_Y + 1.0), Some(Hot::Row(0)));
    assert_eq!(c.hit(20.0, LIST_Y + ROW_H * 2.5), Some(Hot::Row(2)));
    assert_eq!(c.hit(20.0, LIST_Y + ROW_H * ROWS as f32 + 1.0), None); // between the list and "All Programs"
    assert_eq!(c.hit(20.0, MORE_Y + 5.0), Some(Hot::More));
    assert_eq!(c.hit(20.0, SHUT_Y + 5.0), None); // the search line
    assert_eq!(c.hit(c.search[0] + c.search[2] - 5.0, SHUT_Y + 5.0), Some(Hot::Clear)); // its ×
    assert_eq!(c.hit(PLACE_X + 5.0, place_y(1) + 1.0), Some(Hot::Place(1)));
    for s in PLACE_SEPS {
        assert_eq!(c.hit(PLACE_X + 5.0, place_y(s) - 3.0), None); // the line
        assert_eq!(c.hit(PLACE_X + 5.0, place_y(s) + 1.0), Some(Hot::Place(s)));
    }
    assert_eq!(place_y(5) - place_y(4), PLACE_H + 10.0);
    assert_eq!(c.hit(SHUT_X + 5.0, SHUT_Y + 5.0), Some(Hot::Power(SHUTDOWN)));
    assert_eq!(POWER[SHUTDOWN].3, "shutdown");
    assert_eq!(c.hit(SHUT_X + c.shut_w + 5.0, SHUT_Y + 5.0), Some(Hot::Arrow));
    // The submenu: rows 22 tall, 7 px more past its line (after the third).
    let [sx, sy, sh] = c.sub(SUB.len());
    assert_eq!(c.sub_hit(sx + 5.0, sy + 3.0 + 22.0 * 2.0 + 1.0, SUB.len()), Some(2));
    assert_eq!(c.sub_hit(sx + 5.0, sy + 3.0 + 22.0 * 3.0 + 2.0, SUB.len()), None); // the line
    assert_eq!(c.sub_hit(sx + 5.0, sy + 3.0 + 22.0 * 3.0 + 8.0, SUB.len()), Some(3));
    assert_eq!(c.sub_hit(sx + 5.0, sy + 2.0, SUB.len()), None);
    let [_, sy5, _] = c.sub(5);
    assert_eq!(c.sub_hit(sx + 5.0, sy5 + sub_row(5) + 1.0, 5), None); // no Hibernate row
    assert_eq!(sy + sh, SHUT_Y - 2.0);
    let t = Geo::TREE;
    assert_eq!(t.hit(20.0, LIST_Y + TREE_H * 3.5), Some(Hot::Row(3)));
    // Everything in its place: lists over "All Programs" and its line, inside the pane; the
    // places over the submenu; the picture inside the window's top margin; bottom row in the box.
    assert!(LIST_Y + ROW_H * ROWS as f32 <= MORE_Y - 8.0 && LIST_Y + TREE_H * TREE_ROWS as f32 <= MORE_Y - 8.0);
    assert!(MORE_Y + MORE_H <= PANE[1] + PANE[3] && LIST_X + CELL_W + 7.0 <= RIGHT_X);
    assert!(place_y(PLACES.len() - 1) + PLACE_H <= sy && sx >= 0.0);
    assert!(c.pad_y + FRAME[1] >= 0.0 && FRAME[0] + 56.0 <= BOX_W);
    assert!(SHUT_Y > PANE[1] + PANE[3] && SHUT_Y + 24.0 <= BOX_H && SHUT_X + c.shut_w + ARROW_W <= BOX_W - 6.0);
    // The right column by keyboard.
    let last = PLACES.len() - 1;
    assert_eq!(column(None, VK_RIGHT), Some(Some(Hot::Place(0))));
    assert_eq!(column(Some(Hot::Row(3)), VK_DOWN), None); // the list's
    assert_eq!(column(Some(Hot::Place(0)), VK_UP), Some(Some(Hot::Place(0))));
    assert_eq!(column(Some(Hot::Place(last)), VK_DOWN), Some(Some(Hot::Power(SHUTDOWN))));
    assert_eq!(column(Some(Hot::Power(SHUTDOWN)), VK_RIGHT), Some(Some(Hot::Arrow)));
    assert_eq!(column(Some(Hot::Arrow), VK_UP), Some(Some(Hot::Place(last))));
    assert_eq!(column(Some(Hot::Place(2)), VK_LEFT), Some(None));
    assert_eq!(column(Some(Hot::Place(2)), VK_RIGHT), Some(Some(Hot::Place(2))));
    // Grid: the list on the left, the user over it, power at the strip's end, the folders in a
    // row at the panel's bottom; the flyout under power, inside the box.
    let g = Geo::GRID;
    assert_eq!(g.hit(g.list_x + 5.0, g.list_y + g.cell_h * 2.5), Some(Hot::Row(2)));
    assert_eq!(g.hit(G_LEFT + 40.0, g.list_y + 1.0), None); // the panel isn't the list
    assert_eq!(g.hit(g.user[0] + 5.0, g.user[1] + 5.0), Some(Hot::User));
    assert_eq!(g.hit(g.power_x + 5.0, g.power_y + 5.0), Some(Hot::Arrow));
    assert_eq!(g.hit(g_places_x() + G_PLACE * 6.0 + 5.0, G_PLACES_Y + 5.0), Some(Hot::Rail(6)));
    assert_eq!(g.hit(g_places_x() + G_PLACE + 38.0, G_PLACES_Y + 5.0), None); // between two
    assert!(g.list_y + g.rows as f32 * g.cell_h <= g.h && g.list_x + g.cell_w <= G_LEFT && g.user[0] + 38.0 + g.user[2] <= g.search[0]);
    assert!(g_places_x() >= G_PANEL[0] && G_PLACES_Y + 36.0 <= G_PANEL[1] + G_PANEL[3] && G_PANEL[0] + G_PANEL[2] <= G_W);
    assert!(G_GEO.x + 5.0 * G_GEO.w <= G_PANEL[0] + G_PANEL[2] && g.search[0] + g.search[2] < g.power_x);
    let ([fx, fy, fw, fh], _) = g.tsub();
    assert!(fx >= 0.0 && fx + fw <= G_W && fy + fh <= G_H && fy >= g.power_y + 36.0);
    assert_eq!((g.tsub_hit(fx + 5.0, fy + 5.0), g.tsub_hit(fx + 5.0, fy + fh - 5.0), g.tsub_hit(fx + 5.0, fy + 1.0)), (Some(0), Some(POWER.len() - 1), None));
    // Full: as many columns as fit, centred; the user beside the power row.
    let f = Geo::full(1920.0, 1000.0, 80.0);
    assert_eq!((f.cols, f.rows, f.list_x), (15, 7, 60.0));
    assert_eq!(f.hit(60.0 + 120.0 * 14.0 + 1.0, 129.0), Some(Hot::Row(14)));
    assert_eq!(f.hit(59.0, 129.0), None);
    assert_eq!(f.hit(f.power_x + 1.0, f.power_y + 1.0), Some(Hot::Power(0)));
    assert!(f.user[0] + 38.0 + f.user[2] < f.power_x && f.search[1] > f.power_y + 32.0);
    assert_eq!(fold("Música ÑU"), "musica nu");
    assert_eq!(url("a b&ñ"), "a%20b%26%C3%B1");
    let mon = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
    let bar = RECT { left: 0, top: 740, right: 1000, bottom: 790 };
    let at = |kind, up, bar| {
        let (_, p, s) = layout(kind, "", 0, bar, up, mon, 1.0, 80.0);
        (p.x, p.y, s.cx, s.cy)
    };
    // Classic: 412 + 2 × 14 wide; 535 + 30 (the picture's overhang) + 14 tall.
    assert_eq!(at(Kind::Classic, true, bar), (-6, 740 - 6 - 579 + 14, 440, 579)); // tile at the left edge: box 8 px in, above the bar
    let x = |kind, place, tile| layout(kind, place, tile, bar, true, mon, 1.0, 80.0).1.x;
    assert_eq!(x(Kind::Classic, "", 300), 300 - 14); // box's left edge on the tile's
    assert_eq!(x(Kind::Classic, "", 990), 1000 - 440 + 14 - 8); // clamped at the right
    // The user's place wins over the button; the grid's own is the centre.
    assert_eq!(x(Kind::Classic, "left", 300), 8 - 14);
    assert_eq!(x(Kind::Classic, "center", 300), (1000 - 440) / 2);
    assert_eq!(x(Kind::Classic, "right", 300), 1000 - 440 + 14 - 8);
    assert_eq!(x(Kind::Grid, "button", 100), 100 - 14);
    assert_eq!(at(Kind::Grid, true, bar), ((1000 - 788) / 2, 740 - 6 - 668 + 14, 788, 668)); // centred
    assert_eq!(at(Kind::Full, true, bar), (0, 0, 1000, 740)); // all but the dock
    let top = RECT { left: 0, top: 10, right: 1000, bottom: 60 };
    assert_eq!(at(Kind::Full, false, top), (0, 60, 1000, 740));
    // Beside a bar at the left edge: its box next to the bar, its top on the Start tile's.
    let side = RECT { left: 10, top: 0, right: 60, bottom: 800 };
    let (_, p, s) = layout_at(Kind::Classic, "", 100, side, Position::Left, mon, 1.0, 80.0);
    assert_eq!((p.x + 14, p.y + Geo::CLASSIC.pad_y.round() as i32), (60 + 6, 100));
    assert!(p.y + s.cy - 14 <= 800 - 8);
    // ...at the right edge, left of it; full: the monitor but the bar's side.
    let side = RECT { left: 940, top: 0, right: 990, bottom: 800 };
    let (_, p, s) = layout_at(Kind::Classic, "", 100, side, Position::Right, mon, 1.0, 80.0);
    assert_eq!(p.x + s.cx - 14, 940 - 6);
    let (_, p, s) = layout_at(Kind::Full, "", 100, side, Position::Right, mon, 1.0, 80.0);
    assert_eq!((p.x, p.y, s.cx, s.cy), (0, 0, 940, 800));
    assert_eq!(at(Kind::Grid, false, top), ((1000 - 788) / 2, 60 + 6 - 14, 788, 668));
    // Under a top bar, the classic picture's top clears the bar.
    let (_, y, _, _) = at(Kind::Classic, false, top);
    assert!(y as f32 + Geo::CLASSIC.pad_y + FRAME[1] >= 60.0 + 4.0);
}

#[test]
fn windows10_menu() {
    let p = |n: &str| Prog { name: n.into(), key: format!("k:{n}") };
    // The rail, bottom-aligned: user, three launchers, power; nothing over it (the hamburger).
    let g = Geo::TILES;
    assert_eq!(g.rail_hit(10.0, rail_y(0) + 1.0), Some(Hot::User));
    assert_eq!(g.rail_hit(10.0, rail_y(3) + 1.0), Some(Hot::Rail(2)));
    assert_eq!(g.rail_hit(10.0, T_H - 1.0), Some(Hot::Arrow));
    assert_eq!(g.rail_hit(10.0, 20.0), None);
    assert_eq!(g.rail_hit(T_RAIL + 1.0, T_H - 1.0), None);
    // The list is right of the rail, under the search strip; the flyout over the power button.
    assert_eq!(g.hit(T_LIST_X + 5.0, T_LIST_Y + 1.0), Some(Hot::Row(0)));
    assert_eq!(g.hit(T_LIST_X + 5.0, 10.0), None);
    let ([_, sy, _, sh], _) = g.tsub();
    assert_eq!(sy + sh, T_H - 48.0);
    assert_eq!((g.tsub_hit(5.0, sy + 1.0), g.tsub_hit(5.0, sy + 85.0), g.tsub_hit(T_SUB_W + 1.0, sy + 1.0)), (Some(0), Some(2), None));
    assert!(T_LIST_Y + T_ROWS as f32 * T_ROW <= T_H && T_LIST_X + T_CELL_W <= T_X && T_X + 3.0 * T_TILE + 2.0 * T_GAP <= T_W);
    // Letters: one heading per initial, "#" for the rest; folders among the programs A–Z, an
    // open one's programs under it.
    let app = |n: &str| Node::Item(Prog { name: n.into(), key: format!("k:{n}") });
    let tree = [Node::Folder { name: "Bits".into(), kids: vec![app("Verifier")] }, app("Alarmas"), app("Ápice"), app("Calc"), app("7-Zip")];
    let l = lettered(&tree, &HashSet::new(), &[], "New");
    assert_eq!(l.iter().map(|x| (x.name.as_str(), x.head)).collect::<Vec<_>>(), [("#", true), ("7-Zip", false), ("A", true), ("Alarmas", false), ("Ápice", false), ("B", true), ("Bits", false), ("C", true), ("Calc", false)]);
    let l = lettered(&tree, &HashSet::from(["\\Bits".to_string()]), &[], "New");
    assert_eq!(l.iter().filter(|x| !x.head).map(|x| (x.name.as_str(), x.depth)).collect::<Vec<_>>(), [("7-Zip", 0), ("Alarmas", 0), ("Ápice", 0), ("Bits", 0), ("Verifier", 1), ("Calc", 0)]);
    // Recently added: their own group first.
    let l = lettered(&tree, &HashSet::new(), &[Prog { name: "Calc".into(), key: "k:Calc".into() }], "New");
    assert_eq!(l.iter().take(4).map(|x| (x.name.as_str(), x.head)).collect::<Vec<_>>(), [("New", true), ("Calc", false), ("#", true), ("7-Zip", false)]);
    // Tiles: 3 columns 104 apart, a heading per group, the used ones minus the pinned.
    let (t, h) = tile_cells(&T_GEO, &[p("a"), p("b"), p("c"), p("d")], &[p("B"), p("x")], "Pinned", "Used");
    assert_eq!(t.iter().map(|c| (c.name.as_str(), c.x, c.y)).collect::<Vec<_>>(), [("a", T_X, 50.0), ("b", T_X + 104.0, 50.0), ("c", T_X + 208.0, 50.0), ("d", T_X, 154.0), ("x", T_X, 50.0 + 2.0 * 104.0 + 4.0 + T_HEAD)]);
    assert_eq!(h.iter().map(|(y, l)| (*y, l.as_str())).collect::<Vec<_>>(), [(14.0, "Pinned"), (50.0 + 2.0 * 104.0 + 4.0, "Used")]);
    assert!(tile_cells(&T_GEO, &[], &[], "a", "b").0.is_empty());
    assert!(t.iter().all(|c| c.y + T_TILE <= T_H));
}

#[test]
fn windows81_screen() {
    let p = |n: &str| Prog { name: n.into(), key: format!("k:{n}") };
    // Rows of medium tiles: Microsoft's rule, 6 at most, 2 at least.
    assert_eq!((w8_rows(768.0), w8_rows(1032.0), w8_rows(2000.0), w8_rows(300.0)), (3, 5, 6, 2));
    // Sizes in units; unknown ones are medium.
    assert_eq!((w8_span("small"), w8_span("medium"), w8_span("wide"), w8_span("large"), w8_span("huge")), ((1, 1), (2, 2), (4, 2), (4, 4), (2, 2)));
    // Four smalls make a medium's square; mediums go two to a row, down the column, then the next one.
    assert_eq!(w8_pack(&[(1, 1); 4], 6), (vec![(0, 0), (1, 0), (0, 1), (1, 1)], 2));
    assert_eq!(w8_pack(&[(1, 1); 5], 6).0[4], (2, 0)); // the fifth: the next medium's square
    assert_eq!(w8_pack(&[(2, 2); 4], 6), (vec![(0, 0), (2, 0), (0, 2), (2, 2)], 4));
    assert_eq!(w8_pack(&[(2, 2); 7], 6).0[6], (4, 0));
    // A wide one first: the smalls under it, the medium beside them.
    assert_eq!(w8_pack(&[(4, 2), (1, 1), (1, 1), (2, 2)], 6), (vec![(0, 0), (0, 2), (1, 2), (2, 2)], 4));
    // A large one needs 4 rows; the next one goes beside it; with 4 rows (2 mediums) it still fits.
    assert_eq!(w8_pack(&[(4, 4), (4, 4)], 6), (vec![(0, 0), (4, 0)], 8));
    assert_eq!(w8_pack(&[(4, 4)], 4), (vec![(0, 0)], 4));
    assert_eq!(w8_pack(&[(4, 4), (2, 2)], 4).0, vec![(0, 0), (4, 0)]);
    assert_eq!(w8_pack(&[], 6), (Vec::new(), 0));
    // The screen: 1366 × 768 minus nothing here.
    let g = Geo::win8(1366.0, 768.0, 80.0);
    let sizes: BTreeMap<String, String> = [("k:a", "wide"), ("k:b", "small"), ("k:c", "small")].map(|(k, v)| (k.to_string(), v.to_string())).into_iter().collect();
    let (t, h, right) = w8_cells(&g, &[p("a"), p("b"), p("c"), p("d")], &[p("B"), p("x")], &sizes, "Pinned", "Used");
    let cells = t.iter().map(|c| (c.name.as_str(), c.x, c.y, c.w, c.h)).collect::<Vec<_>>();
    // x = 120, first row 185; a wide 310 × 150; smalls 70 square, 80 apart; a medium 150 square
    // beside them; the second group 70 past the first's 310 (120 + 4 × 80 + 60 - 10 = 490 + 10),
    // its first tile wide.
    assert_eq!(cells, [("a", 120.0, 185.0, 310.0, 150.0), ("b", 120.0, 345.0, 70.0, 70.0), ("c", 200.0, 345.0, 70.0, 70.0), ("d", 280.0, 345.0, 150.0, 150.0), ("x", 500.0, 185.0, 310.0, 150.0)]);
    assert_eq!(h.iter().map(|(x, y, l)| (*x, *y, l.as_str())).collect::<Vec<_>>(), [(120.0, 145.0, "Pinned"), (500.0, 145.0, "Used")]);
    assert_eq!(right, 810.0);
    // The most used fill a column (3 rows of 2 mediums, the wide first one counting as 2); with
    // nothing pinned, two columns.
    let many: Vec<Prog> = (0..30).map(|i| p(&format!("u{i}"))).collect();
    assert_eq!(w8_cells(&g, &[p("a")], &many, &BTreeMap::new(), "P", "U").0.len(), 1 + 5);
    let (t, _, _) = w8_cells(&g, &[], &many, &BTreeMap::new(), "P", "U");
    assert_eq!((t.len(), t.iter().map(|c| c.x).fold(0.0, f32::max)), (11, 120.0 + 4.0 * 80.0 + 160.0));
    // Tile colours: a red icon gives a mid-dark red, a grey one none (the accent).
    let icon = |c: [u8; 4]| {
        let mut b = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 4);
        b.make_mut_bytes().copy_from_slice(&c.repeat(16));
        Image::from_rgba8(b)
    };
    assert_eq!(w8_color(&icon([230, 30, 30, 255])), Some(slint::Color::from_rgb_u8(184, 24, 24)));
    assert_eq!((w8_color(&icon([128, 128, 128, 255])), w8_color(&icon([230, 30, 30, 0]))), (None, None));
    assert_eq!(w8_shade(255.0, 255.0, 200.0), slint::Color::from_rgb_u8(184, 184, 83)); // pale: saturated up to 0.55
    // Nothing pinned nor used: no tiles, no titles; the content ends at its left margin.
    let (t, h, right) = w8_cells(&g, &[], &[], &BTreeMap::new(), "a", "b");
    assert!(t.is_empty() && h.is_empty() && right == W8_LEFT);
    // A tile stays on the screen's rows: under a 6-unit grid the lowest ends above the arrow.
    assert!(cells.iter().all(|c| c.2 + c.4 <= g.h - 2.0 * W8_ARROW));
    // Controls: the user top right (Start only), the round arrow bottom left, the sort button (Apps only).
    assert_eq!(g.w8_ctl(false, false, g.user[0] + 5.0, 70.0), Some(Hot::User));
    assert_eq!(g.w8_ctl(true, true, g.user[0] + 5.0, 70.0), None);
    // Power and search right of the picture (centres 1240 and 1298 on 1366, as 8.1 Update's);
    // power's menu centred under it, inside the screen, its rows past an 8 px margin.
    assert_eq!((g.w8_ctl(false, false, 1240.0, 80.0), g.w8_ctl(false, false, 1298.0, 80.0), g.w8_ctl(true, false, 1240.0, 80.0)), (Some(Hot::Arrow), Some(Hot::Find), None));
    assert_eq!(g.w8_ctl(false, false, 1215.0, 80.0), None); // between the picture and power
    let ([sx, sy, sw, sh], _) = g.tsub();
    assert_eq!((sx, sy, sw, sh), (1160.0, 110.0, 160.0, 136.0));
    assert_eq!((g.tsub_hit(1200.0, sy + 4.0), g.tsub_hit(1200.0, sy + 9.0), g.tsub_hit(1200.0, sy + 8.0 + 2.0 * 40.0 + 1.0)), (None, Some(0), Some(2)));
    assert_eq!(flyout(Kind::Win8)[1].3, "shutdown");
    assert_eq!(g.w8_ctl(false, false, W8_LEFT + 5.0, g.power_y + 5.0), Some(Hot::Apps));
    assert_eq!(g.w8_ctl(true, true, 130.0, W8_SORT_Y + 5.0), Some(Hot::Sort));
    assert_eq!((g.w8_ctl(true, false, 130.0, W8_SORT_Y + 5.0), g.w8_ctl(false, true, 130.0, W8_SORT_Y + 5.0)), (None, None));
    assert!(g.power_y + W8_ARROW <= g.h && g.power_y > W8_TOP + 3.0 * 160.0 - W8_GAP);
    // Apps: columns of `rows` apps, 250 wide, 20 apart; scrolling moves them under the pointer.
    assert_eq!(g.rows, 11);
    assert_eq!(g.w8_app_at(0.0, 130.0, W8_TOP + 1.0), Some(0));
    assert_eq!(g.w8_app_at(0.0, 130.0 + 245.0, W8_TOP + 1.0), None); // between two columns
    assert_eq!(g.w8_app_at(0.0, 400.0, W8_TOP + 2.0 * W8_APP_H + 1.0), Some(11 + 2));
    assert_eq!(g.w8_app_at(270.0, 130.0, W8_TOP + 2.0 * W8_APP_H + 1.0), Some(11 + 2));
    assert_eq!((g.w8_app_at(0.0, 100.0, W8_TOP + 1.0), g.w8_app_at(0.0, 130.0, 100.0), g.w8_app_at(0.0, 130.0, W8_TOP + 11.0 * W8_APP_H + 1.0)), (None, None, None));
    assert!(g.search[0] + g.search[2] <= g.w - W8_LEFT && g.user[0] + 40.0 <= g.w);
    // Over the whole monitor, the bar too (the full one stops at the bar).
    let mon = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
    let bar = RECT { left: 0, top: 740, right: 1000, bottom: 790 };
    let (g, pos, size) = layout(Kind::Win8, "", 300, bar, true, mon, 1.0, 80.0);
    assert_eq!((g.kind, pos.x, pos.y, size.cx, size.cy, g.w, g.h), (Kind::Win8, 0, 0, 1000, 800, 1000.0, 800.0));
    let top = RECT { left: 0, top: 10, right: 1000, bottom: 60 };
    assert_eq!((layout(Kind::Win8, "", 300, top, false, mon, 2.0, 80.0).1.y, layout(Kind::Full, "", 300, top, false, mon, 2.0, 80.0).1.y), (0, 60));
    assert_eq!(layout(Kind::Full, "", 300, bar, true, mon, 1.0, 80.0).2.cy, 740);
}

#[test]
fn classic_lists() {
    let p = |n: &str| Prog { name: n.into(), key: format!("k:{n}") };
    // Pins, a line, the frequent ones not pinned (keys compared ignoring case).
    let v = home(&[p("a"), p("b")], &[p("B"), p("c")]);
    assert_eq!(v.iter().map(|l| (l.name.as_str(), l.sep)).collect::<Vec<_>>(), [("a", false), ("b", true), ("c", false)]);
    assert!(!home(&[p("a")], &[]).last().unwrap().sep); // no line under nothing
    assert_eq!(home(&[], &(0..20).map(|i| p(&i.to_string())).collect::<Vec<_>>()).len(), ROWS);
    // All Programs: an expanded folder's items under it, 1 deeper.
    let tree = [Node::Folder { name: "F".into(), kids: vec![Node::Item(p("x"))] }, Node::Item(p("y"))];
    let mut out = Vec::new();
    flat(&tree, "", 0, &HashSet::new(), &mut out);
    assert_eq!(out.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["F", "y"]);
    out.clear();
    flat(&tree, "", 0, &HashSet::from(["\\F".to_string()]), &mut out);
    assert_eq!(out.iter().map(|l| (l.name.as_str(), l.depth, l.folder)).collect::<Vec<_>>(), [("F", 0, Some(true)), ("x", 1, None), ("y", 0, None)]);
}

/* ---------------- search, board, side ---------------- */

fn named(n: usize, what: &str) -> Vec<Prog> {
    (0..n).map(|i| Prog { name: format!("{what} {i}"), key: format!("{what}{i}") }).collect()
}

/// Whatever they show, on any screen: nothing out of the box or over something else.
#[test]
fn cards_fit() {
    let inside = |g: &Geo, [x, y, w, h]: [f32; 4]| x >= 0.0 && y >= 0.0 && x + w <= g.w + 0.5 && y + h <= g.h + 0.5;
    let apart = |a: [f32; 4], b: [f32; 4]| a[0] + a[2] <= b[0] + 0.5 || b[0] + b[2] <= a[0] + 0.5 || a[1] + a[3] <= b[1] + 0.5 || b[1] + b[3] <= a[1] + 0.5;
    for (w, h, k) in [(1920, 1080, 1.0), (3840, 2160, 1.5), (1366, 768, 1.0), (1366, 768, 1.25), (1920, 1080, 2.0), (1280, 720, 1.5)] {
        let mon = RECT { left: 0, top: 0, right: w, bottom: h };
        let t = (48.0 * k) as i32;
        for (edge, bar) in [(Position::Bottom, RECT { top: h - t, ..mon }), (Position::Top, RECT { bottom: t, ..mon }), (Position::Left, RECT { right: t, ..mon }), (Position::Right, RECT { left: w - t, ..mon })] {
            for kind in [Kind::Search, Kind::Board, Kind::Side] {
                let (g, at, _) = layout_at(kind, "", 0, bar, edge, mon, k, 120.0);
                for (pins, freq, files) in [(0, 0, 0), (3, 0, 0), (0, 5, 3), (12, 13, 10), (60, 20, 10)] {
                    for show in [Show::Home, Show::All, Show::Found] {
                        let (p, f, r) = (named(pins, "pin"), named(freq, "used"), named(files, "file"));
                        let (g, c) = arrange(&g, show, &Lists { pins: &p, freq: &f, files: &r, names: ["Pinned", "Most used", "Recent files"] }, 100.0);
                        assert!(kind != Kind::Search || g.h == g.tall, "it changes size as one types");
                        let why = format!("{kind:?} {show:?} {w}x{h} at {k}, bar {edge:?}, {pins} {freq} {files}");
                        let tiles: Vec<[f32; 4]> = c.tiles.iter().map(|t| [t.x, t.y, t.w, t.h]).collect();
                        let ctl: Vec<[f32; 4]> = c.controls.iter().map(|c| c.1).collect();
                        assert!(tiles.iter().chain(&ctl).chain(&c.cards).all(|&r| inside(&g, r)), "out of the box: {why}");
                        let all: Vec<[f32; 4]> = tiles.iter().chain(&ctl).copied().collect();
                        assert!((0..all.len()).all(|i| (0..i).all(|j| apart(all[i], all[j]))), "one over another: {why}");
                        assert!((0..c.cards.len()).all(|i| (0..i).all(|j| apart(c.cards[i], c.cards[j]))), "cards: {why}");
                        assert!(inside(&g, g.tsub().0), "power's menu: {why}");
                        if show != Show::Home || kind == Kind::Side {
                            assert!(g.rows >= 3 && inside(&g, [g.list_x, g.list_y, g.cols as f32 * g.cell_w, g.rows as f32 * g.cell_h]), "the list: {why}");
                            assert!(tiles.iter().all(|t| t[1] + t[3] <= g.list_y), "tiles over the list: {why}");
                        }
                        // Clear of the bar and the screen's edges.
                        let (x, y) = (at.x as f32 / k + g.pad, at.y as f32 / k + g.pad_y);
                        let room = [bar.right % w, bar.bottom % h, if edge == Position::Right { bar.left } else { w }, if edge == Position::Bottom { bar.top } else { h }].map(|v| v as f32 / k);
                        assert!(x > room[0] + 4.0 && y > room[1] + 4.0 && x + g.w < room[2] - 4.0 && y + g.h < room[3] - 4.0, "over the bar or the edge: {why}");
                    }
                }
            }
        }
    }
}

/// The arrow keys walk the cards, then the side panel's list; the letters jump in it.
#[test]
fn keys_walk_the_cards() {
    crate::settings_app::headless::in_memory();
    let mut apps = Apps::new(64);
    let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    let mut open = |menu: &str| {
        let list: Vec<String> = ('A'..='Z').flat_map(|c| [format!("{c} one"), format!("{c} two")]).collect();
        let mut st = Start { pins: named(9, "pin"), files: vec![Recent { prog: named(1, "file").remove(0), when: Default::default() }], ..Default::default() };
        st.apps = list.iter().map(|n| (n.clone(), n.clone(), fold(n))).collect();
        st.tree = list.iter().map(|n| Node::Item(Prog { name: n.clone(), key: n.clone() })).collect();
        let s = Settings { start_menu: menu.into(), search_index: false, ..zlagdock_core::settings::parse(None) };
        st.build(&mut apps, RECT { top: 1032, ..mon }, None, 0, &menu::At { dock: "main".into(), mon, scale: 1.0, hz: 60, up: true, edge: Position::Bottom }, &s);
        st.frame(&mut apps); // the tiles take keys and clicks from here on
        st
    };
    let mut st = open("board");
    let mut apps = Apps::new(64);
    let mut key = |st: &mut Start, k: VIRTUAL_KEY| {
        _ = st.msg(Msg::Key(k.0 as u32), &mut apps);
        st.open.as_ref().map(|o| (o.hot, o.picked, o.sel, o.top))
    };
    let hot = |s: Option<(Option<Hot>, bool, usize, usize)>| s.unwrap().0;
    // Seven pins to a row, then two; the recent file under them.
    assert_eq!(hot(key(&mut st, VK_DOWN)), Some(Hot::Tile(0)));
    assert_eq!(hot(key(&mut st, VK_RIGHT)), Some(Hot::Tile(1)));
    assert_eq!(hot(key(&mut st, VK_DOWN)), Some(Hot::Tile(8)));
    assert_eq!(hot(key(&mut st, VK_DOWN)), Some(Hot::Tile(9)));
    // Up to the user, and power in line with it: Enter opens its menu.
    for _ in 0..2 {
        key(&mut st, VK_UP);
    }
    assert_eq!(hot(key(&mut st, VK_UP)), Some(Hot::User));
    assert_eq!(hot(key(&mut st, VK_RIGHT)), Some(Hot::Arrow));
    key(&mut st, VK_RETURN);
    assert_eq!(hot(key(&mut st, VK_DOWN)), Some(Hot::Sub(0)));
    key(&mut st, VK_ESCAPE);
    assert!(st.open.as_ref().is_some_and(|o| !o.sub));
    assert!(key(&mut st, VK_ESCAPE).is_none()); // closed

    // The side panel: the pins, down to the list, and back up to them.
    let mut st = open("side");
    let mut at = key(&mut st, VK_DOWN);
    for _ in 0..2 {
        at = key(&mut st, VK_DOWN);
    }
    assert!(at.is_some_and(|a| a.1 && a.2 == 1), "{at:?}"); // past "A"
    assert_eq!(hot(key(&mut st, VK_UP)), Some(Hot::Tile(8)));
    // The letter M: its heading on top.
    let o = st.open.as_ref().unwrap();
    let [x, y, h] = o.g.rail(o.letters.len()).unwrap();
    let to = ((x + D_RAIL / 2.0 + o.g.pad) as i32, (y + 12.5 * h + o.g.pad_y) as i32);
    assert_eq!(o.hot_at(to.0, to.1), Some(Hot::Letter(12)));
    let mut apps = Apps::new(64);
    _ = st.msg(Msg::Down(Button::Left, to.0, to.1), &mut apps);
    _ = st.msg(Msg::Up(Button::Left, to.0, to.1), &mut apps);
    let o = st.open.as_ref().unwrap();
    assert_eq!((o.top, o.lines[o.top].name.as_str()), (36, "M"));
}

/* ---------------- pictures ---------------- */

/// An invented app's icon: a white shape on a coloured plate, as an .ico the shell can read.
pub(crate) fn plate(at: &std::path::Path, i: usize) {
    const HUES: [[f32; 3]; 9] = [[79., 140., 255.], [255., 107., 87.], [46., 184., 114.], [255., 178., 56.], [156., 106., 255.], [32., 178., 200.], [236., 84., 150.], [92., 102., 120.], [120., 190., 60.]];
    let (n, c) = (256usize, HUES[i % 9]);
    let mut px = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            let square = |u: f32, v: f32, h: f32, r: f32| {
                let (a, b) = ((u.abs() - h + r).max(0.0), (v.abs() - h + r).max(0.0));
                (a * a + b * b).sqrt() - r
            };
            let cover = |d: f32| (0.5 - d * n as f32 / 2.0).clamp(0.0, 1.0);
            let r = (u * u + v * v).sqrt();
            let white = cover(match i / 2 % 5 {
                0 => r - 0.42,
                1 => (r - 0.36).abs() - 0.09,
                2 => square(u, v, 0.4, 0.12),
                3 => square(u, (v.abs() - 0.22).abs(), 0.1, 0.05).max(u.abs() - 0.45).min(square(u * 0.25, v.abs() - 0.22, 0.09, 0.05)),
                _ => (u.abs() + v.abs()) * 0.72 - 0.38,
            });
            let k = 1.08 - 0.22 * (v + 1.0) / 2.0;
            px.extend(c.map(|c| ((c * k).min(255.0) * (1.0 - white) + 255.0 * white) as u8));
            px.push((cover(square(u, v, 0.94, 0.42)) * 255.0) as u8);
        }
    }
    let mut img = Vec::new();
    let mut e = png::Encoder::new(&mut img, n as u32, n as u32);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(&px).unwrap();
    let mut ico = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0]; // (0: 256 px)
    ico.extend((img.len() as u32).to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(img);
    std::fs::write(at, ico).unwrap();
}

/// Start with `list` (name, key) as this PC's apps, the first 12 pinned.
pub(crate) fn invented(list: &[(String, String)]) -> Start {
    let prog = |(name, key): &(String, String)| Prog { name: name.clone(), key: key.clone() };
    let mut st = Start { pins: list.iter().take(12).map(prog).collect(), freq: list.iter().rev().take(6).map(prog).collect(), name: "Jane Doe".into(), ..Default::default() };
    st.apps = list.iter().map(|(n, k)| (n.clone(), k.clone(), fold(n))).collect();
    st.apps.sort_by(|a, b| a.2.cmp(&b.2));
    st.index = Index::new(st.apps.iter().map(|(n, k, _)| (n.as_str(), k.as_str(), "")));
    st.tree = st.apps.iter().map(|(n, k, _)| Node::Item(Prog { name: n.clone(), key: k.clone() })).collect();
    st
}

/// One picture: the design, how it stands, the screen (px, scale), where the bar is.
struct Shot {
    name: &'static str,
    menu: &'static str,
    q: &'static str,
    all: bool,
    /// How many of the invented pins; whether anything was used or opened.
    pins: usize,
    used: bool,
    hot: Option<Hot>,
    screen: (i32, i32, f32),
    edge: Position,
    /// Islands: the island it comes out of (left, right; only along a horizontal bar) and for how long
    /// it has (ms; under 0, on its way back).
    from: Option<(i32, i32, i32)>,
    /// Blocks: being edited, and dragging the second one's corner or body this far.
    edit: Option<(bool, f32, f32)>,
    set: fn(&mut Settings),
}

/// Start in memory, no window, with invented apps and files, as PNGs in the folder `ZLAGDOCK_SHOTS`,
/// to look at a change: `ZLAGDOCK_SHOTS=<folder> cargo test -p zlagdock-dock
/// start_shots -- --ignored`. `ZLAGDOCK_SHOT=<text>`: only those with it in their name.
#[test]
#[ignore = "writes pictures, for a person to look at"]
fn start_shots() {
    const APPS: [&str; 34] = [
        "Correo", "Calendario", "Navegador", "Notas", "Música", "Fotos", "Terminal", "Editor de código", "Hojas de cálculo", "Mensajes", "Mapas", "Tiempo", "Agenda", "Archivador", "Bloc de dibujo", "Calculadora", "Cámara", "Contactos",
        "Diccionario", "Editor de vídeo", "Finanzas", "Grabadora de sonido", "Gestor de contraseñas", "Juegos", "Lector de PDF", "Libros", "Monitor del sistema", "Podcasts", "Presentaciones", "Reloj", "Tareas", "Traductor", "Videollamadas", "Zonas horarias",
    ];
    const FILES: [&str; 10] = ["Presupuesto 2025.xlsx", "Plano de la cocina.pdf", "Notas de la reunión.docx", "Portada final.png", "Lista de la compra.txt", "Contrato de alquiler.pdf", "Viaje a Oporto.pptx", "Horario.xlsx", "Receta de bizcocho.docx", "Factura de la luz.pdf"];
    let only = std::env::var("ZLAGDOCK_SHOT").unwrap_or_default();
    crate::settings_app::headless::in_memory();
    let dir = std::env::temp_dir().join(format!("Z LAG Dock-test-start-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Documentos").join("Casa")).unwrap();
    let mut apps = Apps::new(64);
    let prog = |i: usize| Prog { name: APPS[i].into(), key: dir.join(format!("{i}.ico")).to_string_lossy().into_owned() };
    let file = |i: usize| Prog { name: FILES[i].into(), key: dir.join("Documentos").join("Casa").join(format!("{i}.ico")).to_string_lossy().into_owned() };
    for i in 0..APPS.len() {
        plate(std::path::Path::new(&prog(i).key), i);
        apps.icon(&prog(i).key);
    }
    for i in 0..FILES.len() {
        plate(std::path::Path::new(&file(i).key), 7 + 9 * i);
        apps.icon(&file(i).key);
    }
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        apps.take_icons();
    }
    let base = Shot { name: "", menu: "", q: "", all: false, pins: 12, used: true, hot: None, screen: (1920, 1080, 1.0), edge: Position::Bottom, from: None, edit: None, set: |_| {} };
    let light: fn(&mut Settings) = |s| s.glass = zlagdock_core::settings::Glass::preset("white");
    let mut shots = Vec::new();
    for menu in ["search", "board", "side"] {
        let base = Shot { menu, ..base };
        shots.extend([
            Shot { name: "open", hot: Some(Hot::Tile(1)), ..base },
            Shot { name: "searching", q: "ca", ..base },
            Shot { name: "nothing", q: "zzqx", ..base },
            Shot { name: "all", all: true, ..base },
            Shot { name: "many", pins: 34, ..base },
            Shot { name: "bare", pins: 0, used: false, ..base },
            Shot { name: "few", pins: 3, ..base },
            Shot { name: "1366", screen: (1366, 768, 1.0), ..base },
            Shot { name: "200", screen: (1920, 1080, 2.0), ..base },
            Shot { name: "150-searching", q: "ca", screen: (1920, 1080, 1.5), ..base },
            Shot { name: "light", set: light, ..base },
            Shot { name: "flat", set: |s| s.notify_style = "win8".into(), ..base },
            Shot { name: "top", edge: Position::Top, ..base },
            Shot { name: "left", edge: Position::Left, ..base },
            Shot { name: "right", edge: Position::Right, set: |s| s.start_position = "right".into(), ..base },
            Shot { name: "power", hot: Some(Hot::Sub(1)), ..base },
        ]);
    }
    let bento = Shot { menu: "bento", ..base };
    let own: fn(&mut Settings) = |s| {
        let b = |kind: &str, x, y, w, h| zlagdock_core::settings::StartBlock { kind: kind.into(), x, y, w, h };
        s.start_blocks = vec![b("apps", 0, 0, 3, 11), b("weather", 3, 0, 5, 5), b("system", 8, 0, 4, 5), b("pins", 3, 5, 5, 3), b("sound", 8, 5, 4, 6), b("places", 3, 8, 5, 3), b("agenda", 0, 11, 4, 5), b("ai", 4, 11, 5, 5), b("files", 9, 11, 3, 5)];
    };
    fn styled(s: &mut Settings, i: usize) {
        s.widgets = vec![zlagdock_core::settings::WidgetInstance { opts: serde_json::json!({"place": {"name": "x", "lat": 1.0, "lon": 1.0}}), ..crate::widgets::guest_inst("weather", s) }];
        s.start_blocks = super::bento::style(i, true);
    }
    shots.extend([
        Shot { name: "style-0", set: |s| styled(s, 0), ..bento },
        Shot { name: "style-1", set: |s| styled(s, 1), ..bento },
        Shot { name: "style-2", set: |s| styled(s, 2), ..bento },
        Shot { name: "style-3", set: |s| styled(s, 3), ..bento },
        Shot { name: "style-4", set: |s| styled(s, 4), ..bento },
        Shot { name: "style-5", set: |s| styled(s, 5), ..bento },
        Shot { name: "open", hot: Some(Hot::Tile(1)), ..bento },
        Shot { name: "own", set: own, hot: Some(Hot::Btn(0)), ..bento },
        Shot { name: "edit", edit: Some((false, 0.0, 0.0)), hot: Some(Hot::Drop(1)), ..bento },
        Shot { name: "edit-move", edit: Some((false, -330.0, 250.0)), ..bento },
        Shot { name: "edit-size", edit: Some((true, -120.0, -90.0)), ..bento },
        Shot { name: "edit-own", edit: Some((false, 0.0, 0.0)), set: own, screen: (1366, 768, 1.0), ..bento },
        Shot { name: "searching", q: "ca", ..bento },
        Shot { name: "all", all: true, ..bento },
        Shot { name: "bare", pins: 0, used: false, ..bento },
        Shot { name: "1366", screen: (1366, 768, 1.0), ..bento },
        Shot { name: "200", screen: (1920, 1080, 2.0), ..bento },
        Shot { name: "flat", set: |s| s.notify_style = "win8".into(), ..bento },
        Shot { name: "left", edge: Position::Left, ..bento },
        Shot { name: "island", from: Some((736, 1184, 2000)), ..bento },
        Shot { name: "island-edit", from: Some((736, 1184, 2000)), edit: Some((false, 0.0, 0.0)), ..bento },
    ]);
    shots.push(Shot { name: "open", menu: "grid", hot: Some(Hot::Tile(1)), ..base });
    shots.push(Shot { name: "searching", menu: "grid", q: "ca", ..base });
    // Out of an island (left, right, ms since the click): on its way, there, going back.
    for menu in ["board", "search", "grid", "win10", "classic"] {
        let base = Shot { menu, from: Some((736, 1184, 2000)), ..base };
        shots.push(Shot { name: "island", ..base });
        if menu == "board" || menu == "search" {
            shots.extend([("island-1", 40), ("island-2", 80), ("island-3", 130), ("island-4", 200)].map(|(name, ms)| Shot { name, from: Some((736, 1184, ms)), ..base }));
            shots.extend([("island-back-1", -50), ("island-back-2", -110)].map(|(name, ms)| Shot { name, from: Some((736, 1184, ms)), ..base }));
            shots.push(Shot { name: "island-top", edge: Position::Top, ..base });
            shots.push(Shot { name: "island-small", from: Some((500, 548, 2000)), ..base });
            shots.push(Shot { name: "island-small-1", from: Some((500, 548, 90)), ..base });
            shots.push(Shot { name: "island-wide", from: Some((300, 1500, 2000)), ..base });
            shots.push(Shot { name: "island-searching", q: "ca", ..base });
        }
    }
    for sh in shots.iter().filter(|s| format!("{}-{}", s.menu, s.name).contains(&only)) {
        let mut s = Settings { lang: "es".into(), start_menu: sh.menu.into(), search_index: false, ..zlagdock_core::settings::parse(None) };
        (sh.set)(&mut s);
        crate::ui::set_panel_look(&s);
        let (w, h, k) = sh.screen;
        let mon = RECT { left: 0, top: 0, right: w, bottom: h };
        let thick = (48.0 * k) as i32;
        let bar = match sh.edge {
            Position::Bottom => RECT { top: h - thick, ..mon },
            Position::Top => RECT { bottom: thick, ..mon },
            Position::Left => RECT { right: thick, ..mon },
            Position::Right => RECT { left: w - thick, ..mon },
        };
        let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let mut st = Start { pins: (0..sh.pins).map(prog).collect(), name: "Jane Doe".into(), ..Default::default() };
        if sh.used {
            st.freq = [2, 0, 15, 19, 6, 24, 28, 31, 9, 20, 25, 13, 17].map(prog).to_vec();
            st.recent = vec![prog(21)];
            st.files = (0..FILES.len()).map(|i| Recent { prog: file(i), when: windows::Win32::Foundation::SYSTEMTIME { wHour: 17 - i as u16, wDay: if i < 5 { now.wDay } else { 1 + i as u16 }, wMonth: if i < 5 { now.wMonth } else { 1 }, ..now } }).collect();
        }
        st.apps = (0..APPS.len()).map(|i| (prog(i).name, prog(i).key, fold(APPS[i]))).collect();
        st.apps.sort_by(|a, b| a.2.cmp(&b.2));
        st.index = Index::new(st.apps.iter().map(|(n, k, _)| (n.as_str(), k.as_str(), "")));
        st.tree = (0..APPS.len()).map(|i| Node::Item(prog(i))).chain([Node::Folder { name: "Herramientas".into(), kids: vec![] }]).collect();
        let island = sh.from.map(|(left, right, _)| RECT { left, right, top: if sh.edge == Position::Top { 6 } else { h - 42 }, bottom: if sh.edge == Position::Top { 42 } else { h - 6 } });
        let from = island.map(|rect| Origin { dock: HWND::default(), rect, radius: 17.0, bg: slint::Color::from_rgb_u8(24, 25, 30) });
        st.build(&mut apps, bar, from, w / 3, &menu::At { dock: "main".into(), mon, scale: k, hz: 60, up: sh.edge == Position::Bottom, edge: sh.edge }, &s);
        let o = st.open.as_mut().unwrap();
        o.ui.set_user("Jane Doe".into());
        o.ui.set_user_w(64.0);
        o.layer.activate();
        o.layer.render();
        sh.q.chars().for_each(|c| o.layer.text(c));
        (o.q, o.tree) = (o.ui.get_query().into(), sh.all);
        if let Some((corner, dx, dy)) = sh.edit {
            o.bento.hold(1, corner, (dx, dy));
        }
        st.filter(&mut apps);
        let panels = |st: &mut Start| {
            if let Some(o) = st.open.as_mut().filter(|_| sh.menu == "bento") {
                o.bento.demo(&s, &o.grid);
            }
        };
        panels(&mut st);
        if let Some((_, dx, dy)) = sh.edit.filter(|e| e.1 != 0.0) {
            let o = st.open.as_mut().unwrap();
            o.bento.grab_at(&o.grid);
            o.drag((dx, dy));
            st.lay();
        }
        if sh.q == "ca" {
            st.open.as_mut().unwrap().files = [0, 5, 8].map(|i| (file(i).key, file(i).name)).to_vec();
            st.results();
            st.lay();
            let o = st.open.as_mut().unwrap();
            o.sel = o.head();
        }
        panels(&mut st);
        st.rows(&mut apps);
        if !sh.q.is_empty() {
            std::thread::sleep(Duration::from_millis(500)); // the Settings app's icon
            apps.take_icons();
            st.icons(&mut apps);
        }
        let o = st.open.as_mut().unwrap();
        o.time();
        o.hot = sh.hot;
        o.sub = matches!(sh.hot, Some(Hot::Sub(_)));
        o.sync(&mut apps);
        o.ui.set_shown(true);
        for m in [&o.tile_model, &o.head_model] {
            (0..m.row_count()).for_each(|i| m.set_row_data(i, StartTile { gone: false, ..m.row_data(i).unwrap() }));
        }
        // (Each frame of its way out drawn and timed, in an optimized build: `ZLAGDOCK_TIME`.)
        let timed = std::env::var_os("ZLAGDOCK_TIME").is_some();
        let mut times = Vec::new();
        let ms = sh.from.map_or(0, |f| f.2);
        let mut now = Instant::now();
        for i in 0..if ms < 0 { 300 } else { ms / 8 } - ms.min(0) / 8 {
            if i == 300 {
                o.pour.as_mut().unwrap().g.head(0.0);
            }
            now += Duration::from_millis(8);
            o.pour.as_mut().unwrap().g.step(now);
            o.pour_on(1.0 / 60.0);
            if timed {
                let t = Instant::now();
                o.pour_on(1.0 / 60.0);
                if o.layer.render() {
                    times.push(t.elapsed().as_secs_f32() * 1000.0);
                }
            }
        }
        if timed {
            let first = times.first().copied().unwrap_or(0.0);
            times.sort_by(f32::total_cmp);
            println!("{}-{} {}x{} at {k}: first {first:.2} ms, {} frames, median {:.2}, worst {:.2}", sh.menu, sh.name, o.layer.size.cx, o.layer.size.cy, times.len(), times[times.len() / 2], times[times.len() - 1]);
            continue;
        }
        for _ in 0..16 {
            slint::platform::update_timers_and_animations();
            o.layer.render();
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::popups::pour::tests::picture(&format!("{}-{}", sh.menu, sh.name), (w, h), bar, island, &o.layer);
    }
    _ = std::fs::remove_dir_all(&dir);
}
