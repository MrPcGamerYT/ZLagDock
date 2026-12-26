//! The monitors a dock can go on: rect, stable key, DPI scale and refresh rate.
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, PCWSTR};

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    /// Physical px, virtual-screen coords.
    pub rect: RECT,
    /// Persistent layout key: "main" for the primary, "dock:<x>:<y>" for the others.
    pub key: String,
    /// Windows display source, to keep a secondary's window when its origin moves.
    pub device: String,
    pub scale: f32,
    pub hz: u32,
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(h: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<HMONITOR>)).push(h) };
        true.into()
    }
    let mut hs: Vec<HMONITOR> = Vec::new();
    if !unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut hs as *mut _ as isize)) }.as_bool() {
        return Vec::new();
    }
    // A monitor can disappear between enumeration and GetMonitorInfo. Don't publish the
    // remaining half of a snapshot as an unplug event.
    let mut mons = hs.into_iter()
        .map(|h| unsafe {
            let mut mi = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
            GetMonitorInfoW(h, &mut mi as *mut _ as *mut MONITORINFO).ok().ok()?;
            let (mut dx, mut dy) = (96, 96);
            if GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_err() || dx == 0 {
                dx = 96;
            }
            let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            _ = EnumDisplaySettingsW(PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm);
            let r = mi.monitorInfo.rcMonitor;
            let primary = mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
            let key = if primary { "main".into() } else { format!("dock:{}:{}", r.left, r.top) };
            let device = String::from_utf16_lossy(mi.szDevice.split(|&c| c == 0).next().unwrap_or_default());
            Some(Monitor { rect: r, key, device, scale: dx as f32 / 96.0, hz: dm.dmDisplayFrequency.max(60) })
        })
        .collect::<Option<Vec<_>>>().unwrap_or_default();
    normalize(&mut mons);
    mons
}

fn normalize(mons: &mut Vec<Monitor>) {
    // Enumeration order is not stable across mode changes. Keep the primary first.
    mons.sort_by_key(|m| (m.key != "main", m.rect.left, m.rect.top));
    if mons.iter().any(|m| m.rect.right <= m.rect.left || m.rect.bottom <= m.rect.top)
        || mons.windows(2).any(|p| p[0].key == p[1].key)
    {
        mons.clear();
    }
}

impl Monitor {
    /// Only secondary keys depend on coordinates. The primary always owns the main layout.
    pub fn matches(&self, old: &Self) -> bool {
        self.key == old.key || (self.key != "main" && old.key != "main" && !self.device.is_empty() && self.device == old.device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i32, device: &str, scale: f32) -> Monitor {
        Monitor {
            rect: RECT { left: x, top: 0, right: x + 1920, bottom: 1080 },
            key: if x == 0 { "main".into() } else { format!("dock:{x}:0") },
            device: device.into(), scale, hz: 60,
        }
    }

    #[test]
    fn reordered_and_moved_screens_keep_their_windows() {
        let main = screen(0, "DISPLAY1", 1.0);
        let side = screen(-1920, "DISPLAY2", 1.25);
        let mut mons = vec![side.clone(), main.clone()];
        normalize(&mut mons);
        assert_eq!(mons, [main.clone(), side.clone()]);
        assert!(screen(0, "virtual", 1.5).matches(&main));
        assert!(screen(2560, "DISPLAY2", 2.0).matches(&side));
        assert!(!screen(2560, "DISPLAY1", 1.0).matches(&main));
        assert!(!screen(2560, "virtual", 1.0).matches(&side));
    }

    #[test]
    fn reject_ambiguous_or_empty_monitor_rects() {
        let main = screen(0, "DISPLAY1", 1.0);
        let mut mons = vec![main.clone(), main.clone()];
        normalize(&mut mons);
        assert!(mons.is_empty());
        mons.push(main);
        mons[0].rect.right = 0;
        normalize(&mut mons);
        assert!(mons.is_empty());
    }
}
