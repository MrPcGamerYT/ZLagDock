//! The network connection in detail, for the tray's network icon (its tooltip, its signal bars)
//! and the network widget: the adapter (`sysicons::link`: its kind, name and IPv4 address), the
//! Wi-Fi's name and signal and whether it reaches the Internet (WinRT's connection profiles), and
//! the bytes it has moved (speeds: two readings apart).
//! [`now`] blocks (an RPC to Windows' network list service): call it from a worker thread with
//! COM initialized (MTA).
use crate::shell::sysicons::{self, Net};
use windows::Networking::Connectivity::{ConnectionProfile, NetworkConnectivityLevel, NetworkInformation};
use windows::Win32::NetworkManagement::IpHelper::{GetIfEntry2, MIB_IF_ROW2};

#[derive(Clone, PartialEq, Debug, Default)]
pub struct NetNow {
    pub kind: Net,
    /// The Wi-Fi's name (SSID), or the adapter's for a cable ("Ethernet"). Empty: offline.
    pub name: String,
    /// The Wi-Fi's signal, 0 to 4 bars (None: a cable, or unknown).
    pub bars: Option<u8>,
    /// It reaches the Internet (None: unknown).
    pub internet: Option<bool>,
    pub ipv4: Option<String>,
    /// Bytes its adapter has received and sent since it came up (0: unknown).
    pub rx: u64,
    pub tx: u64,
    /// The adapter's LUID (0: none): two readings of the same one give its speeds.
    pub luid: u64,
}

/// The connection now (offline: the default, `Net::Off`).
pub fn now() -> NetNow {
    let Some(l) = sysicons::link() else { return NetNow::default() };
    let (rx, tx) = octets(l.luid).unwrap_or((0, 0));
    let mut n = NetNow { kind: l.kind, name: l.name, bars: None, internet: None, ipv4: l.ipv4, rx, tx, luid: l.luid };
    if let Some(p) = profile(l.kind == Net::Wifi) {
        n.internet = p.GetNetworkConnectivityLevel().ok().map(|c| c == NetworkConnectivityLevel::InternetAccess);
        if l.kind == Net::Wifi {
            if let Ok(ssid) = p.WlanConnectionProfileDetails().and_then(|d| d.GetConnectedSsid())
                && !ssid.is_empty()
            {
                n.name = ssid.to_string();
            }
            n.bars = p.GetSignalBars().and_then(|b| b.Value()).ok().map(bars);
        }
    }
    n
}

/// Bytes adapter `luid` has received and sent since it came up.
pub fn octets(luid: u64) -> Option<(u64, u64)> {
    let mut row: MIB_IF_ROW2 = unsafe { std::mem::zeroed() };
    row.InterfaceLuid.Value = luid;
    (unsafe { GetIfEntry2(&mut row) } == Default::default()).then_some((row.InOctets, row.OutOctets))
}

/// The link's connection profile: the Internet one when it's of the same kind (Wi-Fi or not),
/// else the first connected one of that kind (a network without Internet has no Internet profile).
fn profile(wifi: bool) -> Option<ConnectionProfile> {
    let same = |p: &ConnectionProfile| p.IsWlanConnectionProfile().unwrap_or(false) == wifi;
    if let Ok(p) = NetworkInformation::GetInternetConnectionProfile()
        && same(&p)
    {
        return Some(p);
    }
    let all = NetworkInformation::GetConnectionProfiles().ok()?;
    (0..all.Size().unwrap_or(0))
        .filter_map(|i| all.GetAt(i).ok())
        .find(|p| same(p) && p.GetNetworkConnectivityLevel().is_ok_and(|c| c != NetworkConnectivityLevel::None))
}

/// WinRT's 0 to 5 signal bars as the tray's 0 to 4 (the dot and three arcs).
fn bars(b: u8) -> u8 {
    ((b.min(5) as u32 * 4 + 2) / 5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_bars() {
        assert_eq!([0, 1, 2, 3, 4, 5, 9].map(bars), [0, 1, 2, 2, 3, 4, 4]);
    }

    #[test]
    fn glyph_follows_the_signal() {
        let (weak, full) = (sysicons::net_icon(Net::Wifi, Some(1)), sysicons::net_icon(Net::Wifi, Some(4)));
        assert_ne!(weak.px, full.px);
        assert_eq!(sysicons::net_icon(Net::Wifi, None).px, full.px); // unknown: drawn full
    }
}
