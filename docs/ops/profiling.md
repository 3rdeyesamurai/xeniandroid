# Profiling runbook (heapprofd, simpleperf, Perfetto GPU, page size)

> **Status: unverified on device.** No heap profile, CPU profile or GPU trace has been captured on a Galaxy Z Fold 7 or any other device. On 2026-12-24 the scripts were syntax-checked (`bash -n`), run with `--help`, and run once with the test Fold 7 (`SM-F966U`, release APK installed, app not running) attached. On that run, `check-page-size.sh` printed `PAGE_SIZE=4096` and a kernel release ending in `-4k`, which matches the README. `heapprofd.sh` stopped at its preflight because the installed release APK is neither debuggable nor profileable. `perfetto-gpu.sh` stopped because the app was not running. `simpleperf.sh` stopped because no host NDK was configured. No result in this document is a measurement. Per `AGENTS.md` §7, report nothing from these tools as observed until a run's output is recorded in `docs/architecture/m4-verification.md` or its successor.

These scripts implement steps 4 and 5 of the verification protocol in *Rust Xbox Emulation Memory Architecture* ("Build, PGO, Zero-Alloc CI, and Telemetry Verification Protocol"), plus the runtime check from step 1:

| Script | Protocol step | Measures |
|---|---|---|
| `scripts/profiling/check-page-size.sh` | 1 (runtime half) | The device kernel's page size; fails if a 16 KiB run was requested on a 4 KiB kernel |
| `scripts/profiling/heapprofd.sh` | 4 | Native heap allocations (sampled call stacks, live and freed bytes) of the app process |
| `scripts/profiling/simpleperf.sh` | 4 | CPU samples with DWARF call graphs on the emulator threads; optional `instructions` and `cache-misses` counters |
| `scripts/profiling/perfetto-gpu.sh` + `perfetto-gpu.pbtx` | 5 | GPU render stages, GPU counters, GPU frequency, GPU memory, SurfaceFlinger frame timeline, scheduling |

All scripts share `scripts/profiling/_lib.sh` and its exit codes: `0` output written, `1` bad usage, `2` adb missing, no usable device or failed preflight, `3` output directory error, `4` the capture or check failed on the device. Each run writes a timestamped directory (`./xf7-profiling/<tool>-<serial>-<UTC>/` by default) that includes `device.txt` (model, build, `ro.debuggable`, page size).

## Prerequisites

- **adb** on `PATH`, or `ADB=/path/to/adb`. Under WSL you can point at the Windows binary, for example `ADB=/mnt/c/Users/<you>/AppData/Local/Android/Sdk/platform-tools/adb.exe`. With `adb.exe`, use output directories under `/mnt/c/...` so the Windows binary can write the pulled files.
- **One authorized device**, or `-s <serial>` / `ANDROID_SERIAL`.
- **A debuggable or profileable APK.** The app id is `com.xenia.fold7` for both the debug and release variants. Only the PGO variant (`./gradlew :app:assemblePgo -PxeniaPgo=generate`, output `app/build/outputs/apk/pgo/app-pgo.apk`) adds the `.pgo` suffix (`com.xenia.fold7.pgo`; pass `-p com.xenia.fold7.pgo`). That build is debuggable, but its Rust runtime is instrumented, so its timings are not representative. Of the normal variants only debug qualifies: AGP marks it debuggable, while `app/src/main/AndroidManifest.xml` has no `<profileable android:shell="true"/>` and `app/build.gradle.kts` sets no profileable build type, so the sideload-signed release APK fails the preflight. The debug variant also builds the Rust crates without optimization (`cargoNdkBuildDebug`), so it is the wrong binary for vectorization or per-frame cost checks. For those, a release-optimized build with `<profileable android:shell="true"/>` is needed. That change belongs to the owners of `app/` and is not made here. Alternatively, use a userdebug/eng device (`ro.debuggable=1`), where any app can be profiled.
- **Android versions.** heapprofd and simpleperf need Android 10 (API 29) or later. `perfetto-gpu.sh` needs Android 12 (API 31) or later for the frame timeline and `android.gpu.memory`. The app's `minSdk` is 35, so any device that runs it qualifies.
- **Root is not needed.** All four scripts run as the adb shell user. Root or userdebug is needed only to profile a non-profileable build, or to read ftrace events that a user build does not allowlist (Perfetto drops those silently; check the trace's stats).
- **simpleperf report** additionally needs `python3` and a Linux or macOS NDK with `simpleperf/` (r29 per `toolchain-matrix.md`): `--ndk <root>`, `ANDROID_NDK_ROOT`, or `/workspace/toolchains/env.sh`. The Windows NDK has no Linux host binary, so use a Linux NDK under WSL or pass `--no-report`.
- **heapprofd via upstream tooling (optional).** Set `PERFETTO_HEAP_PROFILE` to a checkout's `tools/heap_profile` to use it instead of the on-device config. It needs `python3` and calls `adb` from `PATH`.

The scripts write to the device only in these places: a config in `/data/misc/perfetto-configs/`, a trace in `/data/misc/perfetto-traces/`, and `perf.data` in `/data/local/tmp/`. Each file is named with a UTC stamp and removed after it is pulled. Nothing is installed, cleared, killed or rebooted.

## Example commands

```bash
# Page size (step 1). Plain prints it; --require-16k fails on a 4 KiB kernel. The test Fold 7 is 4 KiB.
scripts/profiling/check-page-size.sh
scripts/profiling/check-page-size.sh --require-16k

# Heap (step 4). Start the app and reach steady gameplay first.
scripts/profiling/heapprofd.sh -d 60 -i 4096
# Leak check across title switches: dump the live heap every 10 s, switch titles during the 5-minute run.
scripts/profiling/heapprofd.sh -d 300 -c 10000

# CPU (step 4). Emulator threads by name, with cache counters, symbolized from the build tree.
scripts/profiling/simpleperf.sh -d 15 --cache -S emulator-core/build/intermediates/cxx
# Record only (no NDK on this host); report later.
scripts/profiling/simpleperf.sh -d 15 --no-report

# GPU (step 5). Same scene, same duration, for each build being compared.
scripts/profiling/perfetto-gpu.sh -d 30
```

For `--symdir`, `emulator-core/build/intermediates/cxx` is AGP's default CMake output and holds the unstripped `libxenia_android_core.so` (the Rust runtime is linked into it). `app/build/intermediates/merged_native_libs` holds the merged copies. These paths were not checked against a build in this checkout, so pass whichever directory contains the `.so` whose build ID matches the installed APK. `binary_cache_builder.py` matches libraries by build ID, so a library from a different build is ignored rather than mis-symbolized.

## Reading the results

**check-page-size.sh.** `PAGE_SIZE=4096` means every on-device run is a 4 KiB run, whatever the ELF alignment. A 16 KiB runtime claim needs a device that reports `16384`.

**heapprofd** (open `*.perfetto-trace` in [ui.perfetto.dev](https://ui.perfetto.dev), or use `trace_processor`):

- *Per-frame churn.* In steady gameplay, the flamegraph's "Total malloc count" for frame-loop stacks (command processor, texture untiling, write-watch upload, audio mix) should be flat. Zero is the target. Any allocation count that grows with the number of frames is churn: divide it by the frames in the window (from `perfetto-gpu.sh` or the app's diagnostics export).
- *Leaks across title switches.* With `-c`, compare the "Unreleased malloc size" at successive dumps taken at the same point (for example, title screen) before and after a switch. Steady growth that is attributed to the same stacks is a leak candidate.
- SQL equivalent: `SELECT SUM(size) FROM heap_profile_allocation` is the net unreleased bytes (frees are negative rows). Group by `callsite_id` to attribute it.
- Sampling (`-i 4096`) under-counts small allocations. Use `-i 1` for an exact count of short runs, at higher overhead.

**simpleperf** (`report-symbols.txt`, `report-callgraph.txt`, `report.html`):

- `threads.txt` lists every thread name. If the default `--threads` regex (`^(Guest CPU|GPU Commands|Emulator)`) does not match the names you need, re-run with your own regex. The default is an assumption, apart from `Guest CPU <n>`, which is recorded in the M4 verification record.
- For NEON, open the hot untiling, swizzle or texture-decode symbols in `report.html` (disassembly is included for `libxenia_android_core.so`). Vectorized loops show `ld1`/`st1`/`ld4`, `tbl`, `zip`/`uzp`, and arithmetic on `v` registers with arrangement suffixes (`.16b`, `.8h`, `.4s`). A scalar loop shows `ldrb`/`ldrh`/`ldr w` per element. Per `NG-3`, there must be no SVE (`z`/`p` registers).
- With `--cache`, `simpleperf report` prints one section per event. Compare the symbol ranking under `cache-misses` with the ranking under `cpu-cycles`, and compute misses per instruction for the hot symbols. `simpleperf-list-hw.txt` shows whether the PMU supports these events at all. If it does not, the counters are absent, not zero.

**perfetto-gpu** (open in [ui.perfetto.dev](https://ui.perfetto.dev)):

- Compare **GPU busy time per frame** (the sum of render-stage slices between frame-timeline frames) at **matched `gpu_frequency`**, not FPS. Thermal throttling changes FPS between identical binaries. Work per frame at a given clock does not change.
- Where the producer separates them, render stages show binning and rendering separately. GPU counters (if the device registers a `gpu.counters*` source, see `perfetto-query.txt`) give memory read/write bytes and shaded quads per second.
- `gpu_mem_total` per process should be flat in steady gameplay and return to its baseline after a title switch.
- If `perfetto-query.txt` lists no `gpu.renderstages*` or `gpu.counters*`, the driver has no Perfetto producer on that build. The trace still has frequency, memory, frame timeline and scheduling data.
- Load/store ops (`VK_ATTACHMENT_LOAD_OP_CLEAR`, `STORE_OP_DONT_CARE`), UBWC compression, and unintended CPU-to-GPU barriers are not visible in Perfetto. They need a RenderDoc or Snapdragon Profiler frame capture, which is a manual step with no script here.
