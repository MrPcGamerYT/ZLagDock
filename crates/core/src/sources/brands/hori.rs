//! HORI's Wireless HORIPAD for Steam: the battery is in its own stream. Its other controllers have
//! no known way to tell it.
use super::*;

pub(super) const FAMS: &[Fam] = &[fam(0x0F0D, &[0x01AB, 0x0196], |c| c.in_len >= 25 && !matches!((c.page, c.usage), (1, 2 | 6)), Gamepad, |io, d| {
    // On USB report 07; on Bluetooth (0196) its reports aren't numbered.
    io.hear(500, |r| if d.pid == 0x0196 { Some(level(r[23])) } else { (r[0] == 7).then(|| level(r[24])) })?
})];

/// The low half: tenths; bit 4: charging (SDL_hidapi_steam_hori.c).
fn level(b: u8) -> Got {
    if b == 0 || b & 0x0F > 10 { OFF } else { pct((b & 0x0F) * 10, b & 0x10 != 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let b = |p, c| Some(Some((p, c, false)));
        assert_eq!([0x07, 0x17, 0x0A, 0x0F, 0].map(level), [b(70, false), b(70, true), b(100, false), OFF, OFF]);
    }
}
