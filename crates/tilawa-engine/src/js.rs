//! JavaScript number semantics the port keeps, so its output matches upstream's to the last digit.

/// `Math.round`: the nearest integer, with halves rounded toward +∞.
///
/// Rust's `f64::round` rounds halves away from zero, so it gives `-3` for `-2.5` where JavaScript gives `-2`.
pub fn math_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

#[cfg(test)]
mod tests {
    use super::math_round;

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
