//! The Slint components, compiled in by the macro (paths relative to this file). A crate of its own:
//! they're most of the build, and a change in the dock's Rust doesn't build them again.
//! New top-level components (menu, preview, tray panel...) are exported here too.
slint::slint! {
    #[edition = "1.19"]
    export { DockUi, Tile, Bubble, Cap } from "bar/dock.slint";
    export { AItem, ArrState } from "bar/arrange.slint";
    export { TrayPanel, TrayGhost, TrayTip, TraySlot, PanelIcon } from "tray.slint";
    export { WData, WPos } from "widgets/card.slint";
    export { WidgetPop, Measure } from "widgets/mod.slint";
    export { MenuUi, MenuRow, MenuColors } from "popups/menu.slint";
    export { PreviewUi, PreviewCard, PeekUi } from "popups/preview.slint";
    export { PourShape } from "popups/pour.slint";
    export { StartUi, StartPlace, StartCard, StartLetter } from "popups/start.slint";
    export { StartRow, StartTile } from "popups/startcells.slint";
    export { BentoBlock, BentoCell, BentoSpot } from "popups/bento.slint";
    export { DayCell } from "calendar.slint";
    export { NotifyUi, NoteRow, QuickAction } from "popups/notify.slint";
    export { BannersUi, Banner } from "popups/banners.slint";
    export { CharmsUi, CharmItem } from "popups/charms.slint";
    export { FolderUi, FolderApp } from "popups/folder.slint";
    export { OsdUi } from "popups/osd.slint";
    export { SwitcherUi, SwitchItem, SwitchKey } from "popups/switcher.slint";
    export { Panel, Bar } from "panel.slint";
    export { SettingsUi, Nav, NavPage, Search, SearchHit, KitFind, KitItem, Cfg, Updates, General, Backup, Notify, Tray, TrayIconDef, Hosted, KbdLayout, StartOpts, DockOpts, DockDesign, LookOpts, Preview, PreviewLook, PreviewFolder, KitSheets, Debloat, DebloatUse, News, NewsItem, Themes, ThemeCard, Setup, Welcome, PickRow, IconOpts, LookTile, LookView, FolderOpts, FolderRow, FolderMember, FolderView, WidgetsOpts, WLine, WChip, WBubble, WType, WCat, WSection, Tabs, Show } from "settings/app.slint";
    export { QuickUi, Quick, QuickSheet, Kit, KitPop, ClockData, ClockZone, WeatherData, WeatherPlace, DisplayData, PeripheralsData, SystemData, KitOrderRow, SysStyle, SysLook, MediaData, MediaViz, AiData, AiRow, AiProv, AiLook, AgendaData, ClipboardData, PrivacyData, CommandData } from "quick/editor.slint";
}
