"""Benchmark & regression report generator for Xenia Fold 7 telemetry exports."""

from __future__ import annotations

import math
import statistics
from dataclasses import asdict, dataclass
from typing import Any


def _percentile(sorted_values: list[float], pct: float) -> float:
    if not sorted_values:
        return 0.0
    if len(sorted_values) == 1:
        return sorted_values[0]
    k = (len(sorted_values) - 1) * (pct / 100.0)
    lo = int(k)
    hi = min(lo + 1, len(sorted_values) - 1)
    frac = k - lo
    return sorted_values[lo] + frac * (sorted_values[hi] - sorted_values[lo])


def _low_percentile_fps(sorted_frame_times_ms: list[float], tail_fraction: float) -> float:
    """Compute 1% low or 0.1% low FPS from the slowest tail_fraction of frame times."""
    if not sorted_frame_times_ms:
        return 0.0
    n = len(sorted_frame_times_ms)
    tail_count = max(1, math.ceil(n * tail_fraction))
    slowest = sorted_frame_times_ms[-tail_count:]
    mean_slow_ms = sum(slowest) / len(slowest)
    return round(1000.0 / mean_slow_ms, 2) if mean_slow_ms > 0 else 0.0


@dataclass(frozen=True, slots=True)
class FpsMetrics:
    mean: float
    median: float
    min: float
    max: float
    low_1pct: float
    low_0_1pct: float


@dataclass(frozen=True, slots=True)
class FramePacingMetrics:
    p50_ms: float
    p95_ms: float
    p99_ms: float
    max_ms: float
    hitch_count: int
    severe_hitch_count: int
    stutter_ratio: float
    hitch_threshold_ms: float


@dataclass(frozen=True, slots=True)
class ThermalMetrics:
    peak_tier: int
    mean_headroom: float
    max_headroom: float
    transitions: list[dict[str, Any]]
    transition_count: int
    time_in_tier_ms: dict[str, float]
    time_in_tier_pct: dict[str, float]
    adpf_target_fps_changes: int


@dataclass(frozen=True, slots=True)
class GpuCounterMetrics:
    gmem_loads_total: int
    gmem_stores_total: int
    gmem_loads_per_frame_mean: float
    gmem_stores_per_frame_mean: float
    gmem_ops_per_frame_mean: float
    fbo_switches_total: int
    fbo_switches_per_frame_mean: float
    fbo_switches_max: int
    shader_stalls_total: int
    tu_debug_sysmem: bool


@dataclass(frozen=True, slots=True)
class JitAndCacheMetrics:
    jit_cache_min_kib: int
    jit_cache_mean_kib: float
    jit_cache_max_kib: int
    jit_cache_capacity_kib: int
    jit_peak_occupancy_pct: float
    jit_compilation_events: int
    jit_eviction_events: int
    pipeline_cache_hit_rate_mean: float
    pipeline_cache_hit_rate_min: float


@dataclass(frozen=True, slots=True)
class BenchmarkReport:
    schema_version: str
    title_id: str
    device_model: str
    verification_status: str
    driver_name: str
    frame_count: int
    record_count: int
    dropped_records: int
    audio_underruns_total: int
    io_read_stalls_total: int
    fps: FpsMetrics
    frame_pacing: FramePacingMetrics
    thermal: ThermalMetrics
    gpu: GpuCounterMetrics
    jit_cache: JitAndCacheMetrics

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)


def generate_report(
    document: dict[str, Any],
    *,
    hitch_multiplier: float = 1.5,
    severe_hitch_ms: float = 50.0,
    jit_cache_capacity_kib: int = 65536,
) -> BenchmarkReport:
    """Compute a complete benchmark report from a validated telemetry_ring JSON export."""
    session = document["session"]
    summary = document["summary"]
    records: list[dict[str, Any]] = document["records"]
    frame_records = [r for r in records if r["record_kind"] == "frame"]

    frame_times_ms = [r["frame_time_us"] / 1000.0 for r in frame_records if r["frame_time_us"] > 0]
    sorted_ft = sorted(frame_times_ms)

    if sorted_ft:
        mean_ft = sum(sorted_ft) / len(sorted_ft)
        median_ft = statistics.median(sorted_ft)
        fps_values = [1000.0 / ft for ft in sorted_ft]
        fps = FpsMetrics(
            mean=round(1000.0 / mean_ft, 2),
            median=round(1000.0 / median_ft, 2),
            min=round(min(fps_values), 2),
            max=round(max(fps_values), 2),
            low_1pct=_low_percentile_fps(sorted_ft, 0.01),
            low_0_1pct=_low_percentile_fps(sorted_ft, 0.001),
        )
        # Dynamic hitch threshold relative to each frame's ADPF target FPS budget
        hitch_count = 0
        severe_hitch_count = 0
        budget_samples: list[float] = []
        for r in frame_records:
            ft_ms = r["frame_time_us"] / 1000.0
            target_fps = max(1, int(r["adpf_target_fps"]))
            budget_ms = (1000.0 / target_fps) * hitch_multiplier
            budget_samples.append(budget_ms)
            if ft_ms > budget_ms:
                hitch_count += 1
            if ft_ms > severe_hitch_ms:
                severe_hitch_count += 1
        pacing = FramePacingMetrics(
            p50_ms=round(_percentile(sorted_ft, 50.0), 3),
            p95_ms=round(_percentile(sorted_ft, 95.0), 3),
            p99_ms=round(_percentile(sorted_ft, 99.0), 3),
            max_ms=round(sorted_ft[-1], 3),
            hitch_count=hitch_count,
            severe_hitch_count=severe_hitch_count,
            stutter_ratio=round(hitch_count / len(frame_records), 4),
            hitch_threshold_ms=round(statistics.median(budget_samples), 2),
        )
    else:
        fps = FpsMetrics(0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
        pacing = FramePacingMetrics(0.0, 0.0, 0.0, 0.0, 0, 0, 0.0, 0.0)

    # Thermal tier transitions and time-in-tier
    transitions: list[dict[str, Any]] = []
    time_in_tier_ms: dict[str, float] = {"0": 0.0, "1": 0.0, "2": 0.0}
    adpf_target_changes = 0
    prev_tier: int | None = None
    prev_target_fps: int | None = None
    prev_ts_ns: int | None = None

    for rec in records:
        tier = int(rec["thermal_tier"])
        ts_ns = int(rec["timestamp_ns"])
        target_fps = int(rec["adpf_target_fps"])

        if prev_ts_ns is not None and ts_ns >= prev_ts_ns:
            delta_ms = (ts_ns - prev_ts_ns) / 1_000_000.0
            key = str(prev_tier if prev_tier is not None else tier)
            time_in_tier_ms[key] = time_in_tier_ms.get(key, 0.0) + delta_ms
        elif rec["frame_time_us"] > 0:
            time_in_tier_ms[str(tier)] = time_in_tier_ms.get(str(tier), 0.0) + (
                rec["frame_time_us"] / 1000.0
            )

        if prev_tier is not None and tier != prev_tier:
            transitions.append(
                {
                    "timestamp_ns": ts_ns,
                    "frame_index": int(rec["frame_index"]),
                    "from_tier": prev_tier,
                    "to_tier": tier,
                    "thermal_headroom": float(rec["thermal_headroom"]),
                }
            )
        if prev_target_fps is not None and target_fps != prev_target_fps:
            adpf_target_changes += 1

        prev_tier = tier
        prev_target_fps = target_fps
        prev_ts_ns = ts_ns

    total_tier_ms = sum(time_in_tier_ms.values())
    time_in_tier_ms_rounded = {k: round(v, 2) for k, v in time_in_tier_ms.items()}
    time_in_tier_pct = {
        k: round((v / total_tier_ms) * 100.0, 2) if total_tier_ms > 0 else 0.0
        for k, v in time_in_tier_ms.items()
    }
    headrooms = [float(r["thermal_headroom"]) for r in records]
    thermal = ThermalMetrics(
        peak_tier=max((int(r["thermal_tier"]) for r in records), default=0),
        mean_headroom=round(sum(headrooms) / len(headrooms), 3) if headrooms else 0.0,
        max_headroom=round(max(headrooms), 3) if headrooms else 0.0,
        transitions=transitions,
        transition_count=len(transitions),
        time_in_tier_ms=time_in_tier_ms_rounded,
        time_in_tier_pct=time_in_tier_pct,
        adpf_target_fps_changes=adpf_target_changes,
    )

    # GMEM / FBO counters
    n_frames = len(frame_records)
    gmem_loads_total = sum(int(r["gmem_loads"]) for r in frame_records)
    gmem_stores_total = sum(int(r["gmem_stores"]) for r in frame_records)
    fbo_switches_total = sum(int(r["fbo_switches"]) for r in frame_records)
    gpu = GpuCounterMetrics(
        gmem_loads_total=gmem_loads_total,
        gmem_stores_total=gmem_stores_total,
        gmem_loads_per_frame_mean=round(gmem_loads_total / n_frames, 2) if n_frames else 0.0,
        gmem_stores_per_frame_mean=round(gmem_stores_total / n_frames, 2) if n_frames else 0.0,
        gmem_ops_per_frame_mean=(
            round((gmem_loads_total + gmem_stores_total) / n_frames, 2) if n_frames else 0.0
        ),
        fbo_switches_total=fbo_switches_total,
        fbo_switches_per_frame_mean=round(fbo_switches_total / n_frames, 2) if n_frames else 0.0,
        fbo_switches_max=max((int(r["fbo_switches"]) for r in frame_records), default=0),
        shader_stalls_total=sum(int(r["shader_stalls"]) for r in records),
        tu_debug_sysmem=bool(session["tu_debug_sysmem"]),
    )

    # JIT cache pressure & pipeline cache hit rate
    jit_vals = [int(r["jit_cache_used_kib"]) for r in records]
    jit_compilations = 0
    jit_evictions = 0
    for i in range(1, len(jit_vals)):
        if jit_vals[i] > jit_vals[i - 1]:
            jit_compilations += 1
        elif jit_vals[i] < jit_vals[i - 1]:
            jit_evictions += 1

    hit_rates = [int(r["pipeline_cache_hit_permille"]) / 1000.0 for r in records]
    jit_max = max(jit_vals, default=0)
    jit_cache = JitAndCacheMetrics(
        jit_cache_min_kib=min(jit_vals, default=0),
        jit_cache_mean_kib=round(sum(jit_vals) / len(jit_vals), 1) if jit_vals else 0.0,
        jit_cache_max_kib=jit_max,
        jit_cache_capacity_kib=jit_cache_capacity_kib,
        jit_peak_occupancy_pct=(
            round((jit_max / jit_cache_capacity_kib) * 100.0, 2)
            if jit_cache_capacity_kib > 0
            else 0.0
        ),
        jit_compilation_events=jit_compilations,
        jit_eviction_events=jit_evictions,
        pipeline_cache_hit_rate_mean=(
            round(sum(hit_rates) / len(hit_rates), 4) if hit_rates else 0.0
        ),
        pipeline_cache_hit_rate_min=round(min(hit_rates), 4) if hit_rates else 0.0,
    )

    return BenchmarkReport(
        schema_version=str(document["schema_version"]),
        title_id=str(session["title_id"]),
        device_model=str(session["device_model"]),
        verification_status=str(session["verification_status"]),
        driver_name=str(session["driver_name"]),
        frame_count=n_frames,
        record_count=len(records),
        dropped_records=int(summary["dropped_records"]),
        audio_underruns_total=sum(int(r["audio_underruns_delta"]) for r in records),
        io_read_stalls_total=sum(int(r["io_read_stalls_delta"]) for r in records),
        fps=fps,
        frame_pacing=pacing,
        thermal=thermal,
        gpu=gpu,
        jit_cache=jit_cache,
    )


@dataclass(frozen=True, slots=True)
class RegressionThresholds:
    max_median_fps_drop_pct: float = 5.0
    max_low_1pct_fps_drop_pct: float = 10.0
    max_p95_frame_time_increase_pct: float = 10.0
    max_p99_frame_time_increase_pct: float = 15.0
    max_hitch_count_increase: int = 3
    max_thermal_tier_increase: int = 0
    max_gmem_ops_per_frame_increase_pct: float = 20.0
    max_shader_stalls_increase: int = 2
    max_audio_underruns_increase: int = 0
    max_jit_evictions_increase: int = 2


@dataclass(frozen=True, slots=True)
class RegressionFinding:
    metric: str
    baseline: float | int
    candidate: float | int
    delta_description: str
    threshold: str
    severity: str = "regression"


@dataclass(frozen=True, slots=True)
class ComparisonResult:
    passed: bool
    baseline_title_id: str
    candidate_title_id: str
    verification_status: str
    findings: tuple[RegressionFinding, ...]
    baseline: BenchmarkReport
    candidate: BenchmarkReport

    def to_dict(self) -> dict[str, Any]:
        return {
            "passed": self.passed,
            "baseline_title_id": self.baseline_title_id,
            "candidate_title_id": self.candidate_title_id,
            "verification_status": self.verification_status,
            "regression_count": len(self.findings),
            "findings": [asdict(f) for f in self.findings],
            "baseline": self.baseline.to_dict(),
            "candidate": self.candidate.to_dict(),
        }


def _pct_change(baseline: float, candidate: float) -> float:
    if baseline <= 0.0:
        return 0.0 if candidate <= 0.0 else 100.0
    return ((candidate - baseline) / baseline) * 100.0


def compare_reports(
    baseline: BenchmarkReport,
    candidate: BenchmarkReport,
    thresholds: RegressionThresholds | None = None,
) -> ComparisonResult:
    """Compare candidate benchmark report against baseline and flag regressions."""
    t = thresholds or RegressionThresholds()
    findings: list[RegressionFinding] = []

    fps_drop_pct = -_pct_change(baseline.fps.median, candidate.fps.median)
    if fps_drop_pct > t.max_median_fps_drop_pct:
        findings.append(
            RegressionFinding(
                metric="fps.median",
                baseline=baseline.fps.median,
                candidate=candidate.fps.median,
                delta_description=f"-{fps_drop_pct:.2f}%",
                threshold=f"<= {t.max_median_fps_drop_pct:.1f}% drop",
            )
        )

    low1_drop_pct = -_pct_change(baseline.fps.low_1pct, candidate.fps.low_1pct)
    if low1_drop_pct > t.max_low_1pct_fps_drop_pct:
        findings.append(
            RegressionFinding(
                metric="fps.low_1pct",
                baseline=baseline.fps.low_1pct,
                candidate=candidate.fps.low_1pct,
                delta_description=f"-{low1_drop_pct:.2f}%",
                threshold=f"<= {t.max_low_1pct_fps_drop_pct:.1f}% drop",
            )
        )

    p95_inc_pct = _pct_change(baseline.frame_pacing.p95_ms, candidate.frame_pacing.p95_ms)
    if p95_inc_pct > t.max_p95_frame_time_increase_pct:
        findings.append(
            RegressionFinding(
                metric="frame_pacing.p95_ms",
                baseline=baseline.frame_pacing.p95_ms,
                candidate=candidate.frame_pacing.p95_ms,
                delta_description=f"+{p95_inc_pct:.2f}%",
                threshold=f"<= +{t.max_p95_frame_time_increase_pct:.1f}%",
            )
        )

    p99_inc_pct = _pct_change(baseline.frame_pacing.p99_ms, candidate.frame_pacing.p99_ms)
    if p99_inc_pct > t.max_p99_frame_time_increase_pct:
        findings.append(
            RegressionFinding(
                metric="frame_pacing.p99_ms",
                baseline=baseline.frame_pacing.p99_ms,
                candidate=candidate.frame_pacing.p99_ms,
                delta_description=f"+{p99_inc_pct:.2f}%",
                threshold=f"<= +{t.max_p99_frame_time_increase_pct:.1f}%",
            )
        )

    hitch_delta = candidate.frame_pacing.hitch_count - baseline.frame_pacing.hitch_count
    if hitch_delta > t.max_hitch_count_increase:
        findings.append(
            RegressionFinding(
                metric="frame_pacing.hitch_count",
                baseline=baseline.frame_pacing.hitch_count,
                candidate=candidate.frame_pacing.hitch_count,
                delta_description=f"+{hitch_delta}",
                threshold=f"<= +{t.max_hitch_count_increase}",
            )
        )

    tier_delta = candidate.thermal.peak_tier - baseline.thermal.peak_tier
    if tier_delta > t.max_thermal_tier_increase:
        findings.append(
            RegressionFinding(
                metric="thermal.peak_tier",
                baseline=baseline.thermal.peak_tier,
                candidate=candidate.thermal.peak_tier,
                delta_description=f"+{tier_delta}",
                threshold=f"<= +{t.max_thermal_tier_increase}",
            )
        )

    gmem_inc_pct = _pct_change(
        baseline.gpu.gmem_ops_per_frame_mean,
        candidate.gpu.gmem_ops_per_frame_mean,
    )
    if gmem_inc_pct > t.max_gmem_ops_per_frame_increase_pct:
        findings.append(
            RegressionFinding(
                metric="gpu.gmem_ops_per_frame_mean",
                baseline=baseline.gpu.gmem_ops_per_frame_mean,
                candidate=candidate.gpu.gmem_ops_per_frame_mean,
                delta_description=f"+{gmem_inc_pct:.2f}%",
                threshold=f"<= +{t.max_gmem_ops_per_frame_increase_pct:.1f}%",
            )
        )

    stall_delta = candidate.gpu.shader_stalls_total - baseline.gpu.shader_stalls_total
    if stall_delta > t.max_shader_stalls_increase:
        findings.append(
            RegressionFinding(
                metric="gpu.shader_stalls_total",
                baseline=baseline.gpu.shader_stalls_total,
                candidate=candidate.gpu.shader_stalls_total,
                delta_description=f"+{stall_delta}",
                threshold=f"<= +{t.max_shader_stalls_increase}",
            )
        )

    audio_delta = candidate.audio_underruns_total - baseline.audio_underruns_total
    if audio_delta > t.max_audio_underruns_increase:
        findings.append(
            RegressionFinding(
                metric="audio_underruns_total",
                baseline=baseline.audio_underruns_total,
                candidate=candidate.audio_underruns_total,
                delta_description=f"+{audio_delta}",
                threshold=f"<= +{t.max_audio_underruns_increase}",
            )
        )

    evict_delta = candidate.jit_cache.jit_eviction_events - baseline.jit_cache.jit_eviction_events
    if evict_delta > t.max_jit_evictions_increase:
        findings.append(
            RegressionFinding(
                metric="jit_cache.jit_eviction_events",
                baseline=baseline.jit_cache.jit_eviction_events,
                candidate=candidate.jit_cache.jit_eviction_events,
                delta_description=f"+{evict_delta}",
                threshold=f"<= +{t.max_jit_evictions_increase}",
            )
        )

    status = (
        "on_device_measured"
        if (
            baseline.verification_status == "on_device_measured"
            and candidate.verification_status == "on_device_measured"
        )
        else "host_simulated"
    )
    return ComparisonResult(
        passed=len(findings) == 0,
        baseline_title_id=baseline.title_id,
        candidate_title_id=candidate.title_id,
        verification_status=status,
        findings=tuple(findings),
        baseline=baseline,
        candidate=candidate,
    )


def render_report_markdown(report: BenchmarkReport) -> str:
    """Render a single BenchmarkReport as human-readable Markdown."""
    lines = [
        f"# Xenia Fold 7 Telemetry Report — Title {report.title_id}",
        "",
        f"- **Verification Status:** {report.verification_status}",
        f"- **Device:** {report.device_model}",
        f"- **Driver:** {report.driver_name} (TU_DEBUG=sysmem: {report.gpu.tu_debug_sysmem})",
        f"- **Frames / Records / Dropped:** {report.frame_count} / {report.record_count} / "
        f"{report.dropped_records}",
        "",
        "## Frame Rate & Pacing",
        "| Metric | Value |",
        "|---|---:|",
        f"| Mean FPS | {report.fps.mean:.2f} |",
        f"| Median FPS | {report.fps.median:.2f} |",
        f"| Min / Max FPS | {report.fps.min:.2f} / {report.fps.max:.2f} |",
        f"| 1% Low FPS | {report.fps.low_1pct:.2f} |",
        f"| 0.1% Low FPS | {report.fps.low_0_1pct:.2f} |",
        f"| Frame Time p50 / p95 / p99 (ms) | {report.frame_pacing.p50_ms:.2f} / "
        f"{report.frame_pacing.p95_ms:.2f} / {report.frame_pacing.p99_ms:.2f} |",
        f"| Hitches / Severe (>50 ms) | {report.frame_pacing.hitch_count} / "
        f"{report.frame_pacing.severe_hitch_count} |",
        f"| Stutter Ratio | {report.frame_pacing.stutter_ratio * 100:.2f}% |",
        "",
        "## ADPF Thermal & GPU (GMEM / FBO) Counters",
        "| Metric | Value |",
        "|---|---:|",
        f"| Peak Thermal Tier | T{report.thermal.peak_tier} |",
        f"| Thermal Transitions | {report.thermal.transition_count} |",
        f"| Time in T0 / T1 / T2 (%) | {report.thermal.time_in_tier_pct['0']:.1f}% / "
        f"{report.thermal.time_in_tier_pct['1']:.1f}% / "
        f"{report.thermal.time_in_tier_pct['2']:.1f}% |",
        f"| Mean / Max Headroom | {report.thermal.mean_headroom:.3f} / "
        f"{report.thermal.max_headroom:.3f} |",
        f"| GMEM Loads / Stores per Frame | {report.gpu.gmem_loads_per_frame_mean:.2f} / "
        f"{report.gpu.gmem_stores_per_frame_mean:.2f} |",
        f"| FBO Switches per Frame (Max) | {report.gpu.fbo_switches_per_frame_mean:.2f} "
        f"({report.gpu.fbo_switches_max}) |",
        f"| Shader Compile Stalls | {report.gpu.shader_stalls_total} |",
        f"| Audio Underruns / I/O Stalls | {report.audio_underruns_total} / "
        f"{report.io_read_stalls_total} |",
        "",
        "## JIT & Pipeline Cache Pressure",
        "| Metric | Value |",
        "|---|---:|",
        f"| JIT Cache Used (Min / Mean / Max KiB) | {report.jit_cache.jit_cache_min_kib} / "
        f"{report.jit_cache.jit_cache_mean_kib:.1f} / {report.jit_cache.jit_cache_max_kib} |",
        f"| JIT Peak Occupancy | {report.jit_cache.jit_peak_occupancy_pct:.2f}% "
        f"(of {report.jit_cache.jit_cache_capacity_kib} KiB) |",
        f"| JIT Compilations / Evictions | {report.jit_cache.jit_compilation_events} / "
        f"{report.jit_cache.jit_eviction_events} |",
        f"| Pipeline Cache Hit Rate (Mean / Min) | "
        f"{report.jit_cache.pipeline_cache_hit_rate_mean * 100:.2f}% / "
        f"{report.jit_cache.pipeline_cache_hit_rate_min * 100:.2f}% |",
        "",
    ]
    return "\n".join(lines)


def render_comparison_markdown(result: ComparisonResult) -> str:
    """Render a baseline-vs-candidate regression report as Markdown."""
    status_badge = "PASS" if result.passed else "REGRESSION DETECTED"
    lines = [
        f"# Xenia Fold 7 Regression Comparison — {status_badge}",
        "",
        f"- **Verification Status:** {result.verification_status}",
        f"- **Baseline Title:** {result.baseline_title_id} | "
        f"**Candidate Title:** {result.candidate_title_id}",
        "",
        "## Key Metrics Comparison",
        "| Metric | Baseline | Candidate |",
        "|---|---:|---:|",
        f"| Median FPS | {result.baseline.fps.median:.2f} | {result.candidate.fps.median:.2f} |",
        f"| 1% Low FPS | {result.baseline.fps.low_1pct:.2f} | "
        f"{result.candidate.fps.low_1pct:.2f} |",
        f"| 0.1% Low FPS | {result.baseline.fps.low_0_1pct:.2f} | "
        f"{result.candidate.fps.low_0_1pct:.2f} |",
        f"| Frame Time p95 (ms) | {result.baseline.frame_pacing.p95_ms:.2f} | "
        f"{result.candidate.frame_pacing.p95_ms:.2f} |",
        f"| Frame Time p99 (ms) | {result.baseline.frame_pacing.p99_ms:.2f} | "
        f"{result.candidate.frame_pacing.p99_ms:.2f} |",
        f"| Hitch Count | {result.baseline.frame_pacing.hitch_count} | "
        f"{result.candidate.frame_pacing.hitch_count} |",
        f"| Peak Thermal Tier | T{result.baseline.thermal.peak_tier} | "
        f"T{result.candidate.thermal.peak_tier} |",
        f"| GMEM Ops/Frame | {result.baseline.gpu.gmem_ops_per_frame_mean:.2f} | "
        f"{result.candidate.gpu.gmem_ops_per_frame_mean:.2f} |",
        f"| Shader Stalls | {result.baseline.gpu.shader_stalls_total} | "
        f"{result.candidate.gpu.shader_stalls_total} |",
        f"| JIT Evictions | {result.baseline.jit_cache.jit_eviction_events} | "
        f"{result.candidate.jit_cache.jit_eviction_events} |",
        "",
    ]
    if result.findings:
        lines.extend(
            [
                "## Regressions Triggered",
                "| Metric | Baseline | Candidate | Delta | Threshold |",
                "|---|---:|---:|---:|---|",
            ]
        )
        for f in result.findings:
            lines.append(
                f"| {f.metric} | {f.baseline} | {f.candidate} | "
                f"{f.delta_description} | {f.threshold} |"
            )
        lines.append("")
    else:
        lines.append("No regressions exceeded configured thresholds.\n")
    return "\n".join(lines)
