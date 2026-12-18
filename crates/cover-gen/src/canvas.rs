//! Anti-aliased 2D vector drawing backed by `tiny-skia`.

use image::GrayImage;
use image::RgbaImage;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Paint;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::Stroke;
use tiny_skia::Transform;

fn to_color(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

/// Convert a premultiplied `tiny_skia::Pixmap` to straight-alpha `RgbaImage`.
fn pixmap_to_rgba(pixmap: &Pixmap) -> RgbaImage {
    let w = pixmap.width();
    let h = pixmap.height();
    let mut out = RgbaImage::new(w, h);
    for (dst, src) in out.pixels_mut().zip(pixmap.pixels().iter()) {
        let c = src.demultiply();
        dst.0 = [c.red(), c.green(), c.blue(), c.alpha()];
    }
    out
}

/// Extract alpha channel from a `Pixmap` into a `GrayImage`.
fn pixmap_alpha(pixmap: &Pixmap) -> GrayImage {
    let w = pixmap.width();
    let h = pixmap.height();
    let raw: Vec<u8> = pixmap.pixels().iter().map(|p| p.alpha()).collect();
    GrayImage::from_raw(w, h, raw).expect("alpha size matches pixmap")
}

/// Build a rounded rectangle path with per-corner toggles `[tl, tr, br, bl]`.
fn build_rounded_path(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    corners: [bool; 4],
) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let max_r = (w * 0.5).min(h * 0.5);
    let r = radius.max(0.0).min(max_r);
    let [tl, tr, br, bl] = corners;
    let r_tl = if tl { r } else { 0.0 };
    let r_tr = if tr { r } else { 0.0 };
    let r_br = if br { r } else { 0.0 };
    let r_bl = if bl { r } else { 0.0 };
    // Cubic Bezier approximation constant for 90-degree arc.
    const K: f32 = 0.552_284_8;

    let mut pb = PathBuilder::new();
    pb.move_to(x + r_tl, y);
    pb.line_to(x + w - r_tr, y);
    if r_tr > 0.0 {
        pb.cubic_to(
            x + w - r_tr * (1.0 - K),
            y,
            x + w,
            y + r_tr * (1.0 - K),
            x + w,
            y + r_tr,
        );
    }
    pb.line_to(x + w, y + h - r_br);
    if r_br > 0.0 {
        pb.cubic_to(
            x + w,
            y + h - r_br * (1.0 - K),
            x + w - r_br * (1.0 - K),
            y + h,
            x + w - r_br,
            y + h,
        );
    }
    pb.line_to(x + r_bl, y + h);
    if r_bl > 0.0 {
        pb.cubic_to(
            x + r_bl * (1.0 - K),
            y + h,
            x,
            y + h - r_bl * (1.0 - K),
            x,
            y + h - r_bl,
        );
    }
    pb.line_to(x, y + r_tl);
    if r_tl > 0.0 {
        pb.cubic_to(
            x,
            y + r_tl * (1.0 - K),
            x + r_tl * (1.0 - K),
            y,
            x + r_tl,
            y,
        );
    }
    pb.close();
    pb.finish()
}

/// Anti-aliased rounded rectangle mask (`corners`: `[tl, tr, br, bl]`).
pub fn rounded_rect_mask(width: u32, height: u32, radius: f32, corners: [bool; 4]) -> GrayImage {
    let w = width.max(1);
    let h = height.max(1);
    let Some(mut pixmap) = Pixmap::new(w, h) else {
        return GrayImage::new(w, h);
    };
    if let Some(path) = build_rounded_path(0.0, 0.0, w as f32, h as f32, radius, corners) {
        let mut paint = Paint::default();
        paint.set_color(Color::WHITE);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pixmap_alpha(&pixmap)
}

/// Anti-aliased all-corners rounded rectangle mask (`Luma`).
pub fn rounded_mask(width: u32, height: u32, radius: f32) -> GrayImage {
    rounded_rect_mask(width, height, radius, [true; 4])
}

/// Anti-aliased rounded rectangle stroke border layer.
pub fn border_layer(
    width: u32,
    height: u32,
    radius: f32,
    color: [u8; 4],
    stroke_width: f32,
) -> RgbaImage {
    let w = width.max(1);
    let h = height.max(1);
    let Some(mut pixmap) = Pixmap::new(w, h) else {
        return RgbaImage::new(w, h);
    };
    let sw = stroke_width.max(1.0);
    let inset = sw * 0.5;
    if let Some(path) = build_rounded_path(
        inset,
        inset,
        (w as f32 - sw).max(1.0),
        (h as f32 - sw).max(1.0),
        (radius - inset).max(1.0),
        [true; 4],
    ) {
        let mut paint = Paint::default();
        paint.set_color(to_color(color));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: sw,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    pixmap_to_rgba(&pixmap)
}

/// Anti-aliased polygon mask (`Luma`).
pub fn polygon_mask(width: u32, height: u32, points: &[(f32, f32)]) -> GrayImage {
    let w = width.max(1);
    let h = height.max(1);
    let Some(mut pixmap) = Pixmap::new(w, h) else {
        return GrayImage::new(w, h);
    };
    if let Some((&first, rest)) = points.split_first() {
        let mut pb = PathBuilder::new();
        pb.move_to(first.0, first.1);
        for &(x, y) in rest {
            pb.line_to(x, y);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            paint.anti_alias = true;
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    pixmap_alpha(&pixmap)
}

/// Anti-aliased vector canvas wrapper around `tiny_skia::Pixmap`.
pub struct Canvas2d {
    pixmap: Pixmap,
}

impl Canvas2d {
    pub fn new(width: u32, height: u32) -> Self {
        let pixmap = Pixmap::new(width.max(1), height.max(1)).expect("valid canvas dimensions");
        Self { pixmap }
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [u8; 4]) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w.max(0.0), h.max(0.0)) {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            self.pixmap
                .fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    pub fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        corners: [bool; 4],
        color: [u8; 4],
    ) {
        if let Some(path) = build_rounded_path(x, y, w, h, radius, corners) {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn stroke_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        corners: [bool; 4],
        color: [u8; 4],
        width: f32,
    ) {
        if let Some(path) = build_rounded_path(x, y, w, h, radius, corners) {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            let stroke = Stroke {
                width: width.max(0.5),
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    pub fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: [u8; 4]) {
        let Some(rect) = tiny_skia::Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_oval(rect);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    fn stroke_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: [u8; 4], width: f32) {
        let Some(rect) = tiny_skia::Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_oval(rect);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            let stroke = Stroke {
                width: width.max(0.5),
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    pub fn fill_polygon(&mut self, points: &[(f32, f32)], color: [u8; 4]) {
        let Some((&first, rest)) = points.split_first() else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.move_to(first.0, first.1);
        for &(x, y) in rest {
            pb.line_to(x, y);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        color: [u8; 4],
        width: f32,
        round_cap: bool,
    ) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            let stroke = Stroke {
                width: width.max(0.5),
                line_cap: if round_cap {
                    LineCap::Round
                } else {
                    LineCap::Butt
                },
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    pub fn into_rgba(self) -> RgbaImage {
        pixmap_to_rgba(&self.pixmap)
    }

    pub fn into_alpha(self) -> GrayImage {
        pixmap_alpha(&self.pixmap)
    }
}

/// Draw a right-pointing play triangle onto `Canvas2d`.
fn draw_play_triangle(canvas: &mut Canvas2d, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    canvas.fill_polygon(
        &[
            (cx - radius * 0.62, cy - radius),
            (cx - radius * 0.62, cy + radius),
            (cx + radius, cy),
        ],
        color,
    );
}

/// Circular glass play button badge.
pub fn play_badge(diameter: u32, ring: [u8; 4], glass: [u8; 4]) -> RgbaImage {
    let d = diameter.max(4);
    let mut canvas = Canvas2d::new(d, d);
    let r = (d as f32 - 1.0) * 0.5;
    let c = d as f32 * 0.5;
    let stroke_w = (d as f32 / 34.0).max(1.0);
    canvas.fill_ellipse(c, c, r - stroke_w * 0.5, r - stroke_w * 0.5, glass);
    canvas.stroke_ellipse(c, c, r - stroke_w * 0.5, r - stroke_w * 0.5, ring, stroke_w);
    draw_play_triangle(
        &mut canvas,
        d as f32 * 0.52,
        d as f32 * 0.5,
        d as f32 * 0.17,
        ring,
    );
    canvas.into_rgba()
}

/// Rounded white play chip button.
pub fn play_chip(height: u32, width: Option<u32>, fill: [u8; 3], icon: [u8; 3]) -> RgbaImage {
    let h = height.max(4);
    let w = width.unwrap_or_else(|| ((f64::from(h) * 1.5) as u32).max(4));
    let mut canvas = Canvas2d::new(w, h);
    let radius = h as f32 * 0.28;
    canvas.fill_rounded_rect(
        0.0,
        0.0,
        w as f32,
        h as f32,
        radius,
        [true; 4],
        [fill[0], fill[1], fill[2], 255],
    );
    draw_play_triangle(
        &mut canvas,
        w as f32 * 0.51,
        h as f32 * 0.5,
        h as f32 * 0.2,
        [icon[0], icon[1], icon[2], 255],
    );
    canvas.into_rgba()
}
