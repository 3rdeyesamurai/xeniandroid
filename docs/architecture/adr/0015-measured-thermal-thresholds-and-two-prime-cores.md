# ADR-0015: Measured Thermal Thresholds and Two Prime Cores for Guest Threads

- **Status:** Accepted (2026-12-27). The thresholds come from phone measurements; the thread placement was checked on a Fold 7 in one title (see Verification). Effects on heat and frame rate are not measured.
- **Date:** 2026-12-27
- **Inputs:** `docs/PRD.md` (FR-THM-3, FR-THM-4); [`m4-verification.md`](../m4-verification.md) sections 8.2, 8.5 and 8.7; [`wolfram-derivations.md`](../wolfram-derivations.md) W10 to W13, W21 and W22.
- **Amends:** [ADR-0014](0014-turnip-thermal-governance-and-surgical-thread-bins.md): the preferred-guest rule, the compiler release and the release of bins in the Warm and Throttled tiers. Its decision that one governor serves Turnip and the stock driver stays.

## Context

1. The owner wants the heavy game threads on the two prime cores only, and audio, shader and other light work on the six slower cores.
2. ADR-0014 pins one guest thread. A title with two heavy guest threads keeps the second on a slower core.
3. ADR-0014 lets shader compilers onto every core during a compile stall and lets guests leave the prime cores when hot. Both put other work on the prime cores at the moment the game threads need them.
4. Warm entered at 39.0 C. A title's boot peaks at 40.5 to 41.0 C and a running title does not cool below the 36.0 C exit, so one title ran at 24 FPS for its whole session.

## Decision

1. **Guests on `fast`.** The busiest `Guest CPU*` thread is pinned to `fast`. A further guest thread joins it when it fills 720 per mille of its core and leaves at 460 (the W13 pair), up to one guest per fast core. Every other guest thread is on `slow`.
2. **Compilers and services on `slow`.** Shader and pipeline compilers never get the fast cores. Audio, graphics command, frame limiter, scheduler, I/O, kernel dispatch and log threads are on `slow`; a service thread that fills its core is still released to `all` by the 720/460 rule, because a starved graphics command thread stalls the title.
3. **Bins hold in every thermal tier.** At each clock-cap pair recorded on the phone a fast core delivers 1.07 to 1.19 times a slower one (W21).
4. **Thresholds.** Warm enters at headroom 0.92 and leaves below 0.90; Throttled enters at 0.97 and leaves below 0.95 (42.6, 42.0, 44.1 and 43.5 C on the Fold 7). Warm caps at 30 FPS and Throttled at 20 FPS. The 30 s dwell, the 0.10 Thermal Mode shift and the Sustained 30 floor stay.
5. **Every driver.** The governor and the bins never read `driver_name`, so Mesa Turnip and the stock driver get the same treatment.

## Consequences

- "Exclusive" holds for the emulator's own named threads. Android can still schedule system processes on the prime cores, and an app cannot prevent that.
- A blocking shader compile can take up to about 1.34 times as long (1024/765) as on a prime core.
- A session below 42.6 C runs at the title's own rate. The ladder gives up at most about 0.3 C of cooling against the earlier thresholds.
- The thresholds are in headroom units. Another phone model needs its own runs.

## Alternatives considered

- **Pin every guest thread to the prime cores.** Rejected: six threads on two cores wait for each other, and W16 puts the load at 2.23 times the capacity at the recorded throttled clock.
- **Release guests to every core when hot.** Rejected: at every recorded clock cap the fast core is still the faster one.
- **Keep the 24 FPS Warm cap.** Rejected: against 30 FPS it buys 0.08 C in the measured scene.

## Verification

- `thread_bins` unit tests cover the election, the masks and the failed-affinity fallback. `adpf_governor` unit tests pin the constants and place the measured temperatures in their tiers.
- On a device: `Cpus_allowed_list` of the `Guest CPU*`, compiler and audio threads while a title runs, and the tier in the HUD.
- 2026-12-27, Fold 7, device driver, title `4156084E` at its sign-in screen: the busiest guest thread was allowed on cores 6-7 only; every other `Guest CPU*`, compiler, audio, graphics and log thread on 0-5. The title held 30 FPS and the governor showed Warm with a 30 FPS target at headroom 0.99, before the 30 s dwell allowed Throttled. A second heavy guest thread did not occur.
