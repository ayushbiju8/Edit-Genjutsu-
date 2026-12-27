//! Bounded grayscale diagnostics for footage-window selection.
//! A sparse translation search may distinguish coherent whole-image motion
//! from uncompensated local change. It does not identify cameras, people,
//! emotional states, subject motion, stabilization, or actual scene cuts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MotionMetrics {
    /// Normalized coherent-shift proxy (0..1), not a physical speed.
    pub global_shift: f64,
    /// Mean absolute grayscale difference after approximate translation (0..1).
    pub residual: f64,
    /// Widespread residual discontinuity proxy (0..1), not a cut classifier.
    pub abrupt: f64,
}

const BLOCKS: usize = 16;
fn fit(a: &[u8], b: &[u8], side: usize, radius: usize, dx: isize, dy: isize) -> [f64; BLOCKS] {
    let mut errors = [0u32; BLOCKS];
    let mut counts = [0u32; BLOCKS];
    let extent = side - 2 * radius;
    // One fixed common interior is used for every offset to prevent a large
    // shift winning merely because it compares fewer (or easier) pixels.
    for y in (radius..side - radius).step_by(2) {
        let by = ((y - radius) * 4 / extent).min(3);
        for x in (radius..side - radius).step_by(2) {
            let bx = ((x - radius) * 4 / extent).min(3);
            let k = by * 4 + bx;
            let q = (y as isize + dy) as usize * side + (x as isize + dx) as usize;
            errors[k] += a[y * side + x].abs_diff(b[q]) as u32;
            counts[k] += 1;
        }
    }
    core::array::from_fn(|i| errors[i] as f64 / (255. * counts[i] as f64))
}
fn robust(mut errors: [f64; BLOCKS]) -> f64 {
    errors.sort_by(f64::total_cmp);
    // The least matching four blocks may contain foreground or an occluder.
    // Suppress their influence on translation, but not the reported residual.
    errors[..12].iter().sum::<f64>() / 12.
}

#[derive(Clone,Copy,Debug,PartialEq)]
pub(crate) struct TranslationEvidence {
    pub metrics:MotionMetrics,
    pub confidence:f64,
    pub zero_error:f64,
    pub search_edge:bool,
}
pub fn motion_metrics(a:&[u8],b:&[u8],side:usize)->Option<MotionMetrics>{
    translation_evidence(a,b,side).map(|e|e.metrics)
}
pub(crate) fn translation_evidence(a: &[u8], b: &[u8], side: usize) -> Option<TranslationEvidence> {
    if !(32..=128).contains(&side) || a.len() != side * side || b.len() != side * side {
        return None;
    }
    let radius = (side / 10).clamp(3, 6);
    let zero = fit(a, b, side, radius, 0, 0);
    let zero_score = robust(zero);
    let mut best = zero;
    let mut shift = 0.;
    let mut search_edge=false;
    let mut best_score = zero_score;
    let r = radius as isize;
    for dy in -r..=r {
        for dx in -r..=r {
            if dx == 0 && dy == 0 { continue; }
            let length = (dx as f64).hypot(dy as f64);
            let errors = fit(a, b, side, radius, dx, dy);
            // Prefer the smaller trustworthy displacement when multiple
            // translations fit (flat regions, periodic patterns).
            let score = robust(errors) + length * 0.0012_f64;
            if score < best_score {
                best_score = score;
                shift = length;
                search_edge=dx.abs()==r||dy.abs()==r;
                best = errors;
            }
        }
    }
    let fitted = robust(best);
    let improvement = (zero_score - fitted).max(0.);
    let confidence = (improvement / 0.07).clamp(0., 1.)
        * (improvement / zero_score.max(0.025)).clamp(0., 1.);
    let global_shift = (shift / radius as f64).clamp(0., 1.) * confidence;
    let residual = best.iter().sum::<f64>() / BLOCKS as f64;
    let widespread = best.iter().filter(|x| **x > 0.15).count() as f64 / BLOCKS as f64;
    let abrupt = ((fitted - 0.10) / 0.21).clamp(0., 1.) * widespread;
    Some(TranslationEvidence{metrics:MotionMetrics { global_shift, residual, abrupt },confidence,zero_error:zero_score,search_edge})
}

/// Give mild credit for localized compensated change; downgrade widespread
/// discontinuity and severe coherent shift. All inputs are descriptive proxies.
pub fn motion_salience(m: MotionMetrics) -> f64 {
    let activity = (m.residual / 0.11).clamp(0., 1.);
    let high_shift = ((m.global_shift - 0.45) / 0.55).clamp(0., 1.);
    ((0.26 + 0.74 * activity) * (1. - 0.65 * m.abrupt) * (1. - 0.52 * high_shift)).clamp(0., 1.)
}

/// Additive DP cost for avoidable entry/exit on low-signal or unstable
/// samples. Only assess samples inside the retained interval; no penalty
/// beyond the original ends or based on omitted footage. The two local
/// edges together contribute at most 0.32, regardless of window length.
/// The caller retains its average window salience and temporal diversity
/// terms. This is a sparse-sampling diagnostic, never a semantic edit score.
pub fn boundary_penalty(quality: &[f64], metrics: &[MotionMetrics], source: u32, start: u32, len: u32) -> f64 {
    if quality.is_empty() || metrics.len() + 1 != quality.len() || source == 0 || len == 0
        || start > source || len > source - start {
        return 0.;
    }
    let n = quality.len();
    let index = |x: u32| ((x as u64 * n as u64 / source as u64) as usize).min(n - 1);
    let lo = index(start);
    let hi = index(start + len - 1);
    let sample = |i: usize| 1. - quality[i].clamp(0., 1.);
    let unstable = |i: usize| {
        let m = metrics[i];
        (0.68 * m.abrupt + 0.32 * ((m.global_shift - 0.55) / 0.45).clamp(0., 1.)).clamp(0., 1.)
    };
    let mut cost = 0.;
    if start > 0 {
        let q = (sample(lo) * 0.72 + sample((lo + 1).min(hi)) * 0.28).min(1.);
        let u = if hi > lo { unstable(lo) } else { 0. };
        cost += (0.08 * q + 0.08 * u).min(0.16);
    }
    if start + len < source {
        let q = (sample(hi) * 0.72 + sample(hi.saturating_sub(1).max(lo)) * 0.28).min(1.);
        let u = if hi > lo { unstable(hi - 1) } else { 0. };
        cost += (0.08 * q + 0.08 * u).min(0.16);
    }
    cost
}

#[cfg(test)]
mod tests {
    use super::*;
    fn texture(seed: u32) -> Vec<u8> {
        let mut s = seed;
        (0..64*64).map(|_| {s = s.wrapping_mul(1664525).wrapping_add(1013904223); (s>>24) as u8}).collect()
    }
    #[test]
    fn separates_translated_local_and_widespread_changes() {
        let a = texture(771);
        let mut p = vec![127; 64*64];
        for y in 0..62 { for x in 0..59 {p[(y+2)*64+x+5]=a[y*64+x];}}
        let mut local = a.clone();
        for y in 19..43 {for x in 20..37 {local[y*64+x]=255-local[y*64+x];}}
        let cut = texture(999);
        let pan = motion_metrics(&a,&p,64).unwrap();
        let subject = motion_metrics(&a,&local,64).unwrap();
        let jump = motion_metrics(&a,&cut,64).unwrap();
        println!("synthetic pan={pan:?} local={subject:?} cut={jump:?}");
        assert!(pan.global_shift>0.7 && pan.residual<0.01 && pan.abrupt<0.01);
        assert!(subject.global_shift<0.05 && subject.residual>0.04 && subject.abrupt<0.05);
        assert!(jump.residual>0.25 && jump.abrupt>0.65);
        assert!(motion_salience(subject)>motion_salience(pan));
        assert!(motion_salience(subject)>motion_salience(jump));
    }
    #[test]
    fn static_and_black_do_not_invent_translation() {
        let a=vec![0;64*64];
        assert_eq!(motion_metrics(&a,&a,64).unwrap(),MotionMetrics::default());
        let white=vec![255;64*64];
        let b=motion_metrics(&a,&white,64).unwrap();
        assert_eq!(b.global_shift,0.);assert!(b.abrupt>0.9);
        assert!(motion_metrics(&a,&white,5).is_none());
        assert!(motion_metrics(&a[..100],&white,64).is_none());
    }
    #[test]
    fn boundary_cost_relocates_equal_salience_window_from_bad_edges() {
        let q=[1.,0.1,0.2,0.8,1.,1.,1.,0.1,0.1,1.];
        let mut m=[MotionMetrics::default();9];
        m[1].abrupt=1.;m[6].global_shift=1.;
        let bad=boundary_penalty(&q,&m,100,10,50);
        let good=boundary_penalty(&q,&m,100,40,30);
        println!("boundary costs bad={bad:.5} good={good:.5}");
        assert!(bad>good+0.08);
        assert_eq!(boundary_penalty(&q,&m,100,0,100),0.);
        assert_eq!(boundary_penalty(&q,&m,100,80,40),0.);
        assert!((0.0..=0.32).contains(&bad));
    }
}
