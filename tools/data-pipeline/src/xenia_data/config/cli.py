"""CLI entry point for xenia-config."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from xenia_data.config.cvars import build_schema
from xenia_data.config.validator import (
    load_toml,
    merge_configs,
    validate_config_dict,
    validate_config_file,
    validate_config_pack,
)


def _cmd_validate(args: argparse.Namespace) -> int:
    schema_path = Path(args.schema) if args.schema else None
    res = validate_config_file(
        Path(args.input),
        schema_path=schema_path,
        require_base_keys=args.base,
        strict_gmem_1x=args.strict_gmem_1x,
    )
    for w in res.warnings:
        print(f"warning: {w}", file=sys.stderr)
    if not res.valid:
        for e in res.errors:
            print(f"error: {e}", file=sys.stderr)
        return 1
    print(f"OK: {args.input} passed config.schema.json and Fold 7 invariant checks")
    return 0


def _cmd_validate_pack(args: argparse.Namespace) -> int:
    schema_path = Path(args.schema) if args.schema else None
    res = validate_config_pack(
        Path(args.profiles_dir),
        schema_path=schema_path,
        strict_gmem_1x=args.strict_gmem_1x,
    )
    if not res.valid:
        for e in res.errors:
            print(f"error: {e}", file=sys.stderr)
        return 1
    print(
        f"OK: validated base config + {len(res.game_results)} per-game profiles "
        f"in {args.profiles_dir}"
    )
    return 0


def _cmd_write_schema(args: argparse.Namespace) -> int:
    text = json.dumps(build_schema(), indent=2) + "\n"
    for target in args.output:
        Path(target).write_text(text, encoding="utf-8", newline="\n")
        print(f"wrote {target}")
    return 0


def _cmd_merge(args: argparse.Namespace) -> int:
    base_data = load_toml(Path(args.base))
    game_data = load_toml(Path(args.game)) if args.game else None
    user_data = load_toml(Path(args.user)) if args.user else None
    merged = merge_configs(base_data, game_data, user_data)
    schema_path = Path(args.schema) if args.schema else None
    res = validate_config_dict(
        merged,
        schema_path=schema_path,
        strict_gmem_1x=args.strict_gmem_1x,
    )
    for w in res.warnings:
        print(f"warning: {w}", file=sys.stderr)
    if not res.valid:
        for e in res.errors:
            print(f"error: {e}", file=sys.stderr)
        return 1
    print(json.dumps(merged, indent=2))
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="xenia-config",
        description="Xenia Fold 7 config validator and precedence merger",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_val = sub.add_parser("validate", help="Validate a single TOML config file")
    p_val.add_argument("input", help="Path to TOML file")
    p_val.add_argument("--schema", help="Override path to config.schema.json")
    p_val.add_argument("--base", action="store_true", help="Require all base config keys")
    p_val.add_argument("--strict-gmem-1x", action="store_true")
    p_val.set_defaults(func=_cmd_validate)

    p_pack = sub.add_parser("validate-pack", help="Validate base + all games/*.toml profiles")
    p_pack.add_argument("profiles_dir", help="Path to assets/profiles directory")
    p_pack.add_argument("--schema", help="Override path to config.schema.json")
    p_pack.add_argument("--strict-gmem-1x", action="store_true")
    p_pack.set_defaults(func=_cmd_validate_pack)

    p_schema = sub.add_parser("write-schema", help="Regenerate config.schema.json from cvars.py")
    p_schema.add_argument("output", nargs="+", help="Schema file(s) to write")
    p_schema.set_defaults(func=_cmd_write_schema)

    p_merge = sub.add_parser("merge", help="Merge base + optional game + optional user override")
    p_merge.add_argument("base", help="Path to base xenia-canary.config.toml")
    p_merge.add_argument("--game", help="Path to per-game TOML override")
    p_merge.add_argument("--user", help="Path to user TOML override")
    p_merge.add_argument("--schema", help="Override path to config.schema.json")
    p_merge.add_argument("--strict-gmem-1x", action="store_true")
    p_merge.set_defaults(func=_cmd_merge)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
