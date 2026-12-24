#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

/// Default hysteresis thresholds (`FR-THM-4`).
pub const T1_ENTER_HEADROOM: f32 = 0.80;
pub const T1_EXIT_HEADROOM: f32 = 0.70;
pub const T2_ENTER_HEADROOM: f32 = 0.95;
pub const T2_EXIT_HEADROOM: f32 = 0.85;
/// Thermal Mode shifts all thresholds earlier by 0.10 (`US-THM-2`).
pub const THERMAL_MODE_SHIFT: f32 = 0.10;
/// Minimum dwell time in a thermal tier before stepping down (30 seconds).
pub const MIN_DWELL_NS: u64 = 30_000_000_000;
/// `last_transition_ns` value meaning no tier change has happened yet.
const NO_TRANSITION: u64 = u64::MAX;

/// Frame-rate ladder: the divisors of the 120 Hz panel from 60 down to 20 fps.
pub const FPS_LADDER: [u32; 5] = [60, 40, 30, 24, 20];

/// ADPF target work duration in nanoseconds for a ladder rung (`1e9 / fps`, rounded).
#[must_use]
pub const fn target_period_ns(fps: u32) -> u64 {
    if fps == 0 {
        return 0;
    }
    let fps = fps as u64;
    (1_000_000_000 + fps / 2) / fps
}

/// Thermal ladder tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ThermalTier {
    Cool = 0,
    Warm = 1,
    Throttled = 2,
}

impl ThermalTier {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Warm,
            2 => Self::Throttled,
            _ => Self::Cool,
        }
    }
}

/// Frame pacing target returned to `xenia-android-runtime` on each presented frame.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeFramePacingTarget {
    pub target_fps: u32,
    pub max_worker_threads: u32,
    pub thermal_tier: u8,
    pub hud_downsample: u8,
    pub _pad: [u8; 2],
}

impl Default for XeFramePacingTarget {
    fn default() -> Self {
        Self {
            target_fps: 30,
            max_worker_threads: 6,
            thermal_tier: 0,
            hud_downsample: 1,
            _pad: [0; 2],
        }
    }
}

/// Stateless classification helper for unit tests and telemetry labeling.
#[must_use]
pub fn classify_thermal_headroom(headroom: f32) -> ThermalTier {
    if headroom >= T2_ENTER_HEADROOM {
        ThermalTier::Throttled
    } else if headroom >= T1_ENTER_HEADROOM {
        ThermalTier::Warm
    } else {
        ThermalTier::Cool
    }
}

/// Lock-free closed-loop ADPF + 1 Hz `AThermal` thermal ladder governor (`#![forbid(unsafe_code)]`).
pub struct AdpfGovernor {
    base_target_fps: AtomicU32,
    thermal_mode: AtomicBool,
    degraded_no_athermal: AtomicBool,
    headroom_bits: AtomicU32,
    current_tier: AtomicU8,
    last_transition_ns: AtomicU64,
    last_work_ns: AtomicU64,
    ema_work_ns: AtomicU64,
}

impl AdpfGovernor {
    #[must_use]
    pub const fn new(base_target_fps: u32, thermal_mode_enabled: bool) -> Self {
        Self {
            base_target_fps: AtomicU32::new(if base_target_fps == 0 {
                30
            } else {
                base_target_fps
            }),
            thermal_mode: AtomicBool::new(thermal_mode_enabled),
            degraded_no_athermal: AtomicBool::new(false),
            headroom_bits: AtomicU32::new(0),
            current_tier: AtomicU8::new(0),
            last_transition_ns: AtomicU64::new(NO_TRANSITION),
            last_work_ns: AtomicU64::new(0),
            ema_work_ns: AtomicU64::new(0),
        }
    }

    pub fn configure(&self, base_target_fps: u32, thermal_mode_enabled: bool) {
        let fps = if FPS_LADDER.contains(&base_target_fps) {
            base_target_fps
        } else {
            30
        };
        self.base_target_fps.store(fps, Ordering::Release);
        self.thermal_mode
            .store(thermal_mode_enabled, Ordering::Release);
        self.current_tier.store(0, Ordering::Release);
        self.last_transition_ns
            .store(NO_TRANSITION, Ordering::Release);
    }

    pub fn set_thermal_mode(&self, enabled: bool) {
        self.thermal_mode.store(enabled, Ordering::Release);
    }

    #[must_use]
    pub fn thermal_mode(&self) -> bool {
        self.thermal_mode.load(Ordering::Acquire)
    }

    pub fn set_degraded_mode(&self, degraded: bool) {
        self.degraded_no_athermal.store(degraded, Ordering::Release);
    }

    #[must_use]
    pub fn is_degraded(&self) -> bool {
        self.degraded_no_athermal.load(Ordering::Acquire)
    }

    /// Updates the latest 1 Hz `AThermal` headroom sample (clamped to `[0.0, 2.0]`).
    pub fn update_thermal_headroom(&self, headroom: f32) {
        let v = if headroom.is_finite() {
            headroom.clamp(0.0, 2.0)
        } else {
            0.0
        };
        self.headroom_bits.store(v.to_bits(), Ordering::Release);
    }

    #[must_use]
    pub fn current_headroom(&self) -> f32 {
        f32::from_bits(self.headroom_bits.load(Ordering::Acquire))
    }

    #[must_use]
    pub fn current_tier(&self) -> ThermalTier {
        ThermalTier::from_u8(self.current_tier.load(Ordering::Acquire))
    }

    #[must_use]
    pub fn ema_work_ns(&self) -> u64 {
        self.ema_work_ns.load(Ordering::Acquire)
    }

    /// Lock-free, zero-alloc per-frame step: updates EWMA work duration, applies hysteresis
    /// ladder transitions, and returns the active `XeFramePacingTarget`.
    #[must_use]
    pub fn step(&self, actual_work_ns: u64, now_monotonic_ns: u64) -> XeFramePacingTarget {
        self.last_work_ns.store(actual_work_ns, Ordering::Relaxed);
        let prev_ema = self.ema_work_ns.load(Ordering::Relaxed);
        let next_ema = if prev_ema == 0 {
            actual_work_ns
        } else {
            (prev_ema * 7 + actual_work_ns) / 8
        };
        self.ema_work_ns.store(next_ema, Ordering::Relaxed);

        let headroom = self.current_headroom();
        let shift = if self.thermal_mode() {
            THERMAL_MODE_SHIFT
        } else {
            0.0
        };
        let t1_enter = T1_ENTER_HEADROOM - shift;
        let t1_exit = T1_EXIT_HEADROOM - shift;
        let t2_enter = T2_ENTER_HEADROOM - shift;
        let t2_exit = T2_EXIT_HEADROOM - shift;

        let cur = self.current_tier();
        let last_ts = self.last_transition_ns.load(Ordering::Acquire);
        // Every tier change, in either direction, waits out the dwell since the previous one.
        let dwell_elapsed =
            last_ts == NO_TRANSITION || now_monotonic_ns.saturating_sub(last_ts) >= MIN_DWELL_NS;

        let next = match cur {
            ThermalTier::Cool => {
                if !dwell_elapsed {
                    ThermalTier::Cool
                } else if headroom >= t2_enter {
                    ThermalTier::Throttled
                } else if headroom >= t1_enter {
                    ThermalTier::Warm
                } else {
                    ThermalTier::Cool
                }
            }
            ThermalTier::Warm => {
                if headroom >= t2_enter && dwell_elapsed {
                    ThermalTier::Throttled
                } else if headroom < t1_exit && dwell_elapsed {
                    ThermalTier::Cool
                } else {
                    ThermalTier::Warm
                }
            }
            ThermalTier::Throttled => {
                if headroom < t1_exit && dwell_elapsed {
                    ThermalTier::Cool
                } else if headroom < t2_exit && dwell_elapsed {
                    ThermalTier::Warm
                } else {
                    ThermalTier::Throttled
                }
            }
        };

        if next != cur {
            self.current_tier.store(next as u8, Ordering::Release);
            self.last_transition_ns
                .store(now_monotonic_ns, Ordering::Release);
        }

        let base_fps = self.base_target_fps.load(Ordering::Acquire);
        match next {
            ThermalTier::Cool => XeFramePacingTarget {
                target_fps: base_fps,
                max_worker_threads: 6,
                thermal_tier: 0,
                hud_downsample: 1,
                _pad: [0; 2],
            },
            ThermalTier::Warm => XeFramePacingTarget {
                target_fps: base_fps.min(24),
                max_worker_threads: 4,
                thermal_tier: 1,
                hud_downsample: 2,
                _pad: [0; 2],
            },
            ThermalTier::Throttled => XeFramePacingTarget {
                target_fps: base_fps.min(20),
                max_worker_threads: 2,
                thermal_tier: 2,
                hud_downsample: 4,
                _pad: [0; 2],
            },
        }
    }
}

/// Vulkan present mode constants matching `<vulkan/vulkan_core.h>`.
pub const VK_PRESENT_MODE_IMMEDIATE_KHR: u32 = 0;
pub const VK_PRESENT_MODE_FIFO_KHR: u32 = 2;

/// 120 Hz LTPO swapchain pacing contract for 2:1 integer cadence against 60 Hz NTSC frames.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwapchainPacingConfig {
    pub present_mode: u32,
    pub min_image_count: u32,
    pub preferred_refresh_hz: f32,
    pub kgsl_pwr_max_submission_interval: u32,
}

impl Default for SwapchainPacingConfig {
    fn default() -> Self {
        Self {
            present_mode: VK_PRESENT_MODE_FIFO_KHR,
            min_image_count: 3,
            preferred_refresh_hz: 120.0,
            kgsl_pwr_max_submission_interval: 1_000,
        }
    }
}

impl SwapchainPacingConfig {
    /// Validates that `VK_PRESENT_MODE_IMMEDIATE_KHR` is never selected and `min_image_count >= 3`.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.present_mode == VK_PRESENT_MODE_FIFO_KHR
            && self.present_mode != VK_PRESENT_MODE_IMMEDIATE_KHR
            && self.min_image_count >= 3
            && self.kgsl_pwr_max_submission_interval > 0
    }
}

/// Per-SoC empirical ADPF policy: `xendroid-mali` measured a -2 FPS regression under blind
/// ADPF hints on Mali/Dimensity, so ADPF must be gated by SoC/GPU vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdpfSocPolicy {
    pub adpf_enabled: bool,
    pub kgsl_pwr_max_enabled: bool,
}

impl AdpfSocPolicy {
    #[must_use]
    pub fn for_gpu_vendor(vendor_lower: &str) -> Self {
        if vendor_lower.contains("adreno") || vendor_lower.contains("qualcomm") {
            Self {
                adpf_enabled: true,
                kgsl_pwr_max_enabled: true,
            }
        } else {
            // Mali / Dimensity / unknown: disable ADPF by default until empirically validated.
            Self {
                adpf_enabled: false,
                kgsl_pwr_max_enabled: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_hysteresis_and_min_dwell_sweep() {
        let gov = AdpfGovernor::new(30, false);
        gov.update_thermal_headroom(0.50);
        let t0 = gov.step(16_000_000, 1_000_000_000);
        assert_eq!(t0.thermal_tier, 0);
        assert_eq!(t0.target_fps, 30);

        // Cross T1 enter (0.80) at t=5s
        gov.update_thermal_headroom(0.82);
        let t1 = gov.step(20_000_000, 5_000_000_000);
        assert_eq!(t1.thermal_tier, 1);
        assert_eq!(t1.target_fps, 24);
        assert_eq!(t1.hud_downsample, 2);

        // Drop below T1 exit (0.70) before 30 s dwell -> must STAY in T1
        gov.update_thermal_headroom(0.60);
        let t1_hold = gov.step(18_000_000, 20_000_000_000);
        assert_eq!(t1_hold.thermal_tier, 1);

        // After 30 s dwell (t=36s) -> steps down to Cool
        let t0_recover = gov.step(16_000_000, 36_000_000_000);
        assert_eq!(t0_recover.thermal_tier, 0);
        assert_eq!(t0_recover.target_fps, 30);

        // Cross T2 enter (0.95) once the dwell since the last change has passed
        gov.update_thermal_headroom(0.96);
        let held = gov.step(25_000_000, 40_000_000_000);
        assert_eq!(held.thermal_tier, 0);
        let t2 = gov.step(25_000_000, 66_000_000_000);
        assert_eq!(t2.thermal_tier, 2);
        assert_eq!(t2.target_fps, 20);
        assert_eq!(t2.max_worker_threads, 2);
    }

    #[test]
    fn thermal_mode_shifts_thresholds_mid_session() {
        let gov = AdpfGovernor::new(30, false);
        gov.update_thermal_headroom(0.72);
        assert_eq!(gov.step(16_000_000, 1_000_000_000).thermal_tier, 0);

        // Enable Thermal Mode mid-session: T1 enter shifts 0.80 -> 0.70.
        gov.set_thermal_mode(true);
        let t = gov.step(16_000_000, 2_000_000_000);
        assert_eq!(t.thermal_tier, 1);
        assert_eq!(t.target_fps, 24);
    }

    #[test]
    fn frame_rate_ladder_and_target_periods_match_120hz_divisors() {
        for fps in FPS_LADDER {
            assert_eq!(120 % fps, 0);
        }
        let periods: Vec<u64> = FPS_LADDER.iter().map(|&f| target_period_ns(f)).collect();
        assert_eq!(
            periods,
            [16_666_667, 25_000_000, 33_333_333, 41_666_667, 50_000_000]
        );
        for fps in FPS_LADDER {
            let gov = AdpfGovernor::new(30, false);
            gov.configure(fps, false);
            gov.update_thermal_headroom(0.0);
            assert_eq!(gov.step(1, 1).target_fps, fps);
        }
        let gov = AdpfGovernor::new(30, false);
        gov.configure(15, false);
        assert_eq!(gov.step(1, 1).target_fps, 30);
    }

    #[test]
    fn thermal_thresholds_match_w5() {
        assert!((T1_ENTER_HEADROOM - 0.80).abs() < f32::EPSILON);
        assert!((T1_EXIT_HEADROOM - 0.70).abs() < f32::EPSILON);
        assert_eq!(MIN_DWELL_NS, 30_000_000_000);
        assert!((T1_ENTER_HEADROOM - THERMAL_MODE_SHIFT - T1_EXIT_HEADROOM).abs() < f32::EPSILON);
    }

    #[test]
    fn tier_changes_are_never_closer_than_the_dwell() {
        // Sweep headroom up and down in 1 s steps; record the time of every tier change.
        let gov = AdpfGovernor::new(60, false);
        let mut changes = Vec::new();
        let mut prev = 0u8;
        for sec in 0..600u64 {
            #[allow(clippy::cast_precision_loss)]
            let phase = (sec % 120) as f32 / 120.0;
            let headroom = if phase < 0.5 {
                phase * 2.2
            } else {
                (1.0 - phase) * 2.2
            };
            gov.update_thermal_headroom(headroom);
            let tier = gov.step(16_000_000, sec * 1_000_000_000).thermal_tier;
            if tier != prev {
                changes.push(sec);
                prev = tier;
            }
        }
        assert!(changes.len() >= 4);
        for pair in changes.windows(2) {
            assert!(pair[1] - pair[0] >= 30, "changes at {pair:?}");
        }
    }

    #[test]
    fn swapchain_pacing_forbids_immediate_and_gates_adpf() {
        let cfg = SwapchainPacingConfig::default();
        assert!(cfg.is_valid());
        assert_eq!(cfg.present_mode, VK_PRESENT_MODE_FIFO_KHR);
        assert_eq!(cfg.min_image_count, 3);
        let qcom = AdpfSocPolicy::for_gpu_vendor("qualcomm adreno 830");
        assert!(qcom.kgsl_pwr_max_enabled);
        let mali = AdpfSocPolicy::for_gpu_vendor("arm immortalis-g925");
        assert!(!mali.adpf_enabled);
        assert!(!mali.kgsl_pwr_max_enabled);
    }
}
