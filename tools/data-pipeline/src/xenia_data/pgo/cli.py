"""CLI entry point for xenia-pgo."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from xenia_data.pgo.pipeline import (
    PgoError,
    PgoLanguage,
    detect_llvm_profdata,
    ingest_pgo_profiles,
)


def _cmd_detect(args: argparse.Namespace) -> int:
    lang = PgoLanguage(args.lang)
    override = Path(args.llvm_profdata) if args.llvm_profdata else None
    try:
        tool = detect_llvm_profdata(lang, override_path=override)
    except PgoError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    print(
        json.dumps(
            {
                "language": tool.language.value,
                "path": str(tool.path),
                "llvm_version": tool.llvm_version,
                "source": tool.source,
            },
            indent=2,
        )
    )
    return 0


def _cmd_ingest(args: argparse.Namespace) -> int:
    lang = PgoLanguage(args.lang)
    override = Path(args.llvm_profdata) if args.llvm_profdata else None
    manifest = Path(args.manifest) if args.manifest else None
    symbols = [s.strip() for s in args.expected_symbols.split(",") if s.strip()]
    try:
        res = ingest_pgo_profiles(
            language=lang,
            input_dir=Path(args.input_dir),
            output_path=Path(args.output),
            llvm_profdata_override=override,
            expected_llvm_major=args.expected_llvm_major,
            expected_llvm_version=args.expected_llvm_version,
            expected_symbols=symbols or None,
            min_symbol_match_ratio=args.min_symbol_match_ratio,
            allow_proftext=args.allow_proftext,
            verification_status=args.verification_status,
            manifest_path=manifest,
            dry_run=args.dry_run,
        )
    except PgoError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(res.to_dict(), indent=2))
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="xenia-pgo",
        description="Xenia Fold 7 PGO profile-ingest and validation pipeline (Rust + C++ NDK r29)",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_det = sub.add_parser("detect", help="Detect llvm-profdata binary and LLVM version")
    p_det.add_argument("--lang", choices=["cpp", "rust"], required=True)
    p_det.add_argument("--llvm-profdata", help="Explicit path to llvm-profdata")
    p_det.set_defaults(func=_cmd_detect)

    p_ing = sub.add_parser("ingest", help="Merge and validate .profraw -> .profdata")
    p_ing.add_argument("--lang", choices=["cpp", "rust"], required=True)
    p_ing.add_argument("--input-dir", required=True, help="Directory containing .profraw files")
    p_ing.add_argument("--output", required=True, help="Output .profdata file path")
    p_ing.add_argument("--llvm-profdata", help="Explicit path to llvm-profdata")
    p_ing.add_argument("--expected-llvm-major", type=int, default=None)
    p_ing.add_argument("--expected-llvm-version", default=None)
    p_ing.add_argument("--expected-symbols", default="", help="Comma-separated expected symbols")
    p_ing.add_argument("--min-symbol-match-ratio", type=float, default=1.0)
    p_ing.add_argument("--allow-proftext", action="store_true")
    p_ing.add_argument(
        "--verification-status",
        choices=["host_simulated", "on_device_measured"],
        default="host_simulated",
    )
    p_ing.add_argument("--manifest", help="Optional path to write pgo-manifest.json")
    p_ing.add_argument("--dry-run", action="store_true")
    p_ing.set_defaults(func=_cmd_ingest)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
