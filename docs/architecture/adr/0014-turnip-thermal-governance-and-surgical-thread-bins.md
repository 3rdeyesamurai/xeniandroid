# ADR-0014: Turnip Thermal Governance & Surgical Thread Bins

- **Status:** Accepted (Principal Systems Architect, 2026-12-26). Binding for Phase 2 on `fable/m5-perf-60fps`. Nothing in this ADR is verified on a Galaxy Z Fold 7.
- **Date:** 2026-12-26
- **Amended by:** [ADR-0015](0015-measured-thermal-thresholds-and-two-prime-cores.md): up to one heavy guest per fast core, compilers always on the slower cores, bins that hold in every tier, and new thermal thresholds. Where the two differ, ADR-0015 applies.
- **Inputs:** PRD v0.1 (2026-12-26) decisions D-1 to D-7; [ADR-0013](0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md) (Turnip load, Sustained 30, driver-agnostic thermal honesty); [`thread_bins.rs`](../../../emulator-core/src/main/rust/crates/xenia-android-runtime/src/thread_bins.rs); [`adpf_governor`](../../../emulator-core/src/main/rust/crates/adpf_governor/src/lib.rs); [`m4-verification.md`](../m4-verification.md) sections 8.2 to 8.6; [`wolfram-derivations.md`](../wolfram-derivations.md) W10 to W13 and the new W14 to W20 models.
- **Amends:** the thread-bin paragraph of [`contracts/ffi/gpu-thermal-and-telemetry.md`](../contracts/ffi/gpu-thermal-and-telemetry.md). W11's sentence "guest processor threads keep every core" is superseded by decision 3 below.
- **Contract:** [`contracts/ffi/gpu-thermal-and-telemetry.md`](../contracts/ffi/gpu-thermal-and-telemetry.md) section 3.

## Owner goal and honest scope

The owner asked to wire the Mesa Turnip driver to thermal governance and to pin the heavy main game threads to the two prime Oryon cores, with lighter work on the slower cores, so spin-wait heat does not build up.

This ADR delivers:

1. **One thermal policy for Turnip and the stock driver.** The same `adpf_governor` and the same thread bins run for both. `driver_name` stays observability.
2. **A surgical pin of the single busiest `Guest CPU*` thread** onto the highest-capacity cores while the governor is Cool, with an escape to every core. Other guest threads, audio, and `GPU Commands` stay off that exclusive pin.
3. **A spinner inventory**, with a numbered patch only for a remaining P17/P18-class loop.

What this ADR does not and will not do:

- **Android's thermal limits stay in force.** No clock unlock, no KGSL turbo, no `adrenotools_set_turbo`, no sysfs write, no root. The app cannot make a core run at the named 4.47 GHz figure; that number is an owner input, not a repo measurement.
- **No claimed FPS or temperature gain.** On the one recorded phone and scene the existing service bins made no measurable difference, because the kernel already placed those threads that way ([`m4-verification.md`](../m4-verification.md) 8.3). Whether the surgical guest pin changes FPS or heat is **unverified on device**.
- **The HUD, P21/P22 telemetry, Sustained 30, and `max_worker_threads` are out of scope.** Phase 2 must not rewrite those uncommitted M5 files.

## Context

1. **Thread bins already exist.** `xe_rt_apply_thread_bins` (called from the host's 500 ms tick) binds the service names to the slow mask. Guest CPU, compilers, and the log writer are unrestricted. Masks are computed from `cpu_capacity`: all `0xFF`, slow `0x3F` on the recorded Fold 7 capacities `[765 x6, 1024 x2]`. The fast mask `0xC0` is not computed today. The kill switch is `debug.xf7.thread_bins=0`. The contract currently says guest threads are not touched.
2. **The governor does not know the driver and does not set affinity.** `adpf_governor` is `#![forbid(unsafe_code)]`. It reports Cool / Warm / Throttled from headroom. Turnip session `driver_name` is telemetry only.
3. **W11 already priced the graphics command thread off the prime cores.** For 21 to 135 units of work it is 10 to 63 mA cheaper on the slower cores (vendor table, **est.**). At 80% target utilisation only the busiest guest thread belongs on the fast cores.
4. **The recorded scene is already at 973 permille on the busiest guest** ([`m4-verification.md`](../m4-verification.md) 8.2). Reusing W13's 720 release line as a Cool cannot-fit trigger would overflow immediately (W18).
5. **Hard exclusive pin of every guest thread onto the primes fails under a recorded clock cap.** If the prime clocks were 1017/4470 of the named 4.47 GHz top, prime-mask capacity is about 466 and all-guest exclusive utilisation is about 2.23 (W16). Overflow is required.
6. **P17 and P18 already park the GPU stall loop and the log writer.** Remaining GPU kernel time in the recorded opening scene is driver work (8.4). The wait architecture is not rewritten.
7. **Uncommitted M5 overlap.** `host.cc`, runtime `lib.rs`, the GPU-thermal contract HUD fields, `xenia_android_ffi.h`, `telemetry_ring`, ADR-0013, P21 and P22 are dirty. `thread_bins.rs` and `adpf_governor` are clean.

## Decision

### 1. Stack (reuse; no new crate)

| Piece | Role |
|---|---|
| `xenia-android-runtime` / `thread_bins.rs` | Owns masks, bin classification, `sched_setaffinity`, kill switch. Computes the fast mask from capacities. Reads the governor tier. |
| `adpf_governor` | Unchanged policy for FPS and thermal tier. Stays `forbid(unsafe)`. Does not branch on driver. Does not set affinity. |
| Host `Tick` | Remains the scanner caller: `xe_rt_apply_thread_bins()` every 500 ms. No new tick argument. |
| Turnip / `turnip_loader` | Unchanged. Load path and `driver_name` stay as ADR-0013. Thermal policy does not read them. |

`xe_rt_apply_thread_bins(void)` keeps its signature. A new FFI is not required: the runtime already holds `GLOBAL_ADPF`. Bins read `GLOBAL_ADPF.current_tier()` and `GLOBAL_ADPF.is_degraded()` on each scan. `adpf_governor` gains no `unsafe` and no driver field. There is no per-frame FFI (`NG-10`).

If `lib.rs` must expose a crate-private accessor so `thread_bins` can read the tier, that change is additive and must not clobber the uncommitted telemetry in `lib.rs`.

### 2. Driver-agnostic thermal governance (D-1)

Turnip and the stock driver share this governor and these bins. `adpf_governor` does not import `turnip_loader` and does not read `driver_name`. No clock, KGSL, or turbo bypass is added for either driver.

### 3. Bin classes and masks (D-2, D-3, D-4, FR-PIN-1)

Masks are derived from `/sys/devices/system/cpu/cpuN/cpu_capacity` (and online cores). Implementation must not hardcode core indices 6 and 7, mask `0xC0`, or 4.47 GHz.

| Mask | Definition |
|---|---|
| `all` | Every online core that reported a capacity (recorded Fold 7: `0xFF`) |
| `slow` | Online cores whose capacity is below the largest and at least half of it, or every core below the largest when none is (recorded: `0x3F`; Exynos 2500: `0x1FC`) |
| `fast` | Online cores whose capacity equals the largest (recorded: `0xC0`) |

When every core has the same capacity, or `fast` or `slow` is empty after intersecting with the online set, bins do nothing (every touched thread keeps `all`).

| Class | Match (`comm` prefix, 15-byte kernel name) | Cool mask | Notes |
|---|---|---|---|
| **Service** | `GPU Commands`, `GPU Frame limit`, `Audio Worker`, `Audio Media Pla`, `Guest Scheduler`, `Guest I/O`, `Kernel Dispatch` | `slow` | Unchanged W13 release at 720 / rebind at 460. `GPU Commands` stays on slow cores (W11). Audio stays on slow cores. |
| **Compiler** | `Vulkan Pipeline`, `Shader Translat`, `Precompile` | `slow` by default | Release to `all` on compile-wait pressure or W13 busy-share. Do not cut compiler thread count. `max_worker_threads` stays unwired. |
| **Preferred guest** | The single busiest thread whose name starts with `Guest CPU` | `fast` | Preferred, not a hard exclusive cage: overflow to `all` (decision 4). |
| **Other guest** | Other `Guest CPU*` | `slow` | Off the exclusive prime pin (D-2). Light work (W19). |
| **Unrestricted** | Log writer, host UI, render, AAudio, and every other name | unchanged | Inherit-repair still restores `all` when a non-binned thread carries a bin mask, except a thread that currently holds `fast` or `slow` because it is in a bin. |

Busiest `Guest CPU*` is the matching thread with the highest busy share over the last usable scan window. Ties take the lowest tid. A thread seen for the first time has no window and is not preferred until the next scan.

**Preferred is not "exclusive with no escape".** `sched_setaffinity` to `fast` is a preference. Decision 4 always provides `all`.

### 4. Preferred-guest state machine (AC-PIN-1.1, AC-PIN-2.1)

```text
                    kill switch / same-capacity / empty fast∩online
                    ---------------------------------------------> all (every touched thread)

 Cool + usable fast mask + affinity ok
                    preferred Guest CPU*  -->  fast
                    other Guest CPU*      -->  slow
                    service / compiler    -->  as class rules

 Warm or Throttled or degraded AThermal
                    preferred Guest CPU*  -->  all
                    other Guest CPU*      -->  all
                    compilers             -->  all
                    service               -->  slow, still with W13 720/460

 sched_setaffinity fails for a thread
                    that thread           -->  all

 Compile-wait (reuse P21 shader-stall delta, already on the Tick after xe_rt_on_frame_presented)
                    any shader_compile_stalls delta > 0 on the last frame report
                    compilers             -->  all until a later report has delta 0
                    (no new numeric constant)
```

**Cool overflow triggers for the preferred guest (W18):** Warm, Throttled, governor degraded, affinity failure, empty `fast ∩ online`, kill switch. **Not** the W13 720 line: the recorded busiest guest is 973 permille, so 720 would overflow in that scene immediately.

**Cannot-fit while Cool:** not added. Deriving a line above 973 with hysteresis would need a new sample; AC-PIN-3.2 forbids locking a new constant without a Wolfram row, and this ADR does not invent one.

**Governor dwell.** Bins follow `thermal_tier` as the governor already dwells (30 s, W5). Bins add no second dwell.

**Degraded.** If `AThermal` is missing, Cool cannot be trusted; treat as overflow (`all` for preferred guest, other guests, and compilers).

### 5. Compile-wait release without a new constant (D-4)

P21 already exposes `shader_compile_stalls` on the host Tick. The runtime already sees that report in `xe_rt_on_frame_presented`. Thread bins treat a non-zero stall delta as compile-wait pressure and release compiler threads to `all`. They rebind to `slow` on a later Cool scan after a frame report with delta 0. Busy-share release reuses W13 720 / 460. Compiler thread count is not reduced.

If the P21 fields are not yet in the tree the implementer builds, fall back to busy-share only and record that compile-wait release is pending P21. Do not invent a stall threshold.

### 6. Spin-wait inventory (D-5)

Phase 2 inventories remaining spin / yield / `MaybeYield` loops on the patched upstream tree. Fix only a P17/P18-class idle loop, with the next free patch number (P23 if P21 and P22 stay). Do not rewrite wait architecture. Do not change P17's 200-spin park (W12, confirmed W20: ~12 µs vs ~12.5 µs block/wake, **est.**). Held-signal and strict-occlusion paths in P17 still yield; they are in scope for the inventory, not for a wait-architecture rewrite.

Known already-fixed: P17 GPU stall park, P18 log writer block.

The upstream tree is fetched at build time and is not in this repository, so this ADR does not claim a complete remaining-spinner list. A missing tree is not a reason to skip the inventory in Phase 2.

### 7. Kill switch and observation (D-6)

`debug.xf7.thread_bins=0` still releases every bound thread within one scan. Observe with `Cpus_allowed_list`. Do not rewrite the uncommitted HUD parser. No new UI control.

### 8. Locked constants

| Constant | Value | Source |
|---|---|---|
| Service release / rebind | 720 / 460 permille | W13 |
| Scan cadence | every 4th 500 ms tick | existing `CALLS_PER_SCAN` |
| Recorded capacities | 765 x6, 1024 x2 | `m4-verification.md` 8 (device read, not a new measurement) |
| Fast / slow / all masks on that vector | `0xC0` / `0x3F` / `0xFF` | W14 (computed, never hardcoded as the implementation rule) |
| Named prime clock | 4.47 GHz | owner input, not a measurement (W15) |
| Slow-cluster clock at capacity ratio | 3.339 GHz | W15 model |
| Two-prime capacity | 2048 | W14 |
| Guest work vs prime cluster at top clocks | 1041 / 2048 = 50.8% | W15 model on W10 |
| Busiest guest vs one prime / vs prime mask | 553/1024 = 0.540; 553/2048 = 0.270 | W17 model |
| Clock-capped all-guest exclusive util | ~2.23 | W16 model; rejects hard exclusive pin |
| Other guests on slow cluster | 488/4590 ≈ 0.106 | W19 model |
| Cool cannot-fit | none | W18: 973 ≥ 720 |
| P17 spin window | 200 loops, ~12 µs | W12, W20 |

## Consequences

- While Cool, the busiest `Guest CPU*` is preferred on the highest-capacity cores; Warm and Throttled give it every core again. That is the thermal wiring: bins follow the governor, Turnip or not.
- Other guest threads, audio, and `GPU Commands` stay off the prime pin while Cool, which keeps the prime cluster's clock from following lighter work (W11, W19). Whether that lowers skin temperature is unverified.
- Compilers default to the slow cluster and return to every core when a compile stall is reported or they fill a core. Draw waits of 65 to 855.5 ms were recorded (`m4-verification.md` section 9); whether slow-bin compilers lengthen those waits is unverified, which is why compile-wait release exists.
- A 2 s scan means a new preferred guest can wait one window before the pin. Same shortcut as today's service release.
- Preferred pin on two cores can hurt a title whose "busiest" guest is not the frame-critical thread. Overflow on Warm/Throttled and the kill switch are the escapes. Host tests cannot prove the election on device.
- `sched_setaffinity` remains the only placement API. No cpuset, no root.

## Alternatives considered

- **Hard exclusive pin of all main / all `Guest CPU*` threads onto the two primes, with no escape.** Rejected (D-3, W16). Under the recorded 1017 MHz prime cap the model utilisation is about 2.23; the title would stall.
- **Pin `GPU Commands` to the prime cores.** Rejected (W11). The command thread is cheaper on the slower cores, and in 8.6 its kernel time is driver work.
- **Leave every guest thread unrestricted, as today.** Rejected for this request: W11 places only the busiest guest on the fast cores at 80% utilisation. Unrestricted other guests can still occupy primes.
- **Reuse W13 720 as Cool cannot-fit for the preferred guest.** Rejected (W18): recorded busy is 973.
- **A Turnip-specific governor or bin table.** Rejected (D-1).
- **Pass the thermal tier through a new host Tick argument or a new FFI.** Rejected: the runtime already owns `GLOBAL_ADPF`; a new symbol is not required.
- **Hardcode cores 6 and 7 or 4.47 GHz.** Rejected (FR-PIN-1).
- **Cut compiler thread count under heat (`max_worker_threads`).** Rejected (ADR-0013 decision 5.5, D-4).
- **Rewrite P17/P18 wait architecture.** Rejected (D-5).
- **New crate for affinity.** Rejected (`AGENTS.md` 14-crate cap).

## Work split (Phase 2)

Each file has one owner. Shared files are additive only. Nobody commits to `main`. Do not clobber uncommitted P21/P22 telemetry in `host.cc`, runtime `lib.rs`, or `xenia_android_ffi.h`.

### backend-engineer

- `emulator-core/src/main/rust/crates/xenia-android-runtime/src/thread_bins.rs` and its unit tests (primary).
- `.../xenia-android-runtime/src/lib.rs` only if a crate-private tier/stall accessor is required; additive; preserve uncommitted telemetry.
- `host.cc` only if bins cannot read the governor and stall delta inside the runtime. Prefer not to touch it.
- `adpf_governor`: no change unless a `pub` getter is missing; keep `forbid(unsafe)`; no driver branch.
- Spinner inventory on the patched tree; numbered patch only if a P17/P18-class loop is found; then `third_party/patches/xenia/README.md` row and tree hash.
- Do not edit the HUD parser, P21, or P22.

### frontend-engineer

- No Kotlin change. The PRD does not require a user-visible control.

### technical-writer (later)

- `CHANGELOG.md`, root `README.md` "Verified and unverified" list. Surgical pin and any thermal effect stay **unverified on device**.

### Architect (this change)

- This ADR, the ADR index, the thread-bin contract paragraph, W14+ rows, one driver-agnostic sentence on the Turnip contract.

## Verification

Host (Phase 2, before handoff):

- `cargo test -p xenia-android-runtime --locked` covering: mask computation from `[765 x6, 1024 x2]` yields all/slow/fast without naming cores 6 and 7 in production logic; same-capacity vector yields no bins; preferred election picks the highest busy `Guest CPU*`; Cool preferred mask is `fast`; Warm/Throttled/degraded/kill-switch/empty-fast yield `all`; other guests and `GPU Commands` and audio are not given `fast`; compilers default `slow` and release on stall delta or 720; 720 is not a Cool overflow for the preferred guest; `debug.xf7.thread_bins` behaviour unchanged.
- `cargo clippy -p xenia-android-runtime --all-targets --locked -- -D warnings`, `cargo fmt --check`.
- `cargo test -p adpf_governor --locked` still passes; crate still `forbid(unsafe_code)`.
- Grep production `thread_bins.rs` for `0xC0`, `cpu6`, `cpu7`, `4.47`, `4470`: must be absent. Tests may use the recorded capacity vector.
- `./scripts/ci/ci-local.sh` before milestone handoff.

Device (owner; each result **unverified on device** until recorded):

1. Cool, bins on: busiest `Guest CPU*` `Cpus_allowed_list` is the two highest-capacity cores; `GPU Commands` and `Audio Worker` are the slower cores; other `Guest CPU*` are not on the exclusive prime list.
2. Warm or Throttled: that preferred guest's list is every core.
3. `setprop debug.xf7.thread_bins 0`: every touched thread returns to every core within one scan.
4. Repeat 1 on Turnip and on the stock driver: same lists. `driver_name` may differ.
5. FPS and skin temperature: record only; do not treat as a pass/fail of this ADR.

## Risks

| ID | Risk | Mitigation |
|---|---|---|
| R14-1 | Preferred pin starves a title whose critical thread is not the busiest `Guest CPU*`. | Overflow on Warm/Throttled; kill switch; re-elect every scan. |
| R14-2 | Compilers on the slow cluster lengthen pipeline waits. | Compile-wait release on P21 stall delta; do not cut thread count. |
| R14-3 | Kernel ignores affinity or resets it on cgroup moves. | Re-apply every scan, as today; observe `Cpus_allowed_list`. |
| R14-4 | Scan election lags 2 s. | Documented shortcut; next scan corrects. |
| R14-5 | Implementer clobbers uncommitted P21 telemetry in `host.cc` / `lib.rs`. | Prefer no host change; additive runtime read. |
| R14-6 | Named 4.47 GHz treated as a measurement. | W15 labels it an owner input. |

## AGENTS.md rules for this feature

These bind Phase 2. They do not amend the root `AGENTS.md` file in this change.

- Contract-first: implement the thread-bin paragraph of `gpu-thermal-and-telemetry.md` as updated by this ADR.
- No new crate. Affinity stays in `xenia-android-runtime`.
- `adpf_governor` stays `#![forbid(unsafe_code)]` and driver-agnostic.
- Honesty: no on-device FPS or thermal claim; 4.47 GHz is not a measurement.
- Do not hardcode core indices 6-7, mask `0xC0`, or 4.47 GHz in production code.
- New numeric constants need a Wolfram row before they are locked (AC-PIN-3.2).
- Never commit to `main`. Do not revert unrelated uncommitted M5 files.
