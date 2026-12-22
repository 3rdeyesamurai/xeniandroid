# Derived constants (Wolfram Language)

The constants below were derived with the Wolfram Language evaluator. W1 to W9 use documented or
assumed inputs and no device. W10 to W13 use samples taken on one Galaxy Z Fold 7 (`SM-F966U`) while
it ran one title in one scene. A value marked **est.** depends on an input that was assumed or taken
from a vendor table (memory bandwidth, GPU frame time, a thermal time constant, the counter
frequency, the cost of a system call, the current a core draws) and is not a measurement. Where a
result is applied, the table names the file that holds it; where it is not, it says why.

| # | Question | Result | Applied in |
|---|---|---|---|
| W1 | Convert a 19.2 MHz host counter (**est.**: the usual Snapdragon `CNTFRQ`) to the 50 MHz guest timebase without a division | `floor(c * 125 / 48) == (c * M) >> 62` with `M = 0xA6AAAAAAAAAAAAAB`, exact for every `c < 2^58` (475.7 years of ticks); first failure at `2^58 + 27` | Not applied. It belongs in the A64 backend as a numbered upstream patch and needs the counter frequency confirmed on the device. |
| W2 | Largest exact 16:9 viewport with integer width and height for each Fold posture | inner 2184x1968 -> 2176x1224 (17/10 of 1280x720), cover 2520x1080 -> 1920x1080 (3/2), tabletop top half 2184x984 -> 1744x981 (109/80) | `app/src/main/kotlin/com/xenia/fold7/fold/GameLayoutPlanner.kt` |
| W3 | Tile-bin count and render-pass break cost for a 12 MiB GMEM tiler (**est.**: tile alignment 96x32, maximum tile 1024x1024, 8 to 20 GB/s resolve bandwidth) | At scale 1 a 1280x720 pass stays at 2 bins up to 2x MSAA; scale 2 triples the bins and quadruples the store-and-reload traffic of a pass break (14.06 MiB -> 56.25 MiB) | `draw_resolution_scale_x/y = 1` in `app/src/main/assets/profiles/xenia-canary.config.toml` |
| W4 | Effective value of `vulkan_mid_frame_submission_draws` | The check runs only when the draw count is a multiple of 16, so the threshold in force is `16 * ceil(T / 16)`; a multiple of 16 says what it does. 1312 = 16 x 82 | `vulkan_mid_frame_submission_draws = 1312` in the base profile and every per-title preset |
| W5 | Does the thermal ladder oscillate? First-order headroom model (**est.**: time constant 45 to 180 s) with enter 0.80, exit 0.70 and a 30 s dwell | A full tier cycle never takes less than 60 s (the dwell floor); 66 to 161 s at a 90 s time constant. `0.80f - 0.10f == 0.70` holds in `f32`, so Thermal Mode's shifted thresholds keep the same gap | `emulator-core/src/main/rust/crates/adpf_governor/src/lib.rs` |
| W6 | Ring capacity for a 256-frame producer and a B-frame consumer | Worst-case fill swing is `256 + B - gcd(256, B)` frames for any phase; capacity is the number of queued 256-frame blocks | `host/host_audio.cc`: `(queued frames + 2) * 256` |
| W6b | Clip-free normalisation for a 5.1 to stereo downmix | `sqrt(2) - 1 = 0.41421356` | Not applied. The downmix uses the core's own coefficients (0.7071 centre and surrounds, 0.5 LFE) with a clamp, so it sounds as the core does elsewhere. |
| W7 | Size cap for the pipeline cache | `min(user, 4096 MiB, max(0, free + cache - 2048 MiB))`: the cache's own size counts as reclaimable space | Not applied. The pipeline cache store is not connected to the core. |
| W8 | Frame rates a 120 Hz panel shows without judder | The divisors of 120 from 60 down: 60, 40, 30, 24, 20. Of these, 24 and 40 are not divisors of 60 | `FPS_LADDER` and `target_period_ns` in `adpf_governor`; the display-rate vote in `host/host_ui.cc` |
| W9 | Where a stick first responds when the native deadzone and a title's own XInput deadzone stack | `native + game * (1 - native)`. With the XInput left-stick value 7849/32767: native 0.15 -> 0.354, native 0.06 -> 0.285 | `DeadzoneConfig` defaults (0.06) in `app/src/main/kotlin/com/xenia/fold7/input/ControllerMapping.kt` |
| W10 | How much work each emulator thread asks for, in units where a fast core at its top clock is 1024 (the phone reports 765 for cores 0 to 5 and 1024 for cores 6 and 7; each group shares one clock) | 30 s sample at 30 FPS: the busiest guest processor thread 553 (72% of a slower core at its top clock); five other guest processor threads 45 to 163; the graphics command thread 21 in its own code plus 436 in the kernel; the log writer 18, all of it in the kernel | The inputs of W11 to W13 |
| W11 | Which threads should have the fast cores, when a cluster's clock is the lowest step that serves its busiest core and each step is priced with the phone's power profile (**est.**: the vendor table from `dumpsys batterystats --power-profile`) | The graphics command thread is in no cheapest fast-core set: for 21 to 135 units of work it is 10 to 63 mA cheaper on the slower cores. At 80% target utilisation only the busiest guest thread belongs on the fast cores (539 to 567 mA); at 90% and 100% that placement and everything on the slower cores are within 5%. For the sampled state the model gives 502 mA as sampled (the graphics thread and its kernel time on a fast core) and 316 mA if all of that kernel time were waiting that can be removed and the rest ran on the slower cores. The second figure bounds the saving and does not predict it: in the scene where the wait loop was counted, the kernel time is driver work (`m4-verification.md`) | The service bin in `emulator-core/src/main/rust/crates/xenia-android-runtime/src/thread_bins.rs`; guest processor threads keep every core |
| W12 | How long an idle thread should spin before it blocks (the ski-rental bound: spin for the cost of one block and wake) | A block and wake costs about 12.5 us (**est.**: three system calls at 2.16 us, the log writer's sampled kernel time divided by its call rate, and two context switches at 3 us). At about 60 ns a loop (**est.**) that is 208 loops; 200 is used | `spin_loops` in patch P17 (`third_party/patches/xenia/README.md`) |
| W13 | When a bound service thread is released to every core, and when it is bound again | Over 2.3 s windows of a 210 s sample the busiest guest thread is never below 774 per mille of its core (standard deviation 25) and the other guest threads never above 363 (standard deviation 8). Release at 774 less two deviations: 720. A calm load is at most 363 plus three deviations: 387. A load that reads 720 on a slower core reads as little as 538 on a fast core (765/1024 at equal top clocks), so a released thread is bound again at the midpoint of 538 and 387: 460, which is 3.1 deviations from the first and 9 from the second | `RELEASE_BUSY_PERMILLE` and `REBIND_BUSY_PERMILLE` in `thread_bins.rs` |

## What these do and do not show

- W2, W4, W6, W8 and W9 are exact arithmetic on documented inputs.
- W3 and W5 are models. Their inputs are assumptions about hardware that was not measured, so they
  justify a default and nothing more. The stock Adreno driver's binning layout is not public; W3
  models a Turnip-style tiler.
- W10 to W13 are fits to one title in one scene on one phone. They justify the defaults in
  `thread_bins.rs` and patch P17 and say nothing about another title. W11's currents come from the
  vendor's power table, not from a meter.
- None of them is a framerate measurement. `docs/architecture/m4-verification.md` lists what was run,
  including what the thread bins and the wait changes did on the phone.
