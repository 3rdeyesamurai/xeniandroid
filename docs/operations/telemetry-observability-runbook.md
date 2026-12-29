# Telemetry, Diagnostics Triage & PGO Observability Playbook

- **Audience:** SRE / the user, after (or during) a Galaxy Z Fold 7 session.
- **Companions:** [fold7-sideload-verification.md](fold7-sideload-verification.md) (how to get the app on the phone), `scripts/ops/adb-collect-diagnostics.sh` (evidence collector), `tools/data-pipeline/` (`xenia-telemetry`, `xenia-pgo`, `xenia-config`), `scripts/pgo/ingest-profdata.sh`.
- **Verification:** commands and results from the build host and the Android emulator are in [../architecture/m4-verification.md](../architecture/m4-verification.md). The procedures below are not a record of those runs.
- **Honesty rule (AGENTS.md section 7):** thresholds below are either **From code** (a constant or default in the repo) or **Proposed (SRE)** (a starting value chosen here, to be calibrated against the first real Fold 7 data). No number here is an on-device measurement. The sample outputs shown come from the repo's **synthetic fixtures** (`tools/data-pipeline/fixtures/`, `verification_status: host_simulated`).

## 1. Data flow

```text
Thermal screen -> "Native runtime" card -> [Export diagnostics ZIP]
   -> /storage/emulated/0/Android/data/com.xenia.fold7/files/diagnostics/xenia-diagnostics-<epoch-ms>.zip
        |-- telemetry.json     (schema telemetry_ring 1.0.0: session + summary + records[])
        |-- runtime_info.txt   (host_page_size_bytes, driver, tu_debug_sysmem)
   -> adb pull (or scripts/ops/adb-collect-diagnostics.sh)  -> unzip
   -> xenia-telemetry validate  -> report  -> compare (baseline vs candidate)  -> triage (section 6)

Optional PGO path (no producer in this build, see section 7):
   instrumented build on device -> *.profraw -> adb pull -> scripts/pgo/ingest-profdata.sh -> .profdata (+ pgo-manifest.json)
```

## 2. What a Fold 7 export contains (read first)

| Fact (from code) | Consequence |
|---|---|
| The only producer of telemetry records is `xe_rt_on_frame_presented` (one 64-byte `TelemetrySlot`, `record_kind=frame`). Its caller is the emulator host: every 500 ms while a title runs it passes the average frame time, FPS, thermal tier, shader-stall delta and pipeline-cache lookup/hit delta of the window since the previous call. A window with no presented frame is still published, with `frame_time_us` 0, so the HUD does not keep the last live FPS. | Each record is a **window average (about two per second)**, not a frame. `frame_count` counts records, and every percentile, hitch and "1 % low" in `report` describes 500 ms averages, so single-frame hitches are invisible. An export taken when no title ran, or from a build without the core (the stub returns `CORE_NOT_LINKED`), has `"records": []`, `summary.frame_count 0`; it still **validates** and `report` prints zeros. |
| `xe_rt_on_frame_presented` fills `shader_stalls` from Vulkan pipeline-cache waits, `pipeline_cache_hit_permille` from `ConfigurePipeline` lookups, and `audio_underruns_delta` from `xe_audio_get_stats`. It still hard-codes `io_read_stalls_delta=0`; the CPU time is the whole window-average frame time and the GPU time is not measured. The GMEM, FBO and JIT counters are not filled. | I/O-stall, GMEM, FBO and JIT metrics remain **inert** (always 0) even with frames (finding **F-7**). Shader-stall, pipeline-cache-hit and audio-underrun counters are live once their producer has reported a sample. The HUD omits a field until that sample exists. |
| The ring holds `1 << 12` = **4096 slots** (256 KiB). When full, `push` **drops the new record** and increments `dropped_records`; the ring is drained only by an export. | At about two records per second, 4096 slots last about 34 minutes (derived: 4096 / 2 per second; not measured). A longer session exported once contains the **first 4096 records** plus `summary.dropped_records` > 0. Export at least every 30 minutes (each export drains the ring), and treat `dropped_records > 0` as **partial data**. |
| **Export drains the ring** (`pop_batch` until empty). The HUD reads the latest slot separately (`latest_slot`), so it is unaffected. | A second export taken immediately after the first is empty. Never "re-export to check"; pull the first ZIP and keep it. |
| `xe_rt_init` sets only `host_page_size_bytes`, `driver_name` (= the persisted active **driver id**, e.g. `user-turnip-27e400a39cae`) and `tu_debug_sysmem`. Every other `session` field keeps `SessionMetadata::default()`: `title_id "00000000"`, `device_model "host-ci-synthetic-runner"`, `driver_sha256 000…0`, `driver_status "Verified"`, `audio_mode "AAudioExclusiveLowLatency"`, `verification_status "host_simulated"` (finding **F-2**). | An export from the phone **claims to be host-simulated** and its driver/audio fields are not measurements. Use section 3.3 to annotate provenance; never quote the session block as device truth. |
| `xe_tel_export` (JSON/CSV) exists in the JNI facade but **nothing in the app calls it**; no code path writes a binary ring dump. | The ZIP is the only on-device export. `xenia-telemetry parse` (binary dumps) is for the repo's fixtures/tests today. |

### 2.1 The in-app HUD

**Thermal -> Display -> Telemetry HUD** (off by default) draws the HUD at the top left of the Play screen. It reads the compact snapshot `xe_tel_snapshot_hud` every 250 ms, which carries `frame_index`, `fps`, `frame_time_us`, `thermal_tier`, `adpf_target_fps`, `dropped_records`, `thermal_headroom` (once the system has reported one), `driver_name`, and, once measured, `shader_compile_stalls_total`, `pipeline_cache_hit_rate` and `audio_underruns_total`.

| Element | Content |
|---|---|
| Badge (first row) | `ON-DEVICE` when the frames come from the native ring on a physical device (the app judges "physical" from the build fingerprint, hardware and product strings), `SIMULATED DATA` otherwise. It is the app's own judgment, not a measurement; do not quote numbers shown under `SIMULATED DATA` |
| Pills | `FPS` (window average, one decimal); `1% LOW` (`n/a` with the native snapshot, which has no percentiles; with a full record set it is 1000 / p99 frame time); `THERMAL` (`Cool T0`, `Warm T1` or `Throttled T2`); `GMEM default`, or `SYSMEM TU_DEBUG=sysmem` when the toggle is on |
| Detail rows | frame time p95 / p99 (`n/a` with the native snapshot), ADPF target / actual, thermal headroom, shader stalls, pipeline cache hit and audio underruns (`n/a` until that producer has reported a sample), driver (the snapshot's `driver_name`), page size, flags |
| Empty states | `No frames in the native telemetry ring yet`; `Waiting for telemetry…` before the first snapshot |

The HUD keeps updating when nobody exports, because it reads the latest slot through a seqlock snapshot independent of ring occupancy.

## 3. Export and collect diagnostics ZIPs

### 3.1 From the app (UI flow)

1. Open the app → **Thermal** → scroll to the **Native runtime** card.
2. Confirm `Runtime: initialised` (export needs the native runtime; otherwise the line reads "Export unavailable: no native runtime").
3. Tap **Export diagnostics ZIP**. Success line: `Diagnostics saved to /storage/emulated/0/Android/data/com.xenia.fold7/files/diagnostics/xenia-diagnostics-<epoch-ms>.zip`. Failure lines: `Export failed (<STATUS>)` (e.g. `IO_ERROR`), "Export unavailable: no writable location".
4. The file is written by `xe_rt_export_diagnostic_zip` as an uncompressed ("store") ZIP with exactly two entries: `telemetry.json` and `runtime_info.txt`.

`runtime_info.txt` (exact format):
```text
xenia-fold7-apk diagnostic bundle
host_page_size_bytes=<kernel page size in bytes, 4096 on the Fold 7>
driver=<active driver id>
tu_debug_sysmem=<true|false>
```

### 3.2 From the host

**Preferred:** the collector, which also grabs logs and dumpsys for correlation.
```bash
scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence --tar
# ZIPs land in ./xf7-evidence/xf7-diag-<serial>-<UTC>/diagnostics/ ; SUMMARY.txt lists how many were pulled
```
It looks in `/sdcard/Android/data/com.xenia.fold7/files/diagnostics/` (the app's `getExternalFilesDir("diagnostics")`) and, for debuggable builds, falls back to the app-private `files/diagnostics/` via `run-as` (the app's own fallback when external storage is unavailable). No ZIP yet is **not** an error: the script records it in `diagnostics/PULL_STATUS.txt` and continues.

**Manual equivalent:**
```bash
adb shell ls /sdcard/Android/data/com.xenia.fold7/files/diagnostics/
adb pull /sdcard/Android/data/com.xenia.fold7/files/diagnostics/ ./xf7-evidence/diagnostics/
unzip -o ./xf7-evidence/diagnostics/xenia-diagnostics-<epoch-ms>.zip -d ./xf7-evidence/run1/
```
(Android 11+ hides `Android/data` from other apps and file managers, but the `adb` shell user can read it. `adb uninstall` deletes these files — pull first.)

### 3.3 Provenance annotation (because of F-2)

Keep the pulled `telemetry.json` untouched. Make an annotated copy **only after** the collector bundle (`device/key-properties.txt`) proves the run was on the physical Fold 7:

```bash
MODEL=$(grep '^ro.product.model=' xf7-diag-*/device/key-properties.txt | cut -d= -f2)
jq --arg m "$MODEL" '.session.device_model=$m | .session.verification_status="on_device_measured"' \
  run1/telemetry.json > run1/telemetry.annotated.json
```
The schema allows `verification_status` ∈ {`host_simulated`, `on_device_measured`}; the validator accepts the annotated file. Record in the evidence log that the label was added by hand. Only analyse and compare `*.annotated.json` files that came from the same device, driver and title.

## 4. Analyse with `tools/data-pipeline`

Requirements (from `pyproject.toml`): Python ≥ 3.11, `jsonschema`; managed with `uv` (`uv.lock` is committed).

```bash
cd tools/data-pipeline
uv sync --frozen                                   # creates tools/data-pipeline/.venv (git-ignored)
uv run xenia-telemetry --help                      # subcommands: parse | validate | report | compare
uv run pytest                                      # optional: the repo's tests (host only)
```
(`uv run --project tools/data-pipeline xenia-telemetry …` works from the repo root too. Console scripts defined: `xenia-telemetry`, `xenia-config`, `xenia-pgo`.)

### 4.1 `validate` — always first

```bash
uv run xenia-telemetry validate run1/telemetry.annotated.json            # exit 0: "OK: <file> passed telemetry_ring.schema.json validation"
uv run xenia-telemetry validate run1/telemetry.json --no-strict-summary   # skip summary-vs-records consistency errors
uv run xenia-telemetry validate f.json --schema path/to/telemetry_ring.schema.json
```
Default schema: `docs/architecture/contracts/telemetry_ring.schema.json` (found by walking up from the package). Exit `0` valid, `1` invalid (errors as `error: schema:<path>: …` / `error: semantic:…` on stderr; timestamps going backwards are only `warning:`). Strict summary checks: `summary.frame_count` = number of `frame` records, `peak_thermal_tier` = max `thermal_tier`, `shader_compile_stalls_total` = Σ`shader_stalls`, `audio_underruns_total` = Σ`audio_underruns_delta`. An export with `records: []` and zero summary validates (checked).

**Do not run `report`/`compare` on a file that failed `validate`**: those commands do not validate and will raise on missing keys.

### 4.2 `report` — one run

```bash
uv run xenia-telemetry report run1/telemetry.annotated.json                     # Markdown to stdout
uv run xenia-telemetry report f.json -f json                                     # JSON to stdout
uv run xenia-telemetry report f.json --md-out run1/report.md --json-out run1/report.json
uv run xenia-telemetry report f.json --jit-capacity-kib 65536                    # default 65536; set to the real JIT cache capacity
```
Sections (real output on `fixtures/healthy_60fps.json`, synthetic): "Frame Rate & Pacing" (mean/median/min/max FPS, 1 % and 0.1 % low, frame time p50/p95/p99, hitches / severe >50 ms, stutter ratio), "ADPF Thermal & GPU (GMEM / FBO) Counters" (peak tier, transitions, time in T0/T1/T2, headroom, GMEM loads/stores per frame, FBO switches per frame, shader stalls, audio underruns / I/O stalls), "JIT & Pipeline Cache Pressure". Definitions (`report.py`):

| Metric | Definition |
|---|---|
| `fps.median/mean` | 1000 / median (mean) of `frame_time_us`/1000 over `frame` records with `frame_time_us > 0` |
| `fps.low_1pct` / `low_0_1pct` | 1000 / **mean of the slowest 1 % (0.1 %)** frame times. (The in-app HUD "1% LOW" is different: 1000 / p99 frame time.) |
| `frame_pacing.p50/p95/p99_ms` | linear-interpolated percentiles of frame time |
| `hitch_count` | frames whose time > **1.5 × (1000 / `adpf_target_fps`)** ms (budget follows each frame's own ADPF target) |
| `severe_hitch_count` | frames > **50 ms** |
| `stutter_ratio` | hitch_count / frame_count |
| `thermal.peak_tier`, `transitions`, `time_in_tier_pct` | max `thermal_tier`; every record-to-record tier change (with headroom); time between records attributed to the previous tier |
| `thermal.adpf_target_fps_changes` | number of record-to-record changes of `adpf_target_fps` |
| `gpu.gmem_ops_per_frame_mean` | (Σ`gmem_loads` + Σ`gmem_stores`) / frame_count; also `fbo_switches_per_frame_mean`, `fbo_switches_max` |
| `audio_underruns_total`, `io_read_stalls_total` | Σ of the per-record deltas |
| `jit_cache.*` | min/mean/max `jit_cache_used_kib`, peak occupancy vs `--jit-capacity-kib`; "compilations" = increases, "evictions" = decreases between consecutive records |

### 4.3 `compare` — regression gate (baseline vs candidate)

```bash
uv run xenia-telemetry compare baseline.annotated.json candidate.annotated.json            # Markdown; exit 0 pass / 1 regression
uv run xenia-telemetry compare b.json c.json -f json --json-out cmp.json --md-out cmp.md
uv run xenia-telemetry compare b.json c.json \
  --max-fps-drop-pct 5 --max-low1-drop-pct 10 --max-p95-inc-pct 10 --max-p99-inc-pct 15 \
  --max-hitch-inc 3 --max-thermal-tier-inc 0 --max-gmem-inc-pct 20
```
**Defaults / meaning (From code, `cli.py` + `RegressionThresholds`):**

| Check (finding metric) | Default | Fails when |
|---|---|---|
| `fps.median` | `--max-fps-drop-pct 5.0` | median FPS drops > 5 % |
| `fps.low_1pct` | `--max-low1-drop-pct 10.0` | 1 % low drops > 10 % |
| `frame_pacing.p95_ms` | `--max-p95-inc-pct 10.0` | p95 frame time rises > 10 % |
| `frame_pacing.p99_ms` | `--max-p99-inc-pct 15.0` | p99 rises > 15 % |
| `frame_pacing.hitch_count` | `--max-hitch-inc 3` | hitches rise by > 3 |
| `thermal.peak_tier` | `--max-thermal-tier-inc 0` | peak tier rises at all |
| `gpu.gmem_ops_per_frame_mean` | `--max-gmem-inc-pct 20.0` | GMEM ops/frame rise > 20 % |
| `gpu.shader_stalls_total` | 2 (**no CLI flag**) | stalls rise by > 2 |
| `audio_underruns_total` | 0 (**no CLI flag**) | any additional underrun |
| `jit_cache.jit_eviction_events` | 2 (**no CLI flag**) | evictions rise by > 2 |

The last three thresholds exist in `RegressionThresholds` but cannot be changed from the CLI; use the Python API (`xenia_data.telemetry.report.RegressionThresholds`) if you need different values. A percentage change is computed against a baseline of 0 as 0 % (if the candidate is also 0) else 100 %.

Real synthetic example (`compare fixtures/healthy_60fps.json fixtures/gmem_thrash_regression.json`, exit 1): median FPS 59.83 → 38.97 (−34.87 %), 1 % low 59.12 → 16.13, p95/p99 16.9/16.9 → 62.0/62.0 ms, hitches 0 → 95, peak tier T0 → T1, GMEM ops/frame 4.0 → 28.5 (+612 %), shader stalls 0 → 16, audio underruns 0 → 2, JIT evictions 0 → 9. Use that fixture pair to confirm your toolchain before trusting a result from the phone.

### 4.4 `parse` — binary ring dumps (fixtures only today)

```bash
uv run xenia-telemetry parse fixtures/healthy_60fps.bin -f json -o out.json --title-id 544307D5 \
  --device-model "<model>" --verification-status on_device_measured     # formats: json (default) | jsonl | csv
```
Binary magic `0x5845544C` (bytes `4C 54 45 58` at the start of the file). Wrong magic → `error: Invalid telemetry_ring magic: 0x…`, exit 2. **Defaults are synthetic** (`--title-id 544307D5`, `--device-model host-ci-synthetic-runner`, `--verification-status host_simulated`): always pass the real values.

## 5. Per-run triage procedure

1. **Provenance + data quality gate** (stop and re-collect if any fails):
   - `SUMMARY.txt` shows the expected `ro.product.model`, `getconf_PAGESIZE` (4096 on the Fold 7), the APK SHA-256 from the sideload sheet.
   - `validate` exits 0.
   - `summary.dropped_records` = 0 (else: data is the first 4096 records only).
   - `frame_count` (records, about two per second) ≥ 120 (about 1 minute of windows) for percentile statements; ≥ 3600 (about 30 minutes) for an NFR-1 claim, which fits in one 4096-slot ring if exported within 30 minutes of the start. Percentiles of 500 ms averages say nothing about single-frame hitches.
   - `session.verification_status` is `on_device_measured` **because you annotated it** (section 3.3), never because the app said so.
2. `report` → record the headline: median FPS, 1 % low, p95/p99, hitches, peak tier, GMEM ops/frame.
3. Compare against the cool, charger-less baseline of the **same title, driver, TU_DEBUG setting and Thermal Mode** (`tu_debug_sysmem`, `flags` bit0 = thermal mode in `records[].flags`).
4. Apply the alert table (section 6.1); open the matching playbook (section 6.2).
5. Correlate with the collector bundle: `dumpsys/thermalservice.txt` (OS thermal status/temps), `logcat/filtered-crash-linker.txt`, `logcat/avc-denied-app-related.txt`, `dumpsys/meminfo-app.txt`.
6. File the result: report + cmp + bundle under one dated directory, with the verdict (pass / warn / alert / blocked).

### 5.1 Useful `jq` queries on `telemetry.json` (tested on the fixtures)

```bash
# 10 slowest frames with their GMEM/FBO/stall context
jq -c '[.records[]|select(.record_kind=="frame")|{i:.frame_index,ms:(.frame_time_us/1000),gmem:(.gmem_loads+.gmem_stores),fbo:.fbo_switches,tier:.thermal_tier,stalls:.shader_stalls}]|sort_by(-.ms)|.[:10]' telemetry.json
# frames per thermal tier, and number of tier transitions
jq -c '[.records[]|select(.record_kind=="frame")|.thermal_tier]|group_by(.)|map({tier:.[0],frames:length})' telemetry.json
jq -c '[.records[]|.thermal_tier] as $t | [range(1;$t|length)|select($t[.]!=$t[.-1])]|length' telemetry.json
# total audio underruns and shader stalls
jq -c '[.records[]|.audio_underruns_delta]|add, ([.records[]|.shader_stalls]|add)' telemetry.json
# time span (ns) and record count
jq -r '.records|length,(.[0].timestamp_ns),(.[-1].timestamp_ns)' telemetry.json
```

## 6. Alert and regression thresholds, and playbooks

### 6.1 Threshold table

Reference target for the absolute columns = NFR-1 "30 FPS sustained while cool" (33.3 ms). The governor's base target is 60 FPS (`BASE_TARGET_FPS`); with Thermal Mode on, tier 1 caps it at `min(base, 30)` FPS and tier 2 at `min(base, 20)` FPS, and the host applies a target below 60 to the frame limit (`adpf_governor`, ADR-0018). The hitch counter's budget follows each record's own `adpf_target_fps` (25 ms at 60, 62.5 ms at 24). "Regression" column = `compare` default (From code). Absolute columns are **Proposed (SRE)** unless marked.

| Signal | Source / computation | Healthy | Warn | Alert | Regression (`compare` default) |
|---|---|---|---|---|---|
| **FPS median** (cool, after warm-up) | `report.fps.median` | ≥ 30 (NFR-1, From code/PRD) | 27 – < 30 | < 27 | −5 % |
| **FPS 1 % low** | `report.fps.low_1pct` | ≥ 24 | 20 – < 24 | < 20 (below the T2 target) | −10 % |
| **Frame-time p95** | `frame_pacing.p95_ms` | ≤ 36 ms | > 36 – 50 ms | > 50 ms (1.5 × 33.3) | +10 % |
| **Frame-time p99** | `frame_pacing.p99_ms` | ≤ 50 ms | > 50 – 66.7 ms | > 66.7 ms (two missed frames) | +15 % |
| **Frame-time spikes** | `severe_hitch_count` (> 50 ms, From code), `hitch_count`, `stutter_ratio` | severe 0, stutter ≤ 1 % | stutter 1 – 5 % or any severe | stutter > 5 % or severe ≥ 10 per minute | hitches +3 |
| **Thermal throttling** | `thermal.peak_tier`, `time_in_tier_pct`, `transitions` | peak T0 (cool run) | peak T1, or T1 > 25 % of time | peak T2, or T2 > 10 % of time, or > 4 transitions in 5 min (every tier change after the first waits a 30 s dwell, so flapping should not occur) | peak tier +0 |
| **Thermal headroom** | `thermal_headroom` per record (0 – 2.0) | < 0.92 (T1 entry, From code; 0.82 with Thermal Mode) | ≥ 0.92 | ≥ 0.97 (T2 entry; 0.87 with Thermal Mode) | — |
| **GMEM thrashing** (inert today, F-7) | `gmem_ops_per_frame_mean` = (loads + stores)/frame; `fbo_switches_per_frame_mean` | within +20 % of the title's own baseline | +20 – 100 % | > +100 % *and* p99 alert | +20 % |
| **Audio underruns** | `audio_underruns_total` | 0 | 1 – 2 per session | ≥ 3 per minute or any burst coinciding with severe hitches | any increase (+0) |
| **Shader compile stalls** | `gpu.shader_stalls_total` | 0 | 1 – 2 | ≥ 3 per minute after warm-up | +2 |
| **JIT cache pressure** (inert today, F-7) | `jit_peak_occupancy_pct`, `jit_eviction_events` | < 75 % | 75 – 90 % | > 90 % or evictions rising | evictions +2 |
| **Data quality** | `dropped_records`, `frame_count` (records, about two per second) | 0, ≥ 120 | 1 – 100 | > 100 (export more often) | — |

Calibration: absolute numbers marked Proposed are placeholders. Replace them with title-specific values after the first accepted on-device baseline (NFR-1 leaves the p99 bound "agreed at Gate 2"; it is not defined in the repo). The 38–43 °C skin-temperature calibration of the 0.92/0.97 headroom thresholds (FR-THM-4) can only come from the device.

### 6.2 Playbooks

**A. FPS median / 1 % low / p95–p99 alert**
1. Check data quality (section 5 step 1). 2. Check tier: if `peak_tier ≥ 1` → go to **C**. 3. Look at the 10 slowest frames (jq in 5.1): high `gmem`/`fbo` → **D**; `stalls` > 0 → **E**; none of these → the export cannot tell CPU from GPU or JIT pressure (those fields are inert, F-7); use the Thermal and Drivers evidence and a run on the previous APK. 4. Re-run the baseline title on the previous APK (same driver/settings) and `compare`; a regression with all else equal blames the APK change. 5. Escalate with the report, the cmp file and the bundle.

**B. Frame-time spikes (severe hitches > 50 ms)**
1. Group spikes by time (`timestamp_ns`): periodic (every N s) → background flush / thermal step (`adpf_target_fps_changes`, tier transitions at the same timestamps); single early bursts → shader/pipeline warm-up (**E**); spikes with `io_read_stalls_delta` (inert today) → storage/SAF. 2. Check `logcat/filtered-crash-linker.txt` and `dumpsys/meminfo-app.txt` for GC/LMK around the same wall time. 3. If spikes cluster after a posture change, repeat the fold/unfold step with Flex split off.

**C. Thermal throttling (peak tier ≥ T1, T2 time, flapping)**
1. Confirm with the OS: `dumpsys/thermalservice.txt` (status and temperatures at collection time) and the time of the session. 2. Compare Thermal Mode on/off runs (`flags` bit0): Thermal Mode should enter tiers 0.10 earlier — T1 sooner is expected, not a regression. 3. Charging during the run adds heat: repeat on battery (the app shows the "Reduce charging heat" guidance). 4. Flapping (> 4 transitions in 5 min) or T2 → T0 without a ≥ 30 s dwell contradicts the governor design → escalate as a defect with the `transitions` array from `report --json-out`. 5. Do not tune thresholds from one run; collect ≥ 3 sessions per condition.

**D. GMEM thrashing (GMEM ops/frame high, FBO switches high, p99 up, FPS down)**
1. Confirm: `gmem_ops_per_frame_mean` up > 20 % vs baseline with `fbo_switches` up. 2. Re-run the same title with **TU_DEBUG=sysmem fallback** on (Drivers screen), restart the app (the variable is exported once at start-up), and compare; the HUD pill reads `SYSMEM TU_DEBUG=sysmem`. Whether the device's own Vulkan driver reads `TU_DEBUG` is not established, so a no-change result does not exonerate GMEM. 3. If the glitch is visual (corruption) rather than performance, capture `logcat/filtered-gpu-vulkan.txt` and the driver id/SHA from `app/driver-registry.json`. 4. A custom driver package that cannot load as a Vulkan loader is refused and the device's own driver stays in use (Drivers screen message), so a driver comparison needs a package that loads.

**E. Shader compile stalls / pipeline cache**
1. `shader_compile_stalls_total` and per-record `shader_stalls`: stalls concentrated in the first minutes = warm-up (healthy); persisting after warm-up = cache not effective. 2. `pipeline_cache_hit_permille` is the Vulkan `ConfigurePipeline` hit rate for that window, including `last_pipeline_` hits. The separate pipeline cache store is still not connected to the core. 3. Compare a second run of the same title in the same session (cache warm) against the first.

**F. Audio underruns**
1. `audio_underruns_total` > 0: correlate with severe hitches; underruns without hitches → audio-route issue (BT reconnect, exclusive or shared stream; `session.audio_mode` is a default value, F-2). 2. Capture `dumpsys audio` manually if needed (not in the collector). 3. Regression gate: any increase fails `compare`.

**G. Data-quality failure**
`dropped_records > 0` → re-run with an export at least every 30 minutes of play (each export drains the ring); `frame_count` too low → extend the session; `validate` fails → keep the ZIP, open a defect with the `error:` lines (a schema break between the Rust exporter and `telemetry_ring.schema.json` is a contract bug).

## 7. PGO profile (`.profraw`) collection and ingestion

### 7.1 State of the repo (verified by grep + a real host run)

- **Ingestion is ready and was exercised on the host:** `scripts/pgo/ingest-profdata.sh` → `uv run --project tools/data-pipeline xenia-pgo ingest "$@"` (needs `uv`; sources `/workspace/toolchains/env.sh` if present; exit 2 without `uv`). A real instrumented Rust test binary (`rustc -C instrument-coverage`, `LLVM_PROFILE_FILE=…/rust-host-%p.profraw`) was merged by it with LLVM 21.1.8, `--expected-symbols` matched, and the output had non-zero counts.
- **Collection is wired for the Rust runtime only (finding F-6):**
  - `./gradlew :app:assemblePgo -PxeniaPgo=generate` builds a separate instrumented APK, `app/build/outputs/apk/pgo/app-pgo.apk`. Its app id is `com.xenia.fold7.pgo`, and it is debuggable and signed with the debug key. Gradle refuses `-PxeniaPgo=generate` with `assembleRelease` or release signing.
  - `-PxeniaPgo=use -PxeniaPgoProfile=<file.profdata>` consumes the merged profile.
  - The steps are in the "Rust PGO runbook" section of [ADR-0006](../architecture/adr/0006-cross-lto-pgo-and-no-sve-codegen.md).
  - The C++ core has no `-fprofile-instr-generate` build, so no C++ `.profraw` can be produced.
  - The normal APKs are not instrumented.
  - No profile has been collected on a Fold 7 yet. PGO gains remain **unverified on device** (ADR-0007).
- Rust and C++ sets must stay separate (Rust `llvm-profdata` 21.1.8 from rustup `llvm-tools`; C++ NDK r29 `llvm-profdata` 21.0.0).

### 7.2 Collecting from the instrumented build

An instrumented build writes nothing through `LLVM_PROFILE_FILE`. On every `onPause` and `onStop`, the app calls `xe_rt_flush_pgo_profile` with `files/xenia-pgo-%p.profraw` in its internal data directory. The instrumented build is debuggable, so pull with `run-as`:

```bash
adb shell run-as com.xenia.fold7.pgo ls files
adb exec-out run-as com.xenia.fold7.pgo cat files/xenia-pgo-<pid>.profraw > ./pgo-raw/rust/xenia-pgo-<pid>.profraw
```
Run the scenario, press Home so that `onStop` flushes, then pull. A force-stop or crash after the last flush loses only the data since that flush. A crash during a flush can leave an empty or partial file, and the ingester rejects empty files.

**File naming rules enforced by the ingester:** the file name must not carry the *other* language's token — for `--lang rust` no `cpp`/`cxx`/`ndk` token, for `--lang cpp` no `rust`/`cargo` token (token = delimited by non-alphanumerics, e.g. `ndk-x.profraw` is refused: "Cross-language PGO mixing refused"). Name files `rust-<tag>-%p.profraw` and `cpp-<tag>-%p.profraw` and keep them in separate directories.

### 7.3 Ingest

Flags (`xenia-pgo ingest`, passed through the shell wrapper):

| Flag | Meaning |
|---|---|
| `--lang {cpp,rust}` | **required**; selects `llvm-profdata` and the LLVM-major check |
| `--input-dir DIR` | **required**; globs `*.profraw` (plus `*.proftext` with `--allow-proftext`) |
| `--output FILE.profdata` | **required** |
| `--llvm-profdata PATH` | override auto-detection (rust: rustc sysroot, `$RUSTUP_HOME`, `/workspace/toolchains/rustup`, `~/.rustup`; cpp: `$ANDROID_NDK_HOME`, `$ANDROID_NDK_ROOT`, `/workspace/toolchains/android-sdk/ndk/29.0.14206865`, …) |
| `--expected-llvm-major N` / `--expected-llvm-version X.Y.Z` | defaults to major **21** for both languages (ADR-0006); exact version optional (rust 21.1.8, cpp 21.0.0) |
| `--expected-symbols a,b,c` and `--min-symbol-match-ratio R` | fail when fewer than R (default 1.0) of the named functions appear in the merged data |
| `--verification-status {host_simulated,on_device_measured}` | **default `host_simulated`**; pass `on_device_measured` only for traces really collected on the Fold 7 |
| `--manifest FILE.json` | write the result JSON (`pgo-manifest.json`) |
| `--dry-run` | validate inputs, detect the tool, print the merge command; no merge |

```bash
# 0) which tools will be used
cd tools/data-pipeline && uv run xenia-pgo detect --lang rust && uv run xenia-pgo detect --lang cpp && cd ../..

# 1) dry run (validates .profraw magic, sizes, SHA-256, tool + LLVM major, prints merge_command)
scripts/pgo/ingest-profdata.sh --lang rust --input-dir ./pgo-raw/rust --output ./pgo-out/rust.profdata --dry-run

# 2) real merge + verification (Rust)
scripts/pgo/ingest-profdata.sh --lang rust --input-dir ./pgo-raw/rust --output ./pgo-out/rust.profdata \
  --expected-llvm-major 21 --expected-symbols <hot_fn_1>,<hot_fn_2> --verification-status on_device_measured \
  --manifest ./pgo-out/rust-pgo-manifest.json

# 3) C++ (NDK r29 llvm-profdata, LLVM 21.0.0)
scripts/pgo/ingest-profdata.sh --lang cpp --input-dir ./pgo-raw/cpp --output ./pgo-out/cpp.profdata \
  --expected-llvm-major 21 --verification-status on_device_measured --manifest ./pgo-out/cpp-pgo-manifest.json
```

Verified outputs on this box (host detection): rust → `…/rustup/toolchains/1.94.1-x86_64-unknown-linux-gnu/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-profdata` (LLVM **21.1.8**); cpp → `/workspace/toolchains/android-sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-profdata` (LLVM **21.0.0**).

### 7.4 Verify the result

| Check | Healthy | Failure (exit 1, message on stderr as `error: …`) |
|---|---|---|
| Input header | each file starts with the LLVM raw-profile magic (`\x81rforpl\xff` 64-bit LE) | "Invalid LLVM .profraw magic", "Profile input is empty (0 bytes)" |
| Tool + LLVM | tool found, major 21 | "Could not locate llvm-profdata…", "Incompatible LLVM major version…" |
| Merge | `llvm-profdata merge --failure-mode=any` succeeds | "llvm-profdata merge failed (exit N)" (any corrupt input fails the whole merge) |
| Content | `summary.total_functions > 0`, `max_function_count > 0`, `total_count > 0` | "Merged .profdata contains 0 functions", "zero execution counts" |
| Symbols | `matched_expected_symbols` covers the ratio | "Expected symbol coverage … < required …; missing: […]" |
| Provenance | result JSON `verification_status`, `output_sha256`, `input_files[].sha256` | — |

Extra manual check: `"$LLVM_PROFDATA" show --counts --all-functions ./pgo-out/rust.profdata | head`. Archive the manifest, the inputs' SHA-256 and the APK SHA-256 that produced the traces; a profile is only valid for the exact source/LLVM it was collected from. The Rust `.profdata` is consumed by `-PxeniaPgo=use -PxeniaPgoProfile=<file.profdata>`, where a relative path is resolved against the repository root. A PGO speedup is measured with the same `compare` gate (baseline = same commit without PGO). **Until that happens every PGO benefit stays "unverified on device".**

## 8. Findings from grounding (for Engineering Director)

| ID | Finding | Impact |
|---|---|---|
| F-2 | Exported `telemetry.json` session metadata is default/synthetic (`device_model`, `verification_status`, `driver_status`, `driver_sha256`, `audio_mode`). | Provenance must be annotated by hand (section 3.3); consider populating from `Build.MODEL` and the driver registry. |
| F-7 | `xe_rt_on_frame_presented` still hard-codes `io_read_stalls_delta` to 0 and fills no GMEM, FBO or JIT counter. Shader stalls, pipeline-cache hits and audio underruns are now filled from the Vulkan pipeline cache and `xe_audio_get_stats`. | I/O, GMEM, FBO and JIT alerts stay inert. Shader-stall, pipeline-cache and audio-underrun alerts can use the live counters. |
| F-8 | The 4096-slot ring drops *new* records when full and is drained only by export. | A session longer than about 34 minutes (derived at two records per second) is truncated unless exported in between. |
| F-6 | PGO instruments the Rust runtime only (`-PxeniaPgo=generate`); the C++ core has no instrumented build. | The C++ hot paths cannot be profiled. No profile has been collected on a device. |
| F-1 / F-3 / F-4 | See the sideload procedure, section 8 (bundled Turnip package refused; inert metrics; no logcat tags). | Driver comparisons and GMEM observability are limited. |
