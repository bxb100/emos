//! Styles 1–8 (`序幕`, `巨幕`, `404`, `预告`, `环幕`, `景深`, `详情`, `扇面`).

mod depth;
mod detail;
mod fan;
mod gallery;
mod not_found;
mod surround;
mod titan;
mod trailer;

use anyhow::Result;
use anyhow::bail;

use super::Cover;
use super::CoverContext;

pub fn build(index: u8, ctx: CoverContext) -> Result<Box<dyn Cover>> {
    match index {
        1 => Ok(Box::new(gallery::Gallery::new(ctx))),
        2 => Ok(Box::new(titan::Titan::new(ctx))),
        3 => Ok(Box::new(not_found::NotFound::new(ctx))),
        4 => Ok(Box::new(trailer::Trailer::new(ctx))),
        5 => Ok(Box::new(surround::Surround::new(ctx))),
        6 => Ok(Box::new(depth::Depth::new(ctx))),
        7 => Ok(Box::new(detail::Detail::new(ctx))),
        8 => Ok(Box::new(fan::Fan::new(ctx))),
        _ => bail!("Unknown classic style index: {index}"),
    }
}
