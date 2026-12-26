//! Finalmouse, as its XPanel asks: UltralightX, Starlight X.
use super::*;

pub(super) const FAMS: &[Fam] = &[
    fam(0x361D, &[0x0100], |c| c.is(0xFF00, 1) && c.out_len >= 4 && c.in_len >= 8, Mouse, ultra),
    // Its read makes the mouse send all it has: not often.
    Fam { vid: 0x361D, pids: &[0x0300, 0x0301], coll: |c| c.page == 0xFF00 && c.out_len >= 4 && c.in_len >= 8, kind: Mouse, every: 300, ask: star },
];

const VOLTS: u8 = 5;
const LINK: u8 = 36;
const CHARGING: u8 = 37;
const LEVEL: u8 = 38;

/// What a receiver has said of its mouse.
#[derive(Default)]
struct Said {
    level: Option<u8>,
    mv: Option<u16>,
    charging: Option<bool>,
    link: Option<bool>,
}

impl Said {
    /// A report: its id, a length, what it is, its data's length, its data.
    fn take(&mut self, id: u8, r: &[u8]) {
        if r[0] != id {
            return;
        }
        match (r[2] & 0x7F, r[3]) {
            (VOLTS, 2..) => self.mv = Some(u16::from_le_bytes([r[4], r[5]])),
            (LINK, 1..) => self.link = Some(r[4] != 0),
            (CHARGING, 1..) => self.charging = Some(r[4] == 1),
            (LEVEL, 3..) if r[4] <= 100 => self.level = Some(r[4]),
            _ => {}
        }
    }

    fn bat(&self) -> Got {
        if self.link == Some(false) {
            return OFF;
        }
        let c = self.charging == Some(true);
        match (self.level, self.mv) {
            (Some(p), _) => pct(p, c),
            (_, Some(mv @ 2500..=4999)) => Some(Some((curve(mv, &[(4380, 100), (4170, 75), (3880, 50), (3740, 25), (3660, 10), (3620, 5), (3000, 0)]), c, true))),
            _ => self.link.map(|_| None),
        }
    }
}

/// One question for each.
fn ultra(io: &Io, _: &Dev) -> Got {
    let mut s = Said::default();
    for cmd in [LINK, LEVEL, VOLTS, CHARGING] {
        if cmd == VOLTS && s.level.is_some() {
            continue;
        }
        io.ask(&[4, 2, 0x80 | cmd, 0], 500, |r| {
            s.take(5, r);
            (r[0] == 5 && r[2] & 0x7F == cmd).then_some(())
        });
        if s.link == Some(false) {
            break;
        }
    }
    s.bat()
}

/// The profiles (57), then everything (96): the answers come one after another.
fn star(io: &Io, _: &Dev) -> Got {
    io.write(&[1, 2, 0x80 | 57, 0])?;
    io.write(&[1, 2, 0x80 | 96, 0])?;
    let mut s = Said::default();
    io.hear(1000, |r| {
        s.take(2, r);
        (s.level.is_some() && s.charging.is_some()).then_some(())
    });
    s.bat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says() {
        let mut s = Said::default();
        s.take(5, &[5, 4, VOLTS, 2, 0x28, 0x0F, 0]);
        assert_eq!(s.bat(), Some(Some((50, false, true))));
        s.take(5, &[5, 3, CHARGING, 1, 1, 0, 0]);
        s.take(5, &[5, 5, LEVEL, 3, 64, 0xA8, 0x0F]);
        s.take(5, &[2, 3, LINK, 1, 0, 0, 0]);
        assert_eq!(s.bat(), Some(Some((64, true, false))));
        s.take(5, &[5, 3, LINK, 1, 0, 0, 0]);
        assert_eq!(s.bat(), OFF);
    }
}
