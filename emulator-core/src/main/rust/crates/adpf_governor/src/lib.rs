#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermalTier {
    Cool = 0,
    Warm = 1,
    Throttled = 2,
}

/// Evaluates the two-tier thermal ladder from `AThermal` headroom (0.0..=1.5).
#[must_use]
pub fn classify_thermal_headroom(headroom: f32) -> ThermalTier {
    if headroom >= 0.90 {
        ThermalTier::Throttled
    } else if headroom >= 0.70 {
        ThermalTier::Warm
    } else {
        ThermalTier::Cool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_ladder_tiers() {
        assert_eq!(classify_thermal_headroom(0.45), ThermalTier::Cool);
        assert_eq!(classify_thermal_headroom(0.75), ThermalTier::Warm);
        assert_eq!(classify_thermal_headroom(0.95), ThermalTier::Throttled);
    }
}
