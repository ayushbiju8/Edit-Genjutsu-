//! Frame-relative, validated cubic Bézier animation for real visual clip properties.
//! Keyframes carry the outgoing segment easing; implicit frame zero uses base transform.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    X,
    Y,
    Scale,
    Rotation,
    Opacity,
    CropFocusX,
    CropFocusY,
    CropZoom,
}
impl Property {
    pub const ALL: [Self; 8] = [Self::X, Self::Y, Self::Scale, Self::Rotation, Self::Opacity, Self::CropFocusX, Self::CropFocusY, Self::CropZoom];
    pub fn is_crop(self) -> bool { matches!(self, Self::CropFocusX | Self::CropFocusY | Self::CropZoom) }
    pub fn limits(self) -> (f64, f64) {
        match self {
            Self::X => (-2160., 2160.),
            Self::Y => (-3840., 3840.),
            Self::Scale => (0.1, 4.),
            Self::Rotation => (-360., 360.),
            Self::Opacity => (0., 1.),
            Self::CropFocusX | Self::CropFocusY => (0., 1.),
            Self::CropZoom => (1., 1.18),
        }
    }
}
pub const LINEAR: [f64; 4] = [1. / 3., 1. / 3., 2. / 3., 2. / 3.];
pub const EASE_OUT: [f64; 4] = [0.16, 0.7, 0.35, 1.];
fn default_curve() -> [f64; 4] {
    LINEAR
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Keyframe {
    pub property: Property,
    pub frame: u32,
    pub value: f64,
    #[serde(default = "default_curve")]
    pub curve: [f64; 4],
}
impl Keyframe {
    pub fn new(property: Property, frame: u32, value: f64, curve: [f64; 4]) -> Self {
        Self {
            property,
            frame,
            value,
            curve,
        }
    }
}

pub fn valid_curve(c: [f64; 4]) -> bool {
    c.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)) && c[0] <= c[2] && c[1] <= c[3]
}
pub fn validate(keys: &[Keyframe], max_frame: u32) -> Result<(), String> {
    if keys.len() > 500 {
        return Err("Too many keyframes on clip (maximum 500)".into());
    }
    let mut seen = HashSet::new();
    for k in keys {
        let (lo, hi) = k.property.limits();
        if k.frame > max_frame
            || !k.value.is_finite()
            || k.value < lo
            || k.value > hi
            || !valid_curve(k.curve)
            || !seen.insert((k.property, k.frame))
        {
            return Err(
                "Invalid or duplicate keyframe, value, easing, or clip-relative frame".into(),
            );
        }
    }
    Ok(())
}
fn cubic(b: f64, c: f64, t: f64) -> f64 {
    let s = 1. - t;
    3. * s * s * t * b + 3. * s * t * t * c + t * t * t
}
fn parameter(c: [f64; 4], x: f64) -> f64 {
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..36 {
        let mid = (lo + hi) / 2.;
        if cubic(c[0], c[2], mid) < x {
            lo = mid
        } else {
            hi = mid
        }
    }
    (lo + hi) / 2.
}
pub fn ease(c: [f64; 4], x: f64) -> f64 {
    if x <= 0. {
        0.
    } else if x >= 1. {
        1.
    } else {
        cubic(c[1], c[3], parameter(c, x))
    }
}
fn points(keys: &[Keyframe], property: Property, base: f64) -> Vec<Keyframe> {
    let mut p = keys
        .iter()
        .filter(|k| k.property == property)
        .cloned()
        .collect::<Vec<_>>();
    p.sort_by_key(|k| k.frame);
    if p.first().is_some_and(|k| k.frame > 0) {
        p.insert(0, Keyframe::new(property, 0, base, LINEAR))
    }
    p
}
pub fn sample(keys: &[Keyframe], property: Property, base: f64, frame: f64) -> f64 {
    let p = points(keys, property, base);
    if p.is_empty() {
        return base;
    }
    if frame <= p[0].frame as f64 {
        return p[0].value;
    }
    for seg in p.windows(2) {
        if frame <= seg[1].frame as f64 {
            let t = (frame - seg[0].frame as f64) / (seg[1].frame - seg[0].frame) as f64;
            return seg[0].value + (seg[1].value - seg[0].value) * ease(seg[0].curve, t);
        }
    }
    p.last().unwrap().value
}
fn lerp(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn normalize(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let norm = |x: f64, lo: f64, hi: f64| {
        if (hi - lo).abs() < 1e-10 {
            0.
        } else {
            ((x - lo) / (hi - lo)).clamp(0., 1.)
        }
    };
    [norm(p[0], a[0], b[0]), norm(p[1], a[1], b[1])]
}
fn subcurves(c: [f64; 4], x: f64) -> ([f64; 4], [f64; 4], f64) {
    let t = parameter(c, x);
    let a = [0., 0.];
    let b = [c[0], c[1]];
    let d = [c[2], c[3]];
    let e = [1., 1.];
    let ab = lerp(a, b, t);
    let bd = lerp(b, d, t);
    let de = lerp(d, e, t);
    let l = lerp(ab, bd, t);
    let r = lerp(bd, de, t);
    let m = lerp(l, r, t);
    let l1 = normalize(ab, a, m);
    let l2 = normalize(l, a, m);
    let r1 = normalize(r, m, e);
    let r2 = normalize(de, m, e);
    let mut left = [l1[0], l1[1], l2[0], l2[1]];
    let mut right = [r1[0], r1[1], r2[0], r2[1]];
    // Protect against floating-point rounding around monotonic boundary values.
    left[2] = left[2].max(left[0]);
    left[3] = left[3].max(left[1]);
    right[2] = right[2].max(right[0]);
    right[3] = right[3].max(right[1]);
    (left, right, m[1])
}
pub fn split(
    keys: &[Keyframe],
    base: impl Fn(Property) -> f64,
    frame: u32,
) -> (Vec<Keyframe>, Vec<Keyframe>) {
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for prop in Property::ALL {
        let mut p = points(keys, prop, base(prop));
        if p.is_empty() {
            continue;
        }
        if !p.iter().any(|k| k.frame == frame) {
            let next = p.iter().position(|k| k.frame > frame);
            match next {
                Some(i) if i > 0 => {
                    let lo = p[i - 1].clone();
                    let hi = p[i].clone();
                    let t = (frame - lo.frame) as f64 / (hi.frame - lo.frame) as f64;
                    let (l, r, y) = subcurves(lo.curve, t);
                    p[i - 1].curve = l;
                    p.insert(
                        i,
                        Keyframe::new(prop, frame, lo.value + (hi.value - lo.value) * y, r),
                    );
                }
                _ => {
                    let val = sample(keys, prop, base(prop), frame as f64);
                    p.push(Keyframe::new(prop, frame, val, LINEAR));
                }
            }
        }
        for k in p {
            if k.frame <= frame {
                left.push(k.clone())
            }
            if k.frame >= frame {
                let mut v = k;
                v.frame -= frame;
                right.push(v)
            }
        }
    }
    (left, right)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_keyframe_and_easing() {
        let k = vec![
            Keyframe::new(Property::Scale, 0, 1., EASE_OUT),
            Keyframe::new(Property::Scale, 30, 2., LINEAR),
        ];
        assert_eq!(sample(&k, Property::Scale, 1., 0.), 1.);
        assert_eq!(sample(&k, Property::Scale, 1., 30.), 2.);
        assert!(sample(&k, Property::Scale, 1., 15.) > 1.5);
    }
    #[test]
    fn split_preserves_curve() {
        let k = vec![
            Keyframe::new(Property::X, 0, -90., EASE_OUT),
            Keyframe::new(Property::X, 30, 180., LINEAR),
        ];
        let (l, r) = split(&k, |_| 0., 13);
        for n in 0..=30 {
            let got = if n <= 13 {
                sample(&l, Property::X, 0., n as f64)
            } else {
                sample(&r, Property::X, 0., (n - 13) as f64)
            };
            assert!(
                (got - sample(&k, Property::X, 0., n as f64)).abs() < 1e-6,
                "frame {n}"
            );
        }
        assert!(validate(&l, 13).is_ok());
        assert!(validate(&r, 17).is_ok());
    }
    #[test]
    fn animated_crop_split_and_limits() {
        let keys=vec![
            Keyframe::new(Property::CropFocusX,6,0.8,EASE_OUT),
            Keyframe::new(Property::CropFocusX,30,0.1,LINEAR),
            Keyframe::new(Property::CropFocusY,0,0.7,LINEAR),
            Keyframe::new(Property::CropZoom,0,1.,LINEAR),
            Keyframe::new(Property::CropZoom,30,1.18,LINEAR),
        ];
        let base=|p|if p==Property::CropZoom{1.}else{0.25};
        let (l,r)=split(&keys,base,13);
        for prop in [Property::CropFocusX,Property::CropFocusY,Property::CropZoom] {
            for n in 0..=30{
                let got=if n<=13{sample(&l,prop,base(prop),n as f64)}else{sample(&r,prop,base(prop),(n-13)as f64)};
                assert!((got-sample(&keys,prop,base(prop),n as f64)).abs()<1e-6);
            }
        }
        assert!(validate(&l,13).is_ok()&&validate(&r,17).is_ok());
        for bad in [0.99,1.181,f64::NAN]{assert!(validate(&[Keyframe::new(Property::CropZoom,0,bad,LINEAR)],1).is_err());}
        assert_eq!(serde_json::to_string(&Property::CropFocusX).unwrap(),"\"crop_focus_x\"");
    }
    #[test]
    fn duplicate_out_of_range_rejected() {
        let k = Keyframe::new(Property::Opacity, 4, 0.5, LINEAR);
        assert!(validate(&[k.clone(), k], 5).is_err());
        assert!(validate(&[Keyframe::new(Property::Opacity, 9, 0.5, LINEAR)], 5).is_err());
    }
}
