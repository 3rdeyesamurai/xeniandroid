"""Tests for Xenia Fold 7 global + per-game config pack, merger, and validator."""

from __future__ import annotations

from pathlib import Path

import pytest

from xenia_data.config.cli import main as config_main
from xenia_data.config.validator import (
    load_toml,
    merge_configs,
    validate_config_dict,
    validate_config_pack,
)

REPO_ROOT = Path(__file__).resolve().parents[3]
PROFILES_DIR = REPO_ROOT / "app" / "src" / "main" / "assets" / "profiles"


def test_shipped_config_pack_is_valid_and_complete() -> None:
    res = validate_config_pack(PROFILES_DIR, strict_gmem_1x=True)
    assert res.valid, res.errors
    expected_games = {
        "544307D5.toml",  # Ninja Gaiden 2
        "4D5307F1.toml",  # Fable II
        "4D530910.toml",  # Forza Motorsport 4 (provisional template)
        "4D5307D5.toml",  # Gears of War (provisional template)
        "45410968.toml",  # Crysis (provisional template)
        "4D53085B.toml",  # Halo: Reach (provisional template)
    }
    assert expected_games.issubset(set(res.game_results.keys()))
    for name in expected_games:
        data = load_toml(PROFILES_DIR / "games" / name)
        assert data["Profile"]["provisional"] is True


def test_merge_precedence_user_over_game_over_base() -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    crysis = load_toml(PROFILES_DIR / "games" / "45410968.toml")
    user = {"Android": {"target_fps": 24, "hud_enabled": True}}

    effective = merge_configs(base, crysis, user)
    assert effective["CPU"]["writable_executable_memory"] is False
    assert effective["GPU"]["vulkan_mid_frame_submission_draws"] == 1300
    assert effective["Android"]["thermal_mode"] is True  # from Crysis override
    assert effective["Android"]["target_fps"] == 24  # from user override
    assert effective["Android"]["hud_enabled"] is True  # from user override

    res = validate_config_dict(effective, is_game_override=True, strict_gmem_1x=True)
    assert res.valid, res.errors


@pytest.mark.parametrize(
    ("bad_override", "expected_substr"),
    [
        ({"CPU": {"writable_executable_memory": True}}, "writable_executable_memory"),
        ({"GPU": {"shared_memory_zero_copy": True}}, "shared_memory_zero_copy"),
        ({"GPU": {"enable_host_buffer": True}}, "enable_host_buffer"),
        ({"GPU": {"vulkan_dynamic_rendering": False}}, "vulkan_dynamic_rendering"),
        ({"GPU": {"render_target_path_vulkan": "fbo"}}, "render_target_path_vulkan"),
        ({"APU": {"apu": "xaudio2"}}, "APU.apu"),
    ],
)
def test_safety_invariant_violations_are_rejected(
    bad_override: dict[str, object], expected_substr: str
) -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    merged = merge_configs(base, bad_override)
    res = validate_config_dict(merged)
    assert not res.valid
    assert any(expected_substr in e for e in res.errors), res.errors


def test_gmem_2x_scale_warns_by_default_and_fails_in_strict_mode() -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    merged = merge_configs(base, {"GPU": {"draw_resolution_scale_x": 2}})
    warn_res = validate_config_dict(merged, strict_gmem_1x=False)
    assert warn_res.valid
    assert any("draw_resolution_scale_x" in w for w in warn_res.warnings)

    strict_res = validate_config_dict(merged, strict_gmem_1x=True)
    assert not strict_res.valid


def test_cli_validate_pack_and_merge() -> None:
    assert config_main(["validate-pack", str(PROFILES_DIR), "--strict-gmem-1x"]) == 0
    assert (
        config_main(
            [
                "merge",
                str(PROFILES_DIR / "xenia-canary.config.toml"),
                "--game",
                str(PROFILES_DIR / "games" / "544307D5.toml"),
            ]
        )
        == 0
    )
