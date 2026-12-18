//! Pure-Rust OpenCV LBP cascade face detector with zero-allocation integral-image scanning.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::OnceLock;

use image::GrayImage;
use image::RgbaImage;
use roxmltree::Document;

use crate::filter::to_grayscale;
use crate::warp::Resample;
use crate::warp::resize_luma;

/// Long-edge resolution used during face detection.
pub const DETECT_SIZE: u32 = 512;

const WEAK_NEIGHBORS: usize = 2;
const RESULT_CACHE_SIZE: usize = 256;

#[derive(Clone, Copy)]
struct CascadeSpec {
    name: &'static str,
    file: &'static str,
    mirror: bool,
    min_neighbors: usize,
    scale_step: f64,
}

const CASCADES: [CascadeSpec; 3] = [
    CascadeSpec {
        name: "anime",
        file: "lbpcascade_animeface.xml",
        mirror: false,
        min_neighbors: 3,
        scale_step: 1.15,
    },
    CascadeSpec {
        name: "frontal",
        file: "lbpcascade_frontalface_improved.xml",
        mirror: false,
        min_neighbors: 3,
        scale_step: 1.15,
    },
    CascadeSpec {
        name: "profile",
        file: "lbpcascade_profileface.xml",
        mirror: true,
        min_neighbors: 4,
        scale_step: 1.15,
    },
];

/// Detected normalized face bounding box `(x0, y0, x1, y1)` in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy)]
pub struct FaceBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Clone)]
struct WeakClassifier {
    feature_idx: usize,
    subsets: [u32; 8],
    leaf_neg: f32,
    leaf_pos: f32,
}

#[derive(Clone)]
struct Stage {
    threshold: f32,
    weak: Vec<WeakClassifier>,
}

#[derive(Clone)]
struct Cascade {
    width: usize,
    height: usize,
    features: Vec<[usize; 4]>,
    stages: Vec<Stage>,
}

type FaceCache = (
    VecDeque<(String, bool)>,
    HashMap<(String, bool), Vec<FaceBox>>,
);

static CASCADE_CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<Cascade>>>> = OnceLock::new();
static RESULT_CACHE: OnceLock<Mutex<FaceCache>> = OnceLock::new();

fn parse_cascade(path: &Path) -> Option<Cascade> {
    let text = fs::read_to_string(path).ok()?;
    let doc = Document::parse(&text).ok()?;
    let cascade_node = doc.descendants().find(|n| n.has_tag_name("cascade"))?;

    let width: usize = cascade_node
        .children()
        .find(|n| n.has_tag_name("width"))?
        .text()?
        .trim()
        .parse()
        .ok()?;
    let height: usize = cascade_node
        .children()
        .find(|n| n.has_tag_name("height"))?
        .text()?
        .trim()
        .parse()
        .ok()?;

    let features_node = cascade_node
        .children()
        .find(|n| n.has_tag_name("features"))?;
    let mut features = Vec::new();
    for item in features_node.children().filter(|n| n.is_element()) {
        let rect_text = item.children().find(|n| n.has_tag_name("rect"))?.text()?;
        let nums: Vec<usize> = rect_text
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        if nums.len() == 4 {
            features.push([nums[0], nums[1], nums[2], nums[3]]);
        }
    }

    let stages_node = cascade_node.children().find(|n| n.has_tag_name("stages"))?;
    let mut stages = Vec::new();
    for stage_node in stages_node.children().filter(|n| n.is_element()) {
        let threshold_text = stage_node
            .children()
            .find(|n| n.has_tag_name("stageThreshold"))?
            .text()?;
        let threshold = threshold_text.trim().parse::<f32>().ok()? - 1e-5;
        let weak_nodes = stage_node
            .children()
            .find(|n| n.has_tag_name("weakClassifiers"))?;
        let mut weak = Vec::new();
        for w_node in weak_nodes.children().filter(|n| n.is_element()) {
            let internal = w_node
                .children()
                .find(|n| n.has_tag_name("internalNodes"))?
                .text()?;
            let ints: Vec<i64> = internal
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if ints.len() < 11 {
                continue;
            }
            let feature_idx = ints[2] as usize;
            let mut subsets = [0u32; 8];
            for (dst, &val) in subsets.iter_mut().zip(&ints[3..11]) {
                *dst = val as u32;
            }
            let leaves_text = w_node
                .children()
                .find(|n| n.has_tag_name("leafValues"))?
                .text()?;
            let leaves: Vec<f32> = leaves_text
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if leaves.len() < 2 {
                continue;
            }
            weak.push(WeakClassifier {
                feature_idx,
                subsets,
                leaf_neg: leaves[0],
                leaf_pos: leaves[1],
            });
        }
        stages.push(Stage { threshold, weak });
    }

    Some(Cascade {
        width,
        height,
        features,
        stages,
    })
}

fn load_cascade(cascades_dir: &Path, filename: &str) -> Option<Cascade> {
    let path = cascades_dir.join(filename);
    let cache = CASCADE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(entry) = guard.get(&path)
    {
        return entry.clone();
    }
    let parsed = if path.is_file() {
        parse_cascade(&path)
    } else {
        None
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path, parsed.clone());
    }
    parsed
}

/// Pre-warm all 3 LBP cascade models into the global cache.
pub fn warmup_cascades(assets_dir: &Path) {
    let cascades_dir = assets_dir.join("cascades");
    for spec in CASCADES {
        let _ = load_cascade(&cascades_dir, spec.file);
    }
}

#[inline(always)]
fn lbp_code(integral: &[i64], stride: usize, xs: usize, ys: usize, feat: [usize; 4]) -> u32 {
    let [fx, fy, fw, fh] = feat;
    let x0 = xs + fx;
    let y0 = ys + fy;
    let x1 = x0 + fw;
    let x2 = x1 + fw;
    let x3 = x2 + fw;
    let y1 = y0 + fh;
    let y2 = y1 + fh;
    let y3 = y2 + fh;

    let r0 = y0 * stride;
    let r1 = y1 * stride;
    let r2 = y2 * stride;
    let r3 = y3 * stride;

    let p00 = integral[r0 + x0];
    let p01 = integral[r0 + x1];
    let p02 = integral[r0 + x2];
    let p03 = integral[r0 + x3];

    let p10 = integral[r1 + x0];
    let p11 = integral[r1 + x1];
    let p12 = integral[r1 + x2];
    let p13 = integral[r1 + x3];

    let p20 = integral[r2 + x0];
    let p21 = integral[r2 + x1];
    let p22 = integral[r2 + x2];
    let p23 = integral[r2 + x3];

    let p30 = integral[r3 + x0];
    let p31 = integral[r3 + x1];
    let p32 = integral[r3 + x2];
    let p33 = integral[r3 + x3];

    let center = p22 - p12 - p21 + p11;
    let mut code = 0u32;
    if (p11 - p01 - p10 + p00) >= center {
        code |= 128;
    }
    if (p12 - p02 - p11 + p01) >= center {
        code |= 64;
    }
    if (p13 - p03 - p12 + p02) >= center {
        code |= 32;
    }
    if (p23 - p13 - p22 + p12) >= center {
        code |= 16;
    }
    if (p33 - p23 - p32 + p22) >= center {
        code |= 8;
    }
    if (p32 - p22 - p31 + p21) >= center {
        code |= 4;
    }
    if (p31 - p21 - p30 + p20) >= center {
        code |= 2;
    }
    if (p21 - p11 - p20 + p10) >= center {
        code |= 1;
    }
    code
}

fn build_integral(gray: &GrayImage) -> (Vec<i64>, usize) {
    let w = gray.width() as usize;
    let h = gray.height() as usize;
    let stride = w + 1;
    let mut integral = vec![0i64; (h + 1) * stride];
    let raw = gray.as_raw();
    for y in 0..h {
        let mut row_sum = 0i64;
        let src_row = y * w;
        let prev_row = y * stride;
        let dst_row = (y + 1) * stride;
        for x in 0..w {
            row_sum += i64::from(raw[src_row + x]);
            integral[dst_row + x + 1] = integral[prev_row + x + 1] + row_sum;
        }
    }
    (integral, stride)
}

fn scan_scale(cascade: &Cascade, gray: &GrayImage, step: usize) -> Vec<(usize, usize)> {
    let w = gray.width() as usize;
    let h = gray.height() as usize;
    if h < cascade.height + 1 || w < cascade.width + 1 {
        return Vec::new();
    }
    let (integral, stride) = build_integral(gray);
    let max_y = h - cascade.height;
    let max_x = w - cascade.width;
    let mut hits = Vec::new();

    for ys in (0..=max_y).step_by(step) {
        for xs in (0..=max_x).step_by(step) {
            let mut passed = true;
            for stage in &cascade.stages {
                let mut score = 0.0f32;
                for weak in &stage.weak {
                    let code = lbp_code(
                        &integral,
                        stride,
                        xs,
                        ys,
                        cascade.features[weak.feature_idx],
                    );
                    let bit = (weak.subsets[(code >> 5) as usize] >> (code & 31)) & 1;
                    score += if bit == 1 {
                        weak.leaf_neg
                    } else {
                        weak.leaf_pos
                    };
                }
                if score < stage.threshold {
                    passed = false;
                    break;
                }
            }
            if passed {
                hits.push((xs, ys));
            }
        }
    }
    hits
}

fn group_boxes(boxes: &[[f64; 4]]) -> Vec<([f64; 4], usize)> {
    struct Group {
        sum: [f64; 4],
        count: usize,
    }
    let mut groups: Vec<Group> = Vec::new();
    for &b in boxes {
        let mut matched = false;
        for g in &mut groups {
            let cnt = g.count as f64;
            let mx = g.sum[0] / cnt;
            let my = g.sum[1] / cnt;
            let mw = g.sum[2] / cnt;
            let mh = g.sum[3] / cnt;
            let delta = 0.2 * (b[2].min(mw) + b[3].min(mh)) * 0.5;
            if (b[0] - mx).abs() <= delta
                && (b[1] - my).abs() <= delta
                && ((b[0] + b[2]) - (mx + mw)).abs() <= delta
                && ((b[1] + b[3]) - (my + mh)).abs() <= delta
            {
                for i in 0..4 {
                    g.sum[i] += b[i];
                }
                g.count += 1;
                matched = true;
                break;
            }
        }
        if !matched {
            groups.push(Group { sum: b, count: 1 });
        }
    }
    groups
        .into_iter()
        .map(|g| {
            let cnt = g.count as f64;
            (
                [
                    g.sum[0] / cnt,
                    g.sum[1] / cnt,
                    g.sum[2] / cnt,
                    g.sum[3] / cnt,
                ],
                g.count,
            )
        })
        .collect()
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let min_area = (a[2] * a[3]).min(b[2] * b[3]).max(1e-9);
    (x1 - x0) * (y1 - y0) / min_area
}

fn detect_one(
    cascade: &Cascade,
    source: &GrayImage,
    scale_step: f64,
    min_face: f64,
    max_face: f64,
) -> Vec<([f64; 4], usize)> {
    let width = f64::from(source.width());
    let height = f64::from(source.height());
    let mut boxes = Vec::new();
    let mut scale = (min_face / cascade.width as f64).max(1.0);
    loop {
        let win_w = cascade.width as f64 * scale;
        let win_h = cascade.height as f64 * scale;
        if win_w > width.min(max_face) || win_h > height {
            break;
        }
        let scaled_w = ((width / scale).round() as u32).max(1);
        let scaled_h = ((height / scale).round() as u32).max(1);
        let step = if scale >= 2.0 { 1 } else { 2 };
        let hits = if (scale - 1.0).abs() < 1e-9 {
            scan_scale(cascade, source, step)
        } else {
            let scaled = resize_luma(source, scaled_w, scaled_h, Resample::Bilinear);
            scan_scale(cascade, &scaled, step)
        };
        for (xp, yp) in hits {
            boxes.push([
                xp as f64 * width / f64::from(scaled_w),
                yp as f64 * height / f64::from(scaled_h),
                win_w,
                win_h,
            ]);
        }
        scale *= scale_step;
    }
    group_boxes(&boxes)
}

/// Detect faces in `image`, returning normalized `(x0, y0, x1, y1, kind)` boxes.
/// Cached by `cache_key` when provided.
pub fn detect_faces(
    assets_dir: &Path,
    image: &RgbaImage,
    cache_key: Option<&str>,
    strong_only: bool,
) -> Vec<FaceBox> {
    if let Some(k) = cache_key {
        let cache = RESULT_CACHE.get_or_init(|| Mutex::new((VecDeque::new(), HashMap::new())));
        if let Ok(guard) = cache.lock()
            && let Some(found) = guard.1.get(&(k.to_string(), strong_only))
        {
            return found.clone();
        }
    }

    let result = detect_uncached(assets_dir, image, strong_only);

    if let Some(k) = cache_key {
        let cache = RESULT_CACHE.get_or_init(|| Mutex::new((VecDeque::new(), HashMap::new())));
        if let Ok(mut guard) = cache.lock() {
            let full_key = (k.to_string(), strong_only);
            if !guard.1.contains_key(&full_key) {
                guard.0.push_back(full_key.clone());
                guard.1.insert(full_key, result.clone());
                while guard.0.len() > RESULT_CACHE_SIZE {
                    if let Some(old) = guard.0.pop_front() {
                        guard.1.remove(&old);
                    }
                }
            }
        }
    }

    result
}

fn detect_uncached(assets_dir: &Path, image: &RgbaImage, strong_only: bool) -> Vec<FaceBox> {
    let cascades_dir = assets_dir.join("cascades");
    let (w, h) = image.dimensions();
    let ratio = (f64::from(DETECT_SIZE) / f64::from(w.max(h)).max(1.0)).min(1.0);
    let gw = ((f64::from(w) * ratio) as u32).max(1);
    let gh = ((f64::from(h) * ratio) as u32).max(1);
    let gray_full = to_grayscale(image);
    let gray = resize_luma(&gray_full, gw, gh, Resample::Bilinear);
    let min_face = 24.0f64.max(f64::from(gw.min(gh)) * 0.07);

    let mut found: Vec<([f64; 4], usize, &'static str)> = Vec::new();
    let mut weak: Vec<([f64; 4], usize, &'static str)> = Vec::new();

    for spec in CASCADES {
        if spec.mirror && (!found.is_empty() || strong_only) {
            continue;
        }
        let Some(cascade) = load_cascade(&cascades_dir, spec.file) else {
            continue;
        };
        let flips = if spec.mirror {
            &[false, true][..]
        } else {
            &[false][..]
        };
        for &flipped in flips {
            let source = if flipped {
                image::imageops::flip_horizontal(&gray)
            } else {
                gray.clone()
            };
            for (mut bx, count) in
                detect_one(&cascade, &source, spec.scale_step, min_face, f64::from(gw))
            {
                if flipped {
                    bx[0] = f64::from(gw) - bx[0] - bx[2];
                }
                if count >= spec.min_neighbors {
                    found.push((bx, count, spec.name));
                } else if count >= WEAK_NEIGHBORS && spec.name != "anime" {
                    weak.push((bx, count, spec.name));
                }
            }
        }
    }

    let mut candidates = if !found.is_empty() {
        found
    } else if strong_only {
        Vec::new()
    } else {
        weak
    };

    candidates.sort_by_key(|a| std::cmp::Reverse(a.1));
    let mut kept: Vec<([f64; 4], &'static str)> = Vec::new();
    for (bx, _count, name) in candidates {
        if kept.iter().any(|(k, _)| overlap(bx, *k) > 0.4) {
            continue;
        }
        kept.push((bx, name));
    }

    let gwf = f64::from(gw);
    let ghf = f64::from(gh);
    kept.into_iter()
        .map(|(b, _kind)| FaceBox {
            x0: b[0] / gwf,
            y0: b[1] / ghf,
            x1: (b[0] + b[2]) / gwf,
            y1: (b[1] + b[3]) / ghf,
        })
        .collect()
}
