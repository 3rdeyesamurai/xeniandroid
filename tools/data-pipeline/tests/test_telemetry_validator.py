"""Tests for telemetry_ring.schema.json validator."""

from __future__ import annotations

import copy
import json
from pathlib import Path

import pytest

from xenia_data.telemetry.cli import main as telemetry_main
from xenia_data.telemetry.validator import validate_telemetry_document, validate_telemetry_file

REPO_ROOT = Path(__file__).resolve().parents[3]
FIXTURES_DIR = Path(__file__).resolve().parent.parent / "fixtures"
SAMPLE_EXPORT = (
    REPO_ROOT / "docs" / "architecture" / "contracts" / "examples" / "telemetry-export.sample.json"
)


def test_contract_sample_export_passes_validation() -> None:
    res = validate_telemetry_file(SAMPLE_EXPORT)
    assert res.valid, res.errors


def test_all_synthetic_json_fixtures_pass_validation() -> None:
    for name in ("healthy_60fps.json", "thermal_throttled.json", "gmem_thrash_regression.json"):
        res = validate_telemetry_file(FIXTURES_DIR / name)
        assert res.valid, f"{name}: {res.errors}"


def test_schema_rejects_extra_property_and_bad_title_id() -> None:
    doc = json.loads(SAMPLE_EXPORT.read_text(encoding="utf-8"))
    bad = copy.deepcopy(doc)
    bad["session"]["title_id"] = "not-hex"
    bad["records"][0]["unexpected_field"] = 123
    res = validate_telemetry_document(bad)
    assert not res.valid
    assert any("title_id" in e for e in res.errors)
    assert any("unexpected_field" in e for e in res.errors)


def test_semantic_summary_mismatch_caught() -> None:
    doc = json.loads(SAMPLE_EXPORT.read_text(encoding="utf-8"))
    doc["summary"]["frame_count"] = 999
    res = validate_telemetry_document(doc, strict_summary_consistency=True)
    assert not res.valid
    assert any("frame_count" in e for e in res.errors)


def test_cli_validate_command() -> None:
    rc = telemetry_main(["validate", str(SAMPLE_EXPORT)])
    assert rc == 0


@pytest.mark.parametrize("bad_flags", [-1, 256, 999, "7", None])
def test_schema_rejects_invalid_flags(bad_flags: object) -> None:
    doc = json.loads(SAMPLE_EXPORT.read_text(encoding="utf-8"))
    bad = copy.deepcopy(doc)
    bad["records"][0]["flags"] = bad_flags
    res = validate_telemetry_document(bad)
    assert not res.valid
    assert any("flags" in e for e in res.errors), res.errors


def test_schema_rejects_missing_flags() -> None:
    doc = json.loads(SAMPLE_EXPORT.read_text(encoding="utf-8"))
    bad = copy.deepcopy(doc)
    del bad["records"][0]["flags"]
    res = validate_telemetry_document(bad)
    assert not res.valid
    assert any("flags" in e for e in res.errors), res.errors
