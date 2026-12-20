"""Schema and semantic validator for telemetry_ring JSON exports."""

from __future__ import annotations

import json
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from jsonschema import Draft202012Validator


def default_telemetry_schema_path() -> Path:
    """Locate docs/architecture/contracts/telemetry_ring.schema.json from repo root."""
    here = Path(__file__).resolve()
    for parent in here.parents:
        candidate = parent / "docs" / "architecture" / "contracts" / "telemetry_ring.schema.json"
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(
        "Could not locate docs/architecture/contracts/telemetry_ring.schema.json"
    )


@dataclass(frozen=True, slots=True)
class TelemetryValidationResult:
    valid: bool
    errors: tuple[str, ...] = field(default_factory=tuple)
    warnings: tuple[str, ...] = field(default_factory=tuple)


def validate_telemetry_document(
    document: dict[str, Any],
    *,
    schema_path: Path | None = None,
    strict_summary_consistency: bool = True,
) -> TelemetryValidationResult:
    """Validate a telemetry export dict against telemetry_ring.schema.json + semantic rules."""
    resolved_schema = schema_path or default_telemetry_schema_path()
    schema = json.loads(resolved_schema.read_text(encoding="utf-8"))
    validator = Draft202012Validator(schema)

    errors: list[str] = []
    warnings: list[str] = []

    for err in sorted(validator.iter_errors(document), key=lambda e: list(e.absolute_path)):
        path = ".".join(str(p) for p in err.absolute_path) or "<root>"
        errors.append(f"schema:{path}: {err.message}")

    if not errors:
        records = document.get("records", [])
        summary = document.get("summary", {})

        # Monotonic timestamp check
        prev_ts: int | None = None
        for idx, rec in enumerate(records):
            ts = int(rec["timestamp_ns"])
            if prev_ts is not None and ts < prev_ts:
                warnings.append(
                    f"semantic:records[{idx}].timestamp_ns went backwards ({ts} < {prev_ts})"
                )
            prev_ts = ts

        if strict_summary_consistency:
            frame_records = [r for r in records if r["record_kind"] == "frame"]
            if summary.get("frame_count") != len(frame_records):
                errors.append(
                    f"semantic:summary.frame_count ({summary.get('frame_count')}) != "
                    f"count of 'frame' records ({len(frame_records)})"
                )
            expected_peak_tier = max((int(r["thermal_tier"]) for r in records), default=0)
            if summary.get("peak_thermal_tier") != expected_peak_tier:
                errors.append(
                    f"semantic:summary.peak_thermal_tier ({summary.get('peak_thermal_tier')}) != "
                    f"max record thermal_tier ({expected_peak_tier})"
                )
            expected_stalls = sum(int(r["shader_stalls"]) for r in records)
            if summary.get("shader_compile_stalls_total") != expected_stalls:
                errors.append(
                    f"semantic:summary.shader_compile_stalls_total "
                    f"({summary.get('shader_compile_stalls_total')}) != sum(shader_stalls) "
                    f"({expected_stalls})"
                )
            expected_underruns = sum(int(r["audio_underruns_delta"]) for r in records)
            if summary.get("audio_underruns_total") != expected_underruns:
                errors.append(
                    f"semantic:summary.audio_underruns_total "
                    f"({summary.get('audio_underruns_total')}) != sum(audio_underruns_delta) "
                    f"({expected_underruns})"
                )

    return TelemetryValidationResult(
        valid=len(errors) == 0,
        errors=tuple(errors),
        warnings=tuple(warnings),
    )


def validate_telemetry_file(
    path: Path,
    *,
    schema_path: Path | None = None,
    strict_summary_consistency: bool = True,
) -> TelemetryValidationResult:
    """Load and validate a telemetry JSON export file."""
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return TelemetryValidationResult(valid=False, errors=(f"io/json: {exc}",))
    if not isinstance(document, dict):
        return TelemetryValidationResult(
            valid=False,
            errors=("schema:<root>: top-level JSON value must be an object",),
        )
    return validate_telemetry_document(
        document,
        schema_path=schema_path,
        strict_summary_consistency=strict_summary_consistency,
    )
