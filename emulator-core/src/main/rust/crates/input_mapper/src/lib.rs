#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

/// Applies a symmetric radial deadzone to a normalized axis in `-1.0..=1.0`.
#[must_use]
pub fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    let clamped = value.clamp(-1.0, 1.0);
    let dz = deadzone.clamp(0.0, 0.95);
    let mag = clamped.abs();
    if mag <= dz {
        0.0
    } else {
        let scaled = (mag - dz) / (1.0 - dz);
        scaled.copysign(clamped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadzone_behavior() {
        assert!((apply_deadzone(0.05, 0.10) - 0.0).abs() < f32::EPSILON);
        assert!((apply_deadzone(1.0, 0.10) - 1.0).abs() < 1e-6);
        assert!((apply_deadzone(-1.0, 0.10) + 1.0).abs() < 1e-6);
    }
}
