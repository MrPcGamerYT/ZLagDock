//! Waizowl's OGM mice, on Nordic's vendor id: Darmoshark's protocol (`darmoshark`).
use super::darmoshark::{nordic, nordic_c};
use super::*;

pub(super) const FAMS: &[Fam] = &[
    // Receivers.
    fam(0x1915, &[0x0727, 0x0728], nordic_c, Mouse, |io, _| nordic(io, 0x41, false)),
    // Mice on their cable, which say 100 as soon as they charge.
    fam(0x1915, &[0x07A0, 0x07A2], nordic_c, Mouse, |io, _| match nordic(io, 1, false) {
        Some(Some((100, true, _))) => OFF,
        b => b,
    }),
];
