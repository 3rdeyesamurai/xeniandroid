# ADR-0018: Frame Caps Only in Thermal Mode

- **Status:** Accepted (2026-12-28).
- **Date:** 2026-12-28
- **Inputs:** `docs/PRD.md` (FR-THM-1, FR-THM-3); [`wolfram-derivations.md`](../wolfram-derivations.md) W22; two play sessions of title `534507F2` on a Galaxy Z Fold 7, recorded from its log.
- **Amends:** [ADR-0015](0015-measured-thermal-thresholds-and-two-prime-cores.md) decision 4: the Warm and Throttled frame caps. The thresholds, the dwell and the Thermal Mode shift stay.

## Context

1. The owner reported that `534507F2` slows down a few seconds into its first level. The level ran at about 54 FPS until the skin temperature reached 42.6 C. The governor then entered Warm, set the frame limit to 30 and asked the display for 30 Hz. The title stayed at 30.0 FPS until it was closed.
2. A second session started on a warm phone and got the cap 3.5 s after its surface appeared.
3. The cap did not keep the phone below the system's 45 C clamp. With 30 FPS in force from the start of the second session the skin temperature reached 46.8 C, Android lowered its graphics clock limit from about 1050 to 342 MHz, and the title fell to 22 to 28 FPS with the graphics chip 99% busy.
4. W22 measured a 30 FPS cap as worth a median 0.22 C, in a different title and scene.

## Decision

1. With Thermal Mode off, every tier keeps the base target of 60 FPS. The tier, the HUD sampling rate and the worker count still follow the temperature.
2. With Thermal Mode on, Warm caps at 30 FPS and Throttled at 20 FPS. Sustained 30 raises that cap to 30.
3. The host applies the governor's target only when it is below the guest's 60 Hz refresh. A profile's own `framerate_limit` always stands.

## Consequences

- A warm phone does not halve a title's frame rate. This holds for every title.
- Android's own limits are the only frame-rate protection by default. They still slow a long session on a hot phone, and a title that renders more frames can reach them sooner.
- An owner who prefers an even 30 FPS and a cooler phone turns Thermal Mode on.

## Alternatives considered

- **A profile for `534507F2` only.** Rejected: the profile cannot raise the governor's cap, and every title has the same drop.
- **Higher thresholds.** Rejected: the drop comes later and is as large.
- **A 40 FPS Warm cap.** Rejected: guest frames follow a 60 Hz refresh, so 40 FPS alternates one and two refreshes.
