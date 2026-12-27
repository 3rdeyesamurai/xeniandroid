"""TOML config merger and validator: cvars.py table, config.schema.json and Fold 7 invariants."""

from __future__ import annotations

import copy
import json
import re
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from jsonschema import Draft202012Validator

from xenia_data.config.cvars import CVARS, INERT, lookup


def default_config_schema_path() -> Path:
    """Locate contracts/config.schema.json from repo root."""
    here = Path(__file__).resolve()
    for parent in here.parents:
        candidate = parent / "contracts" / "config.schema.json"
        if candidate.is_file():
            return candidate
    raise FileNotFoundError("Could not locate contracts/config.schema.json")


_TITLE_ID_STEM = re.compile(r"[0-9A-F]{8}")


@dataclass(frozen=True, slots=True)
class ConfigValidationResult:
    valid: bool
    errors: tuple[str, ...] = field(default_factory=tuple)
    warnings: tuple[str, ...] = field(default_factory=tuple)


@dataclass(frozen=True, slots=True)
class PackValidationResult:
    valid: bool
    base_result: ConfigValidationResult
    game_results: dict[str, ConfigValidationResult]
    merged_results: dict[str, ConfigValidationResult]
    errors: tuple[str, ...] = field(default_factory=tuple)


def load_toml(path: Path) -> dict[str, Any]:
    """Load a TOML config file using stdlib tomllib."""
    with path.open("rb") as fh:
        data = tomllib.load(fh)
    return dict(data)


def merge_configs(
    base: dict[str, Any],
    game_override: dict[str, Any] | None = None,
    user_override: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Merge configs with precedence: user_override > game_override > base."""
    merged: dict[str, Any] = copy.deepcopy(base)
    for layer in (game_override, user_override):
        if not layer:
            continue
        for section, values in layer.items():
            if isinstance(values, dict) and isinstance(merged.get(section), dict):
                merged[section].update(copy.deepcopy(values))
            else:
                merged[section] = copy.deepcopy(values)
    return merged


def _check_table(config: dict[str, Any]) -> list[str]:
    """Every key must be a cvar of the Android build, in the table of its category."""
    errors: list[str] = []
    for section, values in config.items():
        if not isinstance(values, dict):
            errors.append(f"table:{section}: top-level keys must be [Category] tables")
            continue
        for key in values:
            if lookup(section, key) is not None:
                continue
            reason = INERT.get((section, key))
            if reason is None:
                homes = sorted({c.section for c in CVARS if c.name == key})
                reason = (
                    f"not a cvar of {section}; it belongs in {', '.join(homes)}"
                    if homes
                    else "no such cvar in the Android build"
                )
            errors.append(f"table:{section}.{key}: {reason}")
    return errors


def _check_fold7_invariants(
    config: dict[str, Any],
    *,
    require_base_keys: bool,
    strict_gmem_1x: bool,
) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []

    memory = config.get("Memory", {})
    gpu = config.get("GPU", {})
    vulkan = config.get("Vulkan", {})

    # Non-negotiable Fold 7 / Adreno 830 / Android safety invariants
    if isinstance(memory, dict) and memory.get("writable_executable_memory") is True:
        errors.append(
            "invariant:Memory.writable_executable_memory: MUST be false on Android "
            "(strict W^X dual-mapped JIT, EC-3 / Patch P3)"
        )
    if isinstance(gpu, dict):
        if gpu.get("shared_memory_zero_copy") is True:
            errors.append(
                "invariant:GPU.shared_memory_zero_copy: MUST be false "
                "(Patch P9: Turnip lacks VK_EXT_external_memory_host)"
            )
        if gpu.get("enable_host_buffer") is True:
            errors.append(
                "invariant:GPU.enable_host_buffer: MUST be false "
                "(Patch P9: disabled for Turnip bring-up)"
            )

        for axis in ("draw_resolution_scale_x", "draw_resolution_scale_y"):
            val = gpu.get(axis)
            if isinstance(val, int) and val > 1:
                msg = (
                    f"invariant:GPU.{axis}={val}: >1x scale triples the GMEM bins of a 720p "
                    "pass and quadruples its pass-break traffic (W3, est.)"
                )
                if strict_gmem_1x:
                    errors.append(msg)
                else:
                    warnings.append(msg)
    if isinstance(vulkan, dict) and vulkan.get("vulkan_dynamic_rendering") is False:
        errors.append(
            "invariant:Vulkan.vulkan_dynamic_rendering: MUST be true "
            "(dynamic rendering is the Turnip render path)"
        )

    if require_base_keys:
        required_base = {
            ("Config", "defaults_date"): 2026121715,
            ("Memory", "writable_executable_memory"): False,
            ("GPU", "shared_memory_zero_copy"): False,
            ("GPU", "enable_host_buffer"): False,
            ("Vulkan", "vulkan_dynamic_rendering"): True,
            ("Vulkan", "vulkan_mid_frame_submission_draws"): 1312,
        }
        for (sec, key), expected in required_base.items():
            sec_obj = config.get(sec)
            if not isinstance(sec_obj, dict) or key not in sec_obj:
                errors.append(f"invariant:{sec}.{key}: required in base xenia-canary.config.toml")
            elif sec_obj[key] != expected:
                errors.append(
                    f"invariant:{sec}.{key}: base config requires {expected!r}, "
                    f"got {sec_obj[key]!r}"
                )

    return errors, warnings


def validate_config_dict(
    config: dict[str, Any],
    *,
    schema_path: Path | None = None,
    require_base_keys: bool = False,
    strict_gmem_1x: bool = False,
) -> ConfigValidationResult:
    """Validate a config dict against config.schema.json + Fold 7 safety invariants."""
    resolved_schema = schema_path or default_config_schema_path()
    schema = json.loads(resolved_schema.read_text(encoding="utf-8"))
    validator = Draft202012Validator(schema)

    errors: list[str] = []
    for err in sorted(validator.iter_errors(config), key=lambda e: list(e.absolute_path)):
        if err.validator == "additionalProperties":
            continue  # reported with a reason by _check_table
        path = ".".join(str(p) for p in err.absolute_path) or "<root>"
        errors.append(f"schema:{path}: {err.message}")

    errors.extend(_check_table(config))
    inv_errors, warnings = _check_fold7_invariants(
        config,
        require_base_keys=require_base_keys,
        strict_gmem_1x=strict_gmem_1x,
    )
    errors.extend(inv_errors)

    return ConfigValidationResult(
        valid=len(errors) == 0,
        errors=tuple(errors),
        warnings=tuple(warnings),
    )


def validate_config_file(
    path: Path,
    *,
    schema_path: Path | None = None,
    require_base_keys: bool = False,
    strict_gmem_1x: bool = False,
) -> ConfigValidationResult:
    """Load and validate a single TOML config file."""
    try:
        data = load_toml(path)
    except (OSError, tomllib.TOMLDecodeError) as exc:
        return ConfigValidationResult(valid=False, errors=(f"io/toml: {exc}",))
    return validate_config_dict(
        data,
        schema_path=schema_path,
        require_base_keys=require_base_keys,
        strict_gmem_1x=strict_gmem_1x,
    )


def validate_config_pack(
    profiles_dir: Path,
    *,
    schema_path: Path | None = None,
    strict_gmem_1x: bool = False,
) -> PackValidationResult:
    """Validate base xenia-canary.config.toml + all games/*.toml + merged effective configs."""
    base_path = profiles_dir / "xenia-canary.config.toml"
    pack_errors: list[str] = []
    game_results: dict[str, ConfigValidationResult] = {}
    merged_results: dict[str, ConfigValidationResult] = {}

    if not base_path.is_file():
        missing_res = ConfigValidationResult(
            valid=False, errors=(f"Missing base config: {base_path}",)
        )
        return PackValidationResult(
            valid=False,
            base_result=missing_res,
            game_results={},
            merged_results={},
            errors=missing_res.errors,
        )

    base_data = load_toml(base_path)
    base_res = validate_config_dict(
        base_data,
        schema_path=schema_path,
        require_base_keys=True,
        strict_gmem_1x=strict_gmem_1x,
    )
    if not base_res.valid:
        pack_errors.extend(f"base:{e}" for e in base_res.errors)

    games_dir = profiles_dir / "games"
    if not games_dir.is_dir():
        pack_errors.append(f"Missing games directory: {games_dir}")
    else:
        for game_path in sorted(games_dir.glob("*.toml")):
            g_res = validate_config_file(
                game_path,
                schema_path=schema_path,
                strict_gmem_1x=strict_gmem_1x,
            )
            extra_errors = list(g_res.errors)
            try:
                g_data = load_toml(game_path)
            except (OSError, tomllib.TOMLDecodeError):
                g_data = {}

            if not _TITLE_ID_STEM.fullmatch(game_path.stem):
                extra_errors.append(
                    f"naming: '{game_path.name}' must be named <TITLEID as 8 uppercase hex>.toml"
                )

            final_g_res = ConfigValidationResult(
                valid=len(extra_errors) == 0,
                errors=tuple(extra_errors),
                warnings=g_res.warnings,
            )
            game_results[game_path.name] = final_g_res
            if not final_g_res.valid:
                pack_errors.extend(f"{game_path.name}:{e}" for e in final_g_res.errors)

            merged = merge_configs(base_data, g_data)
            m_res = validate_config_dict(
                merged,
                schema_path=schema_path,
                strict_gmem_1x=strict_gmem_1x,
            )
            merged_results[game_path.name] = m_res
            if not m_res.valid:
                pack_errors.extend(f"merged({game_path.name}):{e}" for e in m_res.errors)

    return PackValidationResult(
        valid=len(pack_errors) == 0,
        base_result=base_res,
        game_results=game_results,
        merged_results=merged_results,
        errors=tuple(pack_errors),
    )
