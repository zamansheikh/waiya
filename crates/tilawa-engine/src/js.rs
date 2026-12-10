//! JavaScript number semantics the port keeps, so its output matches upstream's to the last digit (docs/PORTING.md).

use std::cmp::Ordering;

/// `Math.max(a, b)`: NaN if either is NaN (`f64::max` would ignore it).
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a > b || (a == 0.0 && b == 0.0 && a.is_sign_positive()) { a } else { b }
}

/// `Math.min(a, b)`: NaN if either is NaN.
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a < b || (a == 0.0 && b == 0.0 && a.is_sign_negative()) { a } else { b }
}

/// The ordering of a JS comparator `(a, b) => a - b`: a NaN difference counts as equal.
pub fn cmp_f64(a: f64, b: f64) -> Ordering {
    let d = a - b;
    if d < 0.0 { Ordering::Less } else if d > 0.0 { Ordering::Greater } else { Ordering::Equal }
}

/// `x | 0`: ToInt32 (truncate toward zero, wrap modulo 2^32; NaN and infinities give 0).
pub fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    let t = x.trunc() % 4_294_967_296.0;
    let t = if t < 0.0 { t + 4_294_967_296.0 } else { t };
    t as u32 as i32
}

/// `Math.round`: the nearest integer, with halves rounded toward +∞.
///
/// Rust's `f64::round` rounds halves away from zero, so it gives `-3` for `-2.5` where JavaScript gives `-2`.
pub fn math_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_min_propagate_nan() {
        assert!(max(f64::NAN, 1.0).is_nan());
        assert!(min(1.0, f64::NAN).is_nan());
        assert_eq!(max(1.0, 2.0), 2.0);
        assert_eq!(min(1.0, 2.0), 1.0);
    }

    #[test]
    fn cmp_treats_nan_as_equal() {
        assert_eq!(cmp_f64(1.0, 2.0), Ordering::Less);
        assert_eq!(cmp_f64(f64::NAN, 2.0), Ordering::Equal);
    }

    #[test]
    fn to_int32_wraps_like_js() {
        assert_eq!(to_int32(3.7), 3);
        assert_eq!(to_int32(-3.7), -3);
        assert_eq!(to_int32(4_294_967_296.0 + 5.0), 5);
        assert_eq!(to_int32(2_147_483_648.0), -2_147_483_648);
        assert_eq!(to_int32(f64::NAN), 0);
    }

    #[test]
    fn rounds_halves_toward_positive_infinity() {
        assert_eq!(math_round(2.5), 3.0);
        assert_eq!(math_round(-2.5), -2.0);
        assert_eq!(math_round(-0.5), 0.0);
        assert_eq!(math_round(1.4999), 1.0);
        assert_eq!(math_round(-1.5001), -2.0);
    }

    #[test]
    fn keeps_values_just_under_a_half_down() {
        // floor(x + 0.5) would give 1 here, because x + 0.5 rounds up to 1.0.
        assert_eq!(math_round(0.499_999_999_999_999_94), 0.0);
    }

    #[test]
    fn passes_non_finite_values_through() {
        assert!(math_round(f64::NAN).is_nan());
        assert_eq!(math_round(f64::INFINITY), f64::INFINITY);
        assert_eq!(math_round(f64::NEG_INFINITY), f64::NEG_INFINITY);
    }
}
