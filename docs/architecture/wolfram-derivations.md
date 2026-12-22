# Derived constants (Wolfram Language)

The constants below were derived with the Wolfram Language evaluator on the build host, not on a
Galaxy Z Fold 7. A value marked **est.** depends on an input that was assumed (memory bandwidth, GPU
frame time, a thermal time constant, the counter frequency) and is not a measurement. Where a result
is applied, the table names the file that holds it; where it is not, it says why.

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

## What these do and do not show

- W2, W4, W6, W8 and W9 are exact arithmetic on documented inputs.
- W3 and W5 are models. Their inputs are assumptions about hardware that was not measured, so they
  justify a default and nothing more. The stock Adreno driver's binning layout is not public; W3
  models a Turnip-style tiler.
- None of them is a framerate measurement. `docs/architecture/m4-verification.md` lists what was run.
