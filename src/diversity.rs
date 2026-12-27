//! Bounded visual contrast ordering for explicitly non-chronological, silent
//! hard-cut montages. Pixel statistics are not semantic shot/subject labels.
//!
//! This module never selects, duplicates, retimes, or edits source media.
//! Callers must enforce montage eligibility and apply returned permutation to
//! all shot-linked properties. Unknown/unstable evidence retains prior order.

const SIDE: usize = 96;
const RGB_BYTES: usize = SIDE * SIDE * 3;
const GRID: usize = 8;
const CELLS: usize = GRID * GRID;
const HIST: usize = 8;
const MAX_SHOTS: usize = 24;
const BEAM_WIDTH: usize = 48;
const NEAR_LIMIT: f64 = 0.105;

#[derive(Clone, Debug, PartialEq)]
struct FrameDescriptor {
    // Position-sensitive pooled information distinguishes actual visible layout.
    luma: [f64; CELLS],
    chroma_u: [f64; CELLS],
    chroma_v: [f64; CELLS],
    hist: [f64; HIST],
    edges: [f64; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShotVisual {
    entry: FrameDescriptor,
    middle: FrameDescriptor,
    exit: FrameDescriptor,
    /// Mean within-shot descriptor difference, not measured camera/subject motion.
    pub variation: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderMetrics {
    pub comparable_pairs: usize,
    pub near_pairs: usize,
    pub mean_distance: f64,
    pub minimum_distance: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrderProposal {
    /// Original source-shot indices, with immutable first and last anchors.
    pub order: Vec<usize>,
    pub before: OrderMetrics,
    pub after: OrderMetrics,
}

fn cover_aperture(source_aspect: f64, output_aspect: f64, focus_x: Option<f64>, focus_y: Option<f64>, crop_zoom: Option<f64>) -> Option<(f64, f64, f64, f64)> {
    if !source_aspect.is_finite() || !output_aspect.is_finite()
        || !(0.2..=5.0).contains(&source_aspect) || !(0.2..=5.0).contains(&output_aspect) { return None; }
    let z = crop_zoom.unwrap_or(1.0);
    if !z.is_finite() || !(1.0..=1.18).contains(&z) { return None; }
    let fw = (output_aspect / source_aspect).min(1.0) / z;
    let fh = (source_aspect / output_aspect).min(1.0) / z;
    // Exactly the normalized inverse of effects.mjs focusedFitRect. FFmpeg
    // analysis frames were rescaled to 96x96, so x/y remain normalized source
    // coordinates despite differing display aspect ratios.
    let x = focus_x.unwrap_or(0.5);
    let y = focus_y.unwrap_or(0.5);
    if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) { return None; }
    Some(((x - fw * 0.5).clamp(0.0, 1.0 - fw), (y - fh * 0.5).clamp(0.0, 1.0 - fh), fw, fh))
}

fn one(frame: &[u8], aperture: (f64, f64, f64, f64)) -> Option<FrameDescriptor> {
    if frame.len() != RGB_BYTES { return None; }
    let (x, y, w, h) = aperture;
    let mut out = FrameDescriptor { luma: [0.; CELLS], chroma_u: [0.; CELLS], chroma_v: [0.; CELLS], hist: [0.; HIST], edges: [0.; 2] };
    // Sample 4x4 positions per cell; fixed work independent of source size.
    // Every sample is inside the viewport crop, never black matte or overlays.
    for cy in 0..GRID { for cx in 0..GRID {
        let i = cy * GRID + cx;
        for sy in 0..4 { for sx in 0..4 {
            let u = x + w * (cx as f64 + (sx as f64 + 0.5) / 4.0) / GRID as f64;
            let v = y + h * (cy as f64 + (sy as f64 + 0.5) / 4.0) / GRID as f64;
            let px = ((u * SIDE as f64).floor() as usize).min(SIDE - 1);
            let py = ((v * SIDE as f64).floor() as usize).min(SIDE - 1);
            let k = (py * SIDE + px) * 3;
            let r = frame[k] as f64 / 255.0;
            let g = frame[k + 1] as f64 / 255.0;
            let b = frame[k + 2] as f64 / 255.0;
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            out.luma[i] += l / 16.0;
            out.chroma_u[i] += ((b - l) * 0.5 + 0.5) / 16.0;
            out.chroma_v[i] += ((r - l) * 0.5 + 0.5) / 16.0;
            out.hist[((l * HIST as f64).floor() as usize).min(HIST-1)] += 1.0 / (CELLS * 16) as f64;
        }}
    }}
    for cy in 0..GRID { for cx in 0..GRID {
        let i = cy * GRID + cx;
        if cx + 1 < GRID { out.edges[0] += (out.luma[i] - out.luma[i + 1]).abs(); }
        if cy + 1 < GRID { out.edges[1] += (out.luma[i] - out.luma[i + GRID]).abs(); }
    }}
    for e in &mut out.edges { *e /= (GRID * (GRID - 1)) as f64; }
    let mean = out.luma.iter().sum::<f64>() / CELLS as f64;
    // Flat/empty/fade frames do not constitute usable contrast evidence.
    if mean < 0.025 || mean > 0.975 || (out.edges[0] + out.edges[1]) < 0.012 { return None; }
    Some(out)
}

fn distance_frame(a: &FrameDescriptor, b: &FrameDescriptor) -> f64 {
    let grid = |x: &[f64; CELLS], y: &[f64; CELLS]| x.iter().zip(y).map(|(u,v)|(u-v).abs()).sum::<f64>() / CELLS as f64;
    let light = grid(&a.luma, &b.luma);
    let color = (grid(&a.chroma_u, &b.chroma_u) + grid(&a.chroma_v, &b.chroma_v)) / 2.0;
    let h = a.hist.iter().zip(&b.hist).map(|(u,v)|(u-v).abs()).sum::<f64>() / 2.0;
    let e = ((a.edges[0]-b.edges[0]).abs() + (a.edges[1]-b.edges[1]).abs()) / 2.0;
    (0.58 * light + 0.16 * color + 0.18 * h + 0.08 * e).clamp(0.0, 1.0)
}

fn median4(v: [f64; 4]) -> f64 {
    let mut s = v;
    s.sort_by(f64::total_cmp);
    (s[1] + s[2]) * 0.5
}

/// Extract visible-crop evidence from exactly four real RGB24 96x96 frames.
/// Return None on ambiguous/incomplete or strongly discontinuous samples.
/// Do not use for contain, matte, changing crop/zoom, or unverified geometry.
pub fn describe_cover(pixels: &[u8], source_aspect: f64, output_aspect: f64, focus_x: Option<f64>, focus_y: Option<f64>, crop_zoom: Option<f64>) -> Option<ShotVisual> {
    if pixels.len() != 4 * RGB_BYTES { return None; }
    let aperture = cover_aperture(source_aspect, output_aspect, focus_x, focus_y, crop_zoom)?;
    let frames = pixels.chunks_exact(RGB_BYTES).map(|f| one(f, aperture)).collect::<Option<Vec<_>>>()?;
    let mut variation = 0.0;
    let mut max = 0f64;
    for pair in frames.windows(2) {
        let d = distance_frame(&pair[0], &pair[1]);
        variation += d / 3.0;
        max = max.max(d);
    }
    // A discontinuity/large pan or occlusion at this sparse sampling rate
    // makes a single representative image too unreliable for reordering.
    if max > 0.32 || variation > 0.21 { return None; }
    let mut middle = frames[0].clone();
    for k in 0..CELLS {
        middle.luma[k] = median4(std::array::from_fn(|i| frames[i].luma[k]));
        middle.chroma_u[k] = median4(std::array::from_fn(|i| frames[i].chroma_u[k]));
        middle.chroma_v[k] = median4(std::array::from_fn(|i| frames[i].chroma_v[k]));
    }
    for k in 0..HIST { middle.hist[k] = median4(std::array::from_fn(|i| frames[i].hist[k])); }
    // Preserve probability normalization after independent median pooling.
    let norm = middle.hist.iter().sum::<f64>();
    if norm <= 0.0 { return None; }
    for h in &mut middle.hist { *h /= norm; }
    for k in 0..2 { middle.edges[k] = median4(std::array::from_fn(|i| frames[i].edges[k])); }
    Some(ShotVisual { entry: frames[0].clone(), middle, exit: frames[3].clone(), variation })
}

/// Adjacent visual difference, not an aesthetic score. Direction matters:
/// compare representative cores as well as the actual outgoing/incoming sample.
pub fn adjacent_distance(a: &ShotVisual, b: &ShotVisual) -> f64 {
    0.72 * distance_frame(&a.middle, &b.middle) + 0.28 * distance_frame(&a.exit, &b.entry)
}

fn valid_permutation(order: &[usize], n: usize) -> bool {
    if order.len() != n || n == 0 || n > MAX_SHOTS { return false; }
    let mut seen = 0u32;
    for &i in order {
        if i >= n || seen & (1 << i) != 0 { return false; }
        seen |= 1 << i;
    }
    true
}

pub fn metrics(descriptors: &[Option<ShotVisual>], order: &[usize]) -> Option<OrderMetrics> {
    if !valid_permutation(order, descriptors.len()) || order.len() < 2 { return None; }
    let mut near = 0usize;
    let mut sum = 0.;
    let mut min = 1f64;
    let mut comparable = 0usize;
    for pair in order.windows(2) {
        let (Some(a), Some(b)) = (&descriptors[pair[0]], &descriptors[pair[1]]) else { continue; };
        let d = adjacent_distance(a, b);
        if !d.is_finite() || !(0.0..=1.0).contains(&d) { return None; }
        near += usize::from(d < NEAR_LIMIT);
        sum += d;
        min = min.min(d);
        comparable += 1;
    }
    if comparable == 0 { return None; }
    Some(OrderMetrics { comparable_pairs: comparable, near_pairs: near, mean_distance: sum / comparable as f64, minimum_distance: min })
}

#[derive(Clone)]
struct Path { order: Vec<usize>, used: u32, score: f64 }

/// Improve the permutation of existing shot indices for an explicitly
/// non-chronological, silent, hard-cut montage. No eligibility inference here:
/// pass `allow=false` unless caller has verified those conditions (and no
/// protected moments, dependent audio, transitions, or authored timing).
/// `prior` already includes any approved opening hook move; first and last are
/// immutable. `prominence` is optional measured color-cluster area per shot,
/// not a person/object label. Unknown descriptors lock the prior order.
/// Deterministic bounded beam search; no random seed or external calls.
pub fn improve_order(descriptors: &[Option<ShotVisual>], prominence: &[Option<f64>], prior: &[usize], allow: bool) -> Option<OrderProposal> {
    let n = descriptors.len();
    if !allow || n < 5 || n > MAX_SHOTS || prominence.len() != n || !valid_permutation(prior, n) { return None; }
    if descriptors.iter().any(Option::is_none) || prominence.iter().flatten().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v)) { return None; }
    let before = metrics(descriptors, prior)?;
    if before.near_pairs == 0 || before.comparable_pairs != n - 1 { return None; }
    let hook = prior[0];
    let closing = prior[n - 1];
    let mut dist = vec![vec![0.0; n]; n];
    for i in 0..n { for j in 0..n {
        if i != j { dist[i][j] = adjacent_distance(descriptors[i].as_ref()?, descriptors[j].as_ref()?); }
    }}
    let mut original_pos = vec![0usize; n];
    for (p, &i) in prior.iter().enumerate() { original_pos[i] = p; }
    let edge = |a: usize, b: usize| {
        let d = dist[a][b];
        // Measured contrast dominates. Small tie-breakers encourage changes
        // in salient-region size and discourage gratuitous chronology jumps.
        let salience = match (prominence[a], prominence[b]) {
            (Some(x), Some(y)) => ((x.max(0.0001) / y.max(0.0001)).ln().abs() / 2.0).min(1.0) * 0.025,
            _ => 0.0,
        };
        let jump = original_pos[a].abs_diff(original_pos[b]).saturating_sub(1) as f64 / (n - 1) as f64;
        d + salience - 0.045 * jump - if d < NEAR_LIMIT { 0.27 } else { 0.0 }
    };
    let mut beam = vec![Path { order: vec![hook], used: 1u32 << hook, score: 0.0 }];
    for depth in 1..n {
        let mut expanded = Vec::new();
        for path in &beam {
            let a = *path.order.last()?;
            for b in 0..n {
                if path.used & (1u32 << b) != 0 || (depth == n - 1) != (b == closing) { continue; }
                let mut next = path.clone();
                next.order.push(b);
                next.used |= 1u32 << b;
                next.score += edge(a,b);
                expanded.push(next);
            }
        }
        // Use lexicographic shot indices to make equal-score ties deterministic.
        expanded.sort_by(|a,b| b.score.total_cmp(&a.score).then_with(|| a.order.cmp(&b.order)));
        expanded.truncate(BEAM_WIDTH);
        if expanded.is_empty() { return None; }
        beam = expanded;
    }
    // Objective adoption is independent of the salience/chronology tie-breakers.
    // No measurable improvement, no change. Retain a useful worst transition.
    let mut accepted = beam.into_iter().filter_map(|p| {
        let after = metrics(descriptors, &p.order)?;
        if after.near_pairs >= before.near_pairs || after.mean_distance < before.mean_distance + 0.012
            || after.minimum_distance + 0.018 < before.minimum_distance { return None; }
        Some(OrderProposal { order: p.order, before, after })
    }).collect::<Vec<_>>();
    accepted.sort_by(|a,b| a.after.near_pairs.cmp(&b.after.near_pairs)
        .then_with(|| b.after.mean_distance.total_cmp(&a.after.mean_distance))
        .then_with(|| a.order.cmp(&b.order)));
    accepted.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pattern(kind: usize) -> Vec<u8> {
        let mut p = vec![0u8; RGB_BYTES];
        for y in 0..SIDE { for x in 0..SIDE {
            let k = (y * SIDE + x) * 3;
            let a = match kind {
                0 => x < SIDE / 2,
                1 => y < SIDE / 2,
                _ => (x < SIDE / 2) == (y < SIDE / 2),
            };
            let color = if a { [30,40,50] } else { [225,205,195] };
            p[k..k+3].copy_from_slice(&color);
        }}
        p.repeat(4)
    }
    fn shot(kind: usize) -> Option<ShotVisual> { describe_cover(&pattern(kind), 1.0, 1.0, None, None, None) }
    #[test]
    fn repeated_neighbors_are_spaced_and_anchors_preserved() {
        let d = [0,0,1,1,2,2].iter().map(|&k|shot(k)).collect::<Vec<_>>();
        let prior = [0,1,2,3,4,5];
        let p = improve_order(&d, &[None;6], &prior, true).unwrap();
        assert_eq!(p.order[0],0); assert_eq!(p.order[5],5);
        assert!(valid_permutation(&p.order,6));
        assert_eq!(p.before.near_pairs,3); assert!(p.after.near_pairs < p.before.near_pairs);
        assert!(p.after.mean_distance > p.before.mean_distance);
        assert_eq!(p, improve_order(&d,&[None;6],&prior,true).unwrap());
        assert!(improve_order(&d,&[None;6],&prior,false).is_none());
    }
    #[test]
    fn identical_unknown_and_invalid_retain_order() {
        let mut d = vec![shot(0);6];
        let prior = [0,1,2,3,4,5];
        assert!(improve_order(&d,&[None;6],&prior,true).is_none());
        d[2]=None;
        assert!(improve_order(&d,&[None;6],&prior,true).is_none());
        assert!(improve_order(&d,&[None;6],&[0,1,1,3,4,5],true).is_none());
        assert!(describe_cover(&[0;4*RGB_BYTES],1.,1.,None,None,None).is_none());
    }
    #[test]
    fn cover_geometry_and_exact_sample_bounds() {
        let (x,y,w,h)=cover_aperture(16./9.,9./16.,Some(0.9),None,None).unwrap();
        assert!((x+w-1.).abs()<1e-9 && y.abs()<1e-9 && h==1.0);
        let (x,y,w,h)=cover_aperture(9./16.,16./9.,None,Some(0.1),None).unwrap();
        assert!(x.abs()<1e-9 && y.abs()<1e-9 && w==1.0 && h<1.0);
        let (x,y,w,h)=cover_aperture(16./9.,9./16.,Some(1.),Some(0.),Some(1.18)).unwrap();
        assert!((x+w-1.).abs()<1e-9 && y.abs()<1e-9 && (h-1./1.18).abs()<1e-9);
        assert!(cover_aperture(1.,1.,Some(f64::NAN),None,None).is_none());
        assert!(cover_aperture(1.,1.,None,None,Some(1.19)).is_none());
        assert!(describe_cover(&pattern(0)[..RGB_BYTES],1.,1.,None,None,None).is_none());
        let a=shot(0).unwrap();let b=shot(1).unwrap();
        assert_eq!(adjacent_distance(&a,&a),0.0);
        assert!(adjacent_distance(&a,&b)>NEAR_LIMIT);
    }
}
