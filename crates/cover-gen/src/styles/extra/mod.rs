//! Styles 13–16 (`焦距`, `叠影`, `胶卷`, `窥视`).

mod aperture;
mod filmstrip;
mod gaze_veins;
mod layer_card;

use anyhow::Result;
use anyhow::bail;

use super::Cover;
use super::CoverContext;

pub fn build(index: u8, ctx: CoverContext) -> Result<Box<dyn Cover>> {
    match index {
        13 => Ok(Box::new(aperture::Aperture::new(ctx))),
        14 => Ok(Box::new(layer_card::LayerCard::new(ctx))),
        15 => Ok(Box::new(filmstrip::Filmstrip::new(ctx))),
        16 => Ok(Box::new(gaze_veins::GazeVeins::new(ctx))),
        _ => bail!("Unknown extra style index: {index}"),
    }
}

#[inline]
pub(super) fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
