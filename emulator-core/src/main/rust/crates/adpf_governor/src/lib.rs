#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

/// Default hysteresis thresholds (`FR-THM-4`), as thermal headroom. On the Fold 7 headroom is
/// `(skin temperature - 15 C) / 30`, so these are 42.6, 42.0, 44.1 and 43.5 C; the system's own
/// "severe" clamp is at 1.00 (45 C). A frame-rate cap moves the skin temperature by a few tenths
/// of a degree, so each tier starts only where that much can keep the phone below the clamp
/// (`docs/architecture/wolfram-derivations.md`, W14).
pub const T1_ENTER_HEADROOM: f32 = 0.92;
pub const T1_EXIT_HEADROOM: f32 = 0.90;
pub const T2_ENTER_HEADROOM: f32 = 0.97;
pub const T2_EXIT_HEADROOM: f32 = 0.95;
/// Frame-rate caps of the Warm and Throttled tiers, applied only in Thermal Mode: a 30 FPS cap
/// cools the Fold 7 by a median 0.22 C (W22), too little to pay for by default (ADR-0018).
pub const WARM_FPS: u32 = 30;
pub const THROTTLED_FPS: u32 = 20;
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
    /// Sustained 30: lowest target `step` may return; 0 is off (ADR-0013 decision 5.3).
    fps_floor: AtomicU32,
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
            fps_floor: AtomicU32::new(0),
        }
    }

    /// Sets the lowest frame cap `step` may return: `0` (off) or a rung of `FPS_LADDER`.
    /// Returns false and changes nothing for any other value. `configure` keeps the floor.
    pub fn set_fps_floor(&self, fps_floor: u32) -> bool {
        if fps_floor != 0 && !FPS_LADDER.contains(&fps_floor) {
            return false;
        }
        self.fps_floor.store(fps_floor, Ordering::Release);
        true
    }

    #[must_use]
    pub fn fps_floor(&self) -> u32 {
        self.fps_floor.load(Ordering::Acquire)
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
        let thermal_mode = self.thermal_mode();
        let shift = if thermal_mode {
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
        // The floor raises only the cap; the tier, the HUD downsample and the worker count
        // still report the real thermal state.
        let floor_fps = self.fps_floor().min(base_fps);
        let capped = |fps: u32| {
            if thermal_mode {
                base_fps.min(fps)
            } else {
                base_fps
            }
        };
        let mut target = match next {
            ThermalTier::Cool => XeFramePacingTarget {
                target_fps: base_fps,
                max_worker_threads: 6,
                thermal_tier: 0,
                hud_downsample: 1,
                _pad: [0; 2],
            },
            ThermalTier::Warm => XeFramePacingTarget {
                target_fps: capped(WARM_FPS),
                max_worker_threads: 4,
                thermal_tier: 1,
                hud_downsample: 2,
                _pad: [0; 2],
            },
            ThermalTier::Throttled => XeFramePacingTarget {
                target_fps: capped(THROTTLED_FPS),
                max_worker_threads: 2,
                thermal_tier: 2,
                hud_downsample: 4,
                _pad: [0; 2],
            },
        };
        target.target_fps = target.target_fps.max(floor_fps);
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_hysteresis_and_min_dwell_sweep() {
        let gov = AdpfGovernor::new(60, false);
        gov.update_thermal_headroom(0.50);
        let t0 = gov.step(16_000_000, 1_000_000_000);
        assert_eq!(t0.thermal_tier, 0);
        assert_eq!(t0.target_fps, 60);

        // Cross T1 enter (0.92) at t=5s
        gov.update_thermal_headroom(0.93);
        let t1 = gov.step(20_000_000, 5_000_000_000);
        assert_eq!(t1.thermal_tier, 1);
        assert_eq!(t1.target_fps, 60);
        assert_eq!(t1.hud_downsample, 2);

        // Drop below T1 exit (0.90) before 30 s dwell -> must STAY in T1
        gov.update_thermal_headroom(0.60);
        let t1_hold = gov.step(18_000_000, 20_000_000_000);
        assert_eq!(t1_hold.thermal_tier, 1);

        // After 30 s dwell (t=36s) -> steps down to Cool
        let t0_recover = gov.step(16_000_000, 36_000_000_000);
        assert_eq!(t0_recover.thermal_tier, 0);
        assert_eq!(t0_recover.target_fps, 60);

        // Cross T2 enter (0.97) once the dwell since the last change has passed
        gov.update_thermal_headroom(0.98);
        let held = gov.step(25_000_000, 40_000_000_000);
        assert_eq!(held.thermal_tier, 0);
        let t2 = gov.step(25_000_000, 66_000_000_000);
        assert_eq!(t2.thermal_tier, 2);
        assert_eq!(t2.target_fps, 60);
        assert_eq!(t2.max_worker_threads, 2);
    }

    #[test]
    fn thermal_mode_shifts_thresholds_mid_session() {
        let gov = AdpfGovernor::new(60, false);
        gov.update_thermal_headroom(0.84);
        assert_eq!(gov.step(16_000_000, 1_000_000_000).thermal_tier, 0);

        // Enable Thermal Mode mid-session: T1 enter shifts 0.92 -> 0.82.
        gov.set_thermal_mode(true);
        let t = gov.step(16_000_000, 2_000_000_000);
        assert_eq!(t.thermal_tier, 1);
        assert_eq!(t.target_fps, 30);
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
    fn thermal_thresholds_match_w14() {
        assert!((T1_ENTER_HEADROOM - 0.92).abs() < f32::EPSILON);
        assert!((T1_EXIT_HEADROOM - 0.90).abs() < f32::EPSILON);
        assert!((T2_ENTER_HEADROOM - 0.97).abs() < f32::EPSILON);
        assert!((T2_EXIT_HEADROOM - 0.95).abs() < f32::EPSILON);
        assert_eq!(MIN_DWELL_NS, 30_000_000_000);
        assert_eq!((WARM_FPS, THROTTLED_FPS), (30, 20));
    }

    #[test]
    fn the_measured_sessions_land_in_the_intended_tiers() {
        // Skin temperatures measured on the Fold 7, as headroom `(C - 15) / 30`.
        let headroom = |celsius: f32| (celsius - 15.0) / 30.0;
        let settle = |celsius: f32| {
            let gov = AdpfGovernor::new(60, false);
            gov.update_thermal_headroom(headroom(celsius));
            gov.step(16_000_000, 1_000_000_000)
        };
        // The boot peak of a cool start (40.98 C) and the band a single session settles in
        // (38.4 to 40.9 C) stay at the title's own rate.
        for celsius in [38.4, 40.9, 40.98] {
            assert_eq!(settle(celsius).thermal_tier, 0, "{celsius} C");
        }
        // A hot phone reports its tier and keeps the title's own rate.
        for (celsius, tier) in [(42.9, 1), (44.2, 2)] {
            let t = settle(celsius);
            assert_eq!((t.thermal_tier, t.target_fps), (tier, 60), "{celsius} C");
        }
        // Warm holds between its exit and its entry: 42.3 C does not flap.
        let gov = AdpfGovernor::new(60, false);
        gov.update_thermal_headroom(headroom(42.9));
        assert_eq!(gov.step(16_000_000, 0).thermal_tier, 1);
        gov.update_thermal_headroom(headroom(42.3));
        assert_eq!(gov.step(16_000_000, 60_000_000_000).thermal_tier, 1);
        gov.update_thermal_headroom(headroom(41.8));
        assert_eq!(gov.step(16_000_000, 61_000_000_000).thermal_tier, 0);
    }

    /// Target of a fresh Thermal Mode governor driven straight into the tier `headroom` selects.
    fn target_in_tier(base: u32, floor: u32, headroom: f32) -> XeFramePacingTarget {
        let gov = AdpfGovernor::new(base, true);
        gov.configure(base, true);
        assert!(gov.set_fps_floor(floor));
        gov.update_thermal_headroom(headroom);
        gov.step(16_000_000, 1_000_000_000)
    }

    #[test]
    fn fps_floor_table_for_every_tier_and_base() {
        // (base, floor, cool, warm, throttled)
        let table = [
            (60, 0, 60, 30, 20),
            (60, 30, 60, 30, 30),
            (30, 0, 30, 30, 20),
            (30, 30, 30, 30, 30),
            // The floor never lifts the cap above the base target.
            (24, 30, 24, 24, 24),
        ];
        for (base, floor, cool, warm, throttled) in table {
            for (headroom, tier, want, downsample, workers) in [
                (0.0, 0u8, cool, 1u8, 6u32),
                (0.83, 1, warm, 2, 4),
                (0.88, 2, throttled, 4, 2),
            ] {
                let t = target_in_tier(base, floor, headroom);
                assert_eq!(t.target_fps, want, "base {base} floor {floor} tier {tier}");
                assert_eq!(t.thermal_tier, tier, "tier stays honest");
                assert_eq!(t.hud_downsample, downsample);
                assert_eq!(t.max_worker_threads, workers);
            }
        }
    }

    #[test]
    fn invalid_fps_floor_is_refused_and_changes_nothing() {
        let gov = AdpfGovernor::new(60, false);
        assert!(gov.set_fps_floor(30));
        for bad in [1, 15, 25, 29, 31, 59, 61, 120, u32::MAX] {
            assert!(!gov.set_fps_floor(bad), "{bad}");
            assert_eq!(gov.fps_floor(), 30);
        }
        for good in [0, 20, 24, 30, 40, 60] {
            assert!(gov.set_fps_floor(good));
            assert_eq!(gov.fps_floor(), good);
        }
    }

    #[test]
    fn configure_keeps_the_fps_floor() {
        let gov = AdpfGovernor::new(60, false);
        assert!(gov.set_fps_floor(30));
        gov.configure(60, true);
        assert_eq!(gov.fps_floor(), 30);
        gov.update_thermal_headroom(1.5);
        let t = gov.step(16_000_000, 1_000_000_000);
        assert_eq!((t.thermal_tier, t.target_fps), (2, 30));
    }

    #[test]
    fn fps_floor_changes_race_with_steps_without_tearing() {
        let gov = std::sync::Arc::new(AdpfGovernor::new(60, true));
        gov.update_thermal_headroom(0.96);
        let writer = {
            let gov = std::sync::Arc::clone(&gov);
            std::thread::spawn(move || {
                for i in 0..50u32 {
                    assert!(gov.set_fps_floor(if i % 2 == 0 { 30 } else { 0 }));
                }
            })
        };
        for i in 0..50u64 {
            let fps = gov.step(16_000_000, i * 1_000_000_000).target_fps;
            assert!(fps == 20 || fps == 30, "{fps}");
        }
        writer.join().expect("writer");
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
}
