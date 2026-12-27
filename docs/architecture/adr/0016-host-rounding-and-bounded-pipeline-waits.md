# ADR-0016: Host Rounding and Bounded Pipeline Waits for Every Title

- **Status:** Accepted (2026-12-27)
- **Date:** 2026-12-27
- **Inputs:** patches P24, P26 and P27 in [`third_party/patches/xenia/README.md`](../../../third_party/patches/xenia/README.md); runs of `4156084E` on a Galaxy Z Fold 7 with the device's own driver (Adreno 830, 0800.64.8).

## Context

1. The phone lowers its graphics clock when hot, so a title runs cooler and faster only if each frame needs less graphics work. In the opening level of `4156084E` most of that work is vertex shading.
2. The Xenos rounds sums and products toward zero. The Adreno 830 has no such mode, so upstream's default imitates it in vertex shaders with 15 to 25 extra instructions each.
3. On the first frame of a new scene every render target counts as not drawn recently, so upstream waits for all of the scene's pipelines, about 100 of them at 0.4 to 2 s each.
4. The owner asked for both to be fixed in every title, not one at a time.

## Decision

1. The base profile sets `alu_round_toward_zero = false`, `spirv_native_estimates = true` and `occlusion_query = "fast"`.
2. A frame waits at most `async_shader_max_wait_ms` (500) for such pipelines. Draws still without one are skipped until it is ready. Small render targets and memory exports wait without a limit.
3. The base profile carries `defaults_date`. Without it Xenia takes the file for one older than every change of a default and turns `occlusion_query = "fast"` back into `strict`.
4. A title that needs the console's behaviour gets it from its own profile.

## Consequences

- Upstream names several Volition Engine titles whose geometry breaks without the rounding. None is in the shipped profiles and none was tested; such a title needs `alu_round_toward_zero = true`.
- Objects can appear late in a new scene, and a one-off render to a texture can stay incomplete.

## Alternatives considered

- **Compiling the awaited pipelines first, without a limit:** the freeze stayed at 13.4 s in one run, as nearly all queued pipelines are awaited.
- **`submit_on_primary_buffer_end = false`:** no less graphics work.
- **A frame cap:** `4156084E` already runs at 30 FPS by design.

## Verification

Alternating runs with `store_shaders = false`, so each is a first visit. One more run was discarded because the USB connection dropped before the level.

| Opening level of `4156084E` | Rounding emulated and no wait limit, 6 runs | This decision, 5 runs |
|---|---|---|
| Longest frozen frame, median (range) | 11.6 s (10.7-12.3) | 0.81 s (0.77-0.82) |
| Graphics work per frame relative to a fixed-size copy, median (range) | 190 (183-195) | 165 (159-168) |
| Frame rate, median (range) | 14.1 FPS (12.0-18.8) | 14.3 FPS (12.2-21.9) |

The frame rates show no measurable difference: the phone was at 45 C and lowering its clock. Temperature was not compared. Screenshots of both sides look the same where the app's panels do not cover them.

At the title screen of `415607DE` nothing changed measurably: 18.2-21.6 FPS in 2 launches against 19.5-23.0 in 4 of the earlier build, with the graphics chip 99% busy in all of them. That title was not played past the screen, and no other title was run.
