"""Tests for benchmark & regression report generator and CLI."""

from __future__ import annotations

import json
from pathlib import Path

from xenia_data.telemetry.cli import main as telemetry_main
from xenia_data.telemetry.report import (
    compare_reports,
    generate_report,
    render_comparison_markdown,
    render_report_markdown,
)

FIXTURES_DIR = Path(__file__).resolve().parent.parent / "fixtures"


def _load(name: str) -> dict[str, object]:
    return json.loads((FIXTURES_DIR / name).read_text(encoding="utf-8"))  # type: ignore[no-any-return]


def test_healthy_60fps_report_metrics() -> None:
    report = generate_report(_load("healthy_60fps.json"))
    assert report.frame_count == 120
    assert 59.0 <= report.fps.median <= 61.0
    assert 58.0 <= report.fps.low_1pct <= 61.0
    assert report.frame_pacing.hitch_count == 0
    assert report.thermal.peak_tier == 0
    assert report.thermal.transition_count == 0
    assert report.gpu.gmem_ops_per_frame_mean == 4.0
    assert report.jit_cache.jit_eviction_events == 0
    assert report.jit_cache.jit_compilation_events > 0
    md = render_report_markdown(report)
    assert "Xenia Fold 7 Telemetry Report" in md
    assert "1% Low FPS" in md


def test_thermal_throttled_transitions_and_time_in_tier() -> None:
    report = generate_report(_load("thermal_throttled.json"))
    assert report.thermal.peak_tier == 2
    assert report.thermal.transition_count == 3  # 0->1, 1->2, 2->1
    assert [(t["from_tier"], t["to_tier"]) for t in report.thermal.transitions] == [
        (0, 1),
        (1, 2),
        (2, 1),
    ]
    assert report.thermal.time_in_tier_pct["0"] > 0
    assert report.thermal.time_in_tier_pct["1"] > 0
    assert report.thermal.time_in_tier_pct["2"] > 0
    assert report.thermal.adpf_target_fps_changes == 3


def test_regression_comparison_detects_gmem_thrash_and_exits_nonzero(tmp_path: Path) -> None:
    base = generate_report(_load("healthy_60fps.json"))
    cand = generate_report(_load("gmem_thrash_regression.json"))
    cmp_res = compare_reports(base, cand)
    assert not cmp_res.passed
    metrics = {f.metric for f in cmp_res.findings}
    assert "fps.median" in metrics
    assert "fps.low_1pct" in metrics
    assert "frame_pacing.hitch_count" in metrics
    assert "thermal.peak_tier" in metrics
    assert "gpu.gmem_ops_per_frame_mean" in metrics
    assert "jit_cache.jit_eviction_events" in metrics

    md = render_comparison_markdown(cmp_res)
    assert "REGRESSION DETECTED" in md

    json_out = tmp_path / "cmp.json"
    md_out = tmp_path / "cmp.md"
    rc = telemetry_main(
        [
            "compare",
            str(FIXTURES_DIR / "healthy_60fps.json"),
            str(FIXTURES_DIR / "gmem_thrash_regression.json"),
            "--json-out",
            str(json_out),
            "--md-out",
            str(md_out),
        ]
    )
    assert rc == 1
    assert json.loads(json_out.read_text(encoding="utf-8"))["passed"] is False
    assert "REGRESSION DETECTED" in md_out.read_text(encoding="utf-8")


def test_self_comparison_passes_with_zero_exit(tmp_path: Path) -> None:
    rc = telemetry_main(
        [
            "compare",
            str(FIXTURES_DIR / "healthy_60fps.json"),
            str(FIXTURES_DIR / "healthy_60fps.json"),
            "--json-out",
            str(tmp_path / "ok.json"),
        ]
    )
    assert rc == 0
