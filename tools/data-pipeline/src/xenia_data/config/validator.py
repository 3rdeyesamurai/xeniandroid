"""TOML config merger and validator against config.schema.json + Fold 7 invariants."""

from __future__ import annotations

import copy
import json
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from jsonschema import Draft202012Validator


def default_config_schema_path() -> Path:
    """Locate docs/architecture/contracts/config.schema.json from repo root."""
    here = Path(__file__).resolve()
    for parent in here.parents:
        candidate = parent / "docs" / "architecture" / "contracts" / "config.schema.json"
        if candidate.is_file():
            return candidate
    raise FileNotFoundError("Could not locate docs/architecture/contracts/config.schema.json")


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


def _check_fold7_invariants(
    config: dict[str, Any],
    *,
    is_game_override: bool,
    require_base_keys: bool,
    strict_gmem_1x: bool,
) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []

    cpu = config.get("CPU", {})
    gpu = config.get("GPU", {})
    apu = config.get("APU", {})
    profile = config.get("Profile", {})

    # Helpful diagnostic for legacy xenia-canary cvar removed in xenia-edge
    if isinstance(gpu, dict) and "render_target_path_vulkan" in gpu:
        errors.append(
            "invariant:GPU.render_target_path_vulkan: legacy xenia-canary cvar was removed in "
            "xenia-edge; use GPU.vulkan_dynamic_rendering = true (FBO-only path) per "
            "UPSTREAM-AUDIT.md and config.schema.json"
        )

    # Non-negotiable Fold 7 / Adreno 830 / Android safety invariants
    if isinstance(cpu, dict) and cpu.get("writable_executable_memory") is True:
        errors.append(
            "invariant:CPU.writable_executable_memory: MUST be false on Android "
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
        if gpu.get("vulkan_dynamic_rendering") is False:
            errors.append(
                "invariant:GPU.vulkan_dynamic_rendering: MUST be true "
                "(FBO-only dynamic rendering path in xenia-edge)"
            )
        if "gpu" in gpu and gpu.get("gpu") != "vulkan":
            errors.append(f"invariant:GPU.gpu: MUST be 'vulkan', got {gpu.get('gpu')!r}")

        for axis in ("draw_resolution_scale_x", "draw_resolution_scale_y"):
            val = gpu.get(axis)
            if isinstance(val, int) and val > 1:
                msg = (
                    f"invariant:GPU.{axis}={val}: >1x scale risks spilling 10 MiB eDRAM "
                    "out of Adreno 830 12 MiB GMEM"
                )
                if strict_gmem_1x:
                    errors.append(msg)
                else:
                    warnings.append(msg)

    if isinstance(apu, dict) and "apu" in apu and apu.get("apu") != "android":
        errors.append(
            f"invariant:APU.apu: MUST be 'android' (zero Java AudioTrack, NG-4), "
            f"got {apu.get('apu')!r}"
        )

    if is_game_override:
        if not isinstance(profile, dict) or not profile.get("title_id"):
            errors.append("invariant:Profile.title_id: required for per-game override profiles")
        if not isinstance(profile, dict) or not profile.get("title_name"):
            errors.append("invariant:Profile.title_name: required for per-game override profiles")

    if require_base_keys:
        required_base = {
            ("CPU", "writable_executable_memory"): False,
            ("GPU", "gpu"): "vulkan",
            ("GPU", "vulkan_dynamic_rendering"): True,
            ("GPU", "shared_memory_zero_copy"): False,
            ("GPU", "enable_host_buffer"): False,
            ("GPU", "vulkan_mid_frame_submission_draws"): 1300,
            ("APU", "apu"): "android",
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
    is_game_override: bool = False,
    require_base_keys: bool = False,
    strict_gmem_1x: bool = False,
) -> ConfigValidationResult:
    """Validate a config dict against config.schema.json + Fold 7 safety invariants."""
    resolved_schema = schema_path or default_config_schema_path()
    schema = json.loads(resolved_schema.read_text(encoding="utf-8"))
    validator = Draft202012Validator(schema)

    errors: list[str] = []
    for err in sorted(validator.iter_errors(config), key=lambda e: list(e.absolute_path)):
        path = ".".join(str(p) for p in err.absolute_path) or "<root>"
        errors.append(f"schema:{path}: {err.message}")

    inv_errors, warnings = _check_fold7_invariants(
        config,
        is_game_override=is_game_override,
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
    is_game_override: bool = False,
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
        is_game_override=is_game_override,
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
                is_game_override=True,
                strict_gmem_1x=strict_gmem_1x,
            )
            extra_errors = list(g_res.errors)
            try:
                g_data = load_toml(game_path)
            except (OSError, tomllib.TOMLDecodeError):
                g_data = {}

            title_id = g_data.get("Profile", {}).get("title_id")
            if isinstance(title_id, str) and game_path.stem != title_id:
                extra_errors.append(
                    f"naming: filename '{game_path.name}' does not match "
                    f"Profile.title_id '{title_id}'"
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
                is_game_override=True,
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
