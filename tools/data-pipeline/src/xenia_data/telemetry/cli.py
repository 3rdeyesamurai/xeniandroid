"""CLI entry point for xenia-telemetry."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from xenia_data.telemetry.binary import (
    SessionMetadata,
    TelemetryRingError,
    export_csv,
    export_json_document,
    export_jsonl,
    parse_ring_file,
)
from xenia_data.telemetry.report import (
    RegressionThresholds,
    compare_reports,
    generate_report,
    render_comparison_markdown,
    render_report_markdown,
)
from xenia_data.telemetry.validator import validate_telemetry_file


def _cmd_parse(args: argparse.Namespace) -> int:
    try:
        parsed = parse_ring_file(Path(args.input))
    except (OSError, TelemetryRingError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    if args.format == "jsonl":
        output_text = export_jsonl(parsed)
    elif args.format == "csv":
        output_text = export_csv(parsed)
    else:
        session = SessionMetadata(
            title_id=args.title_id,
            device_model=args.device_model,
            verification_status=args.verification_status,
        )
        doc = export_json_document(parsed, session=session)
        output_text = json.dumps(doc, indent=2) + "\n"

    if args.output:
        Path(args.output).write_text(output_text, encoding="utf-8")
    else:
        sys.stdout.write(output_text)
    return 0


def _cmd_validate(args: argparse.Namespace) -> int:
    schema_path = Path(args.schema) if args.schema else None
    result = validate_telemetry_file(
        Path(args.input),
        schema_path=schema_path,
        strict_summary_consistency=not args.no_strict_summary,
    )
    for w in result.warnings:
        print(f"warning: {w}", file=sys.stderr)
    if not result.valid:
        for e in result.errors:
            print(f"error: {e}", file=sys.stderr)
        return 1
    print(f"OK: {args.input} passed telemetry_ring.schema.json validation")
    return 0


def _cmd_report(args: argparse.Namespace) -> int:
    doc = json.loads(Path(args.input).read_text(encoding="utf-8"))
    report = generate_report(doc, jit_cache_capacity_kib=args.jit_capacity_kib)
    if args.json_out:
        Path(args.json_out).write_text(
            json.dumps(report.to_dict(), indent=2) + "\n", encoding="utf-8"
        )
    if args.md_out:
        Path(args.md_out).write_text(render_report_markdown(report), encoding="utf-8")
    if not args.json_out and not args.md_out:
        if args.format == "json":
            print(json.dumps(report.to_dict(), indent=2))
        else:
            print(render_report_markdown(report))
    return 0


def _cmd_compare(args: argparse.Namespace) -> int:
    base_doc = json.loads(Path(args.baseline).read_text(encoding="utf-8"))
    cand_doc = json.loads(Path(args.candidate).read_text(encoding="utf-8"))
    thresholds = RegressionThresholds(
        max_median_fps_drop_pct=args.max_fps_drop_pct,
        max_low_1pct_fps_drop_pct=args.max_low1_drop_pct,
        max_p95_frame_time_increase_pct=args.max_p95_inc_pct,
        max_p99_frame_time_increase_pct=args.max_p99_inc_pct,
        max_hitch_count_increase=args.max_hitch_inc,
        max_thermal_tier_increase=args.max_thermal_tier_inc,
        max_gmem_ops_per_frame_increase_pct=args.max_gmem_inc_pct,
    )
    result = compare_reports(
        generate_report(base_doc),
        generate_report(cand_doc),
        thresholds=thresholds,
    )
    if args.json_out:
        Path(args.json_out).write_text(
            json.dumps(result.to_dict(), indent=2) + "\n", encoding="utf-8"
        )
    if args.md_out:
        Path(args.md_out).write_text(render_comparison_markdown(result), encoding="utf-8")
    if not args.json_out and not args.md_out:
        if args.format == "json":
            print(json.dumps(result.to_dict(), indent=2))
        else:
            print(render_comparison_markdown(result))
    return 0 if result.passed else 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="xenia-telemetry",
        description="Xenia Fold 7 telemetry_ring parser, validator, and regression reporter",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_parse = sub.add_parser("parse", help="Parse binary telemetry_ring dump to JSON/JSONL/CSV")
    p_parse.add_argument("input", help="Path to binary telemetry_ring dump")
    p_parse.add_argument("-f", "--format", choices=["json", "jsonl", "csv"], default="json")
    p_parse.add_argument("-o", "--output", help="Output file path (stdout if omitted)")
    p_parse.add_argument("--title-id", default="544307D5")
    p_parse.add_argument("--device-model", default="host-ci-synthetic-runner")
    p_parse.add_argument(
        "--verification-status",
        choices=["host_simulated", "on_device_measured"],
        default="host_simulated",
    )
    p_parse.set_defaults(func=_cmd_parse)

    p_val = sub.add_parser("validate", help="Validate telemetry JSON against contract schema")
    p_val.add_argument("input", help="Path to telemetry JSON export")
    p_val.add_argument("--schema", help="Override path to telemetry_ring.schema.json")
    p_val.add_argument("--no-strict-summary", action="store_true")
    p_val.set_defaults(func=_cmd_validate)

    p_rep = sub.add_parser("report", help="Generate benchmark report from telemetry JSON")
    p_rep.add_argument("input", help="Path to telemetry JSON export")
    p_rep.add_argument("-f", "--format", choices=["markdown", "json"], default="markdown")
    p_rep.add_argument("--json-out", help="Write machine-readable JSON report to path")
    p_rep.add_argument("--md-out", help="Write human-readable Markdown report to path")
    p_rep.add_argument("--jit-capacity-kib", type=int, default=65536)
    p_rep.set_defaults(func=_cmd_report)

    p_cmp = sub.add_parser("compare", help="Compare candidate vs baseline telemetry JSON")
    p_cmp.add_argument("baseline", help="Path to baseline telemetry JSON")
    p_cmp.add_argument("candidate", help="Path to candidate telemetry JSON")
    p_cmp.add_argument("-f", "--format", choices=["markdown", "json"], default="markdown")
    p_cmp.add_argument("--json-out", help="Write comparison JSON to path")
    p_cmp.add_argument("--md-out", help="Write comparison Markdown to path")
    p_cmp.add_argument("--max-fps-drop-pct", type=float, default=5.0)
    p_cmp.add_argument("--max-low1-drop-pct", type=float, default=10.0)
    p_cmp.add_argument("--max-p95-inc-pct", type=float, default=10.0)
    p_cmp.add_argument("--max-p99-inc-pct", type=float, default=15.0)
    p_cmp.add_argument("--max-hitch-inc", type=int, default=3)
    p_cmp.add_argument("--max-thermal-tier-inc", type=int, default=0)
    p_cmp.add_argument("--max-gmem-inc-pct", type=float, default=20.0)
    p_cmp.set_defaults(func=_cmd_compare)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
