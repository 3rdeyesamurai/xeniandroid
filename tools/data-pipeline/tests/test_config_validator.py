"""Tests for the Xenia Fold 7 profile pack, merger, and validator."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from xenia_data.config.cli import main as config_main
from xenia_data.config.cvars import CVARS, INERT, build_schema, lookup
from xenia_data.config.validator import (
    load_toml,
    merge_configs,
    validate_config_dict,
    validate_config_pack,
)

REPO_ROOT = Path(__file__).resolve().parents[3]
PROFILES_DIR = REPO_ROOT / "app" / "src" / "main" / "assets" / "profiles"
SCHEMA_COPIES = (
    REPO_ROOT / "contracts" / "config.schema.json",
    REPO_ROOT / "docs" / "architecture" / "contracts" / "config.schema.json",
)
GAME_FILES = sorted((PROFILES_DIR / "games").glob("*.toml"))
ALL_PROFILES = [PROFILES_DIR / "xenia-canary.config.toml", *GAME_FILES]

EXPECTED_GAMES = {
    "544307D5.toml",  # Ninja Gaiden 2
    "4D5307F1.toml",  # Fable II
    "4D530910.toml",  # Forza Motorsport 4
    "4D5307D5.toml",  # Gears of War
    "45410968.toml",  # Crysis
    "4D53085B.toml",  # Halo: Reach
    "4156084E.toml",  # Prototype
    "454108EF.toml",  # Bulletstorm
    "415607DE.toml",  # Wolfenstein
    "41560816.toml",  # X-Men Origins: Wolverine
    "454108E6.toml",  # Skate 3
}


def test_shipped_config_pack_is_valid_and_complete() -> None:
    res = validate_config_pack(PROFILES_DIR, strict_gmem_1x=True)
    assert res.valid, res.errors
    assert set(res.game_results) == EXPECTED_GAMES


@pytest.mark.parametrize("path", ALL_PROFILES, ids=lambda p: p.name)
def test_every_shipped_key_is_in_the_cvar_table_with_its_section_and_type(path: Path) -> None:
    data = load_toml(path)
    assert data, f"{path.name} sets nothing"
    for section, values in data.items():
        assert isinstance(values, dict), f"{path.name}: [{section}] is not a table"
        for key, value in values.items():
            cvar = lookup(section, key)
            assert cvar is not None, f"{path.name}: {section}.{key} is not in the cvar table"
            if cvar.kind == "bool":
                assert isinstance(value, bool), f"{path.name}: {section}.{key} must be bool"
            elif cvar.kind == "str":
                assert isinstance(value, str), f"{path.name}: {section}.{key} must be str"
            else:
                assert isinstance(value, int) and not isinstance(value, bool), (
                    f"{path.name}: {section}.{key} must be int"
                )
            assert (section, key) not in INERT


def test_cvar_table_has_unique_keys_and_upstream_locations() -> None:
    keys = [(c.section, c.name) for c in CVARS]
    assert len(keys) == len(set(keys))
    for cvar in CVARS:
        path, _, line = cvar.source.partition(":")
        assert path.endswith(".cc") and line.isdigit(), cvar
        assert cvar.section in {"Config", "CPU", "Memory", "GPU", "Vulkan"}, cvar


def test_schema_copies_are_identical_and_generated_from_the_table() -> None:
    texts = [p.read_text(encoding="utf-8") for p in SCHEMA_COPIES]
    assert texts[0] == texts[1]
    assert json.loads(texts[0]) == build_schema()


def test_architecture_examples_match_the_shipped_profiles() -> None:
    examples = REPO_ROOT / "docs" / "architecture" / "contracts" / "examples"
    assert (examples / "xenia-canary.config.toml").read_text(encoding="utf-8") == (
        PROFILES_DIR / "xenia-canary.config.toml"
    ).read_text(encoding="utf-8")
    assert (examples / "per-game-override.toml").read_text(encoding="utf-8") == (
        PROFILES_DIR / "games" / "544307D5.toml"
    ).read_text(encoding="utf-8")


def test_merge_precedence_user_over_game_over_base() -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    game = {"Vulkan": {"vulkan_mid_frame_submission_draws": 2048}}
    user = {"Vulkan": {"vulkan_mid_frame_submission_draws": 0}}

    effective = merge_configs(base, game, user)
    assert effective["Memory"]["writable_executable_memory"] is False
    assert effective["Vulkan"]["vulkan_mid_frame_submission_draws"] == 0  # user override
    assert effective["Vulkan"]["vulkan_dynamic_rendering"] is True  # from base
    assert merge_configs(base, game)["Vulkan"]["vulkan_mid_frame_submission_draws"] == 2048

    res = validate_config_dict(effective, strict_gmem_1x=True)
    assert res.valid, res.errors


@pytest.mark.parametrize(
    ("bad_override", "expected_substr"),
    [
        ({"Memory": {"writable_executable_memory": True}}, "writable_executable_memory"),
        ({"GPU": {"shared_memory_zero_copy": True}}, "shared_memory_zero_copy"),
        ({"GPU": {"enable_host_buffer": True}}, "enable_host_buffer"),
        ({"Vulkan": {"vulkan_dynamic_rendering": False}}, "vulkan_dynamic_rendering"),
    ],
)
def test_safety_invariant_violations_are_rejected(
    bad_override: dict[str, object], expected_substr: str
) -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    res = validate_config_dict(merge_configs(base, bad_override))
    assert not res.valid
    assert any("invariant:" in e and expected_substr in e for e in res.errors), res.errors


@pytest.mark.parametrize(
    ("override", "expected_substr"),
    [
        # Absent upstream.
        ({"GPU": {"render_target_path_vulkan": "fbo"}}, "GPU.render_target_path_vulkan"),
        ({"GPU": {"vsync": True}}, "GPU.vsync"),
        ({"Android": {"target_fps": 30}}, "Android"),
        ({"Profile": {"title_id": "544307D5"}}, "Profile.title_id"),
        # Defined upstream but not used by this host.
        ({"GPU": {"gpu": "vulkan"}}, "GPU.gpu"),
        ({"APU": {"apu": "android"}}, "APU.apu"),
        # Defined upstream under another category: ignored by Xenia in this table.
        ({"GPU": {"vulkan_mid_frame_submission_draws": 1312}}, "belongs in Vulkan"),
        ({"CPU": {"writable_executable_memory": False}}, "belongs in Memory"),
        ({"Vulkan": {"draw_resolution_scale_x": 1}}, "belongs in GPU"),
        # Wrong type or value.
        ({"Vulkan": {"vulkan_mid_frame_submission_draws": 1300}}, "multiple of 16"),
        ({"CPU": {"clock_no_scaling": 1}}, "CPU.clock_no_scaling"),
        ({"GPU": {"draw_resolution_scale_x": 3}}, "GPU.draw_resolution_scale_x"),
    ],
)
def test_unknown_misplaced_and_mistyped_keys_fail(
    override: dict[str, object], expected_substr: str
) -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    res = validate_config_dict(merge_configs(base, override))
    assert not res.valid
    assert any(expected_substr in e for e in res.errors), res.errors


def test_base_must_carry_the_invariant_keys() -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    del base["Vulkan"]["vulkan_mid_frame_submission_draws"]
    res = validate_config_dict(base, require_base_keys=True)
    assert any("vulkan_mid_frame_submission_draws" in e for e in res.errors), res.errors


def test_gmem_2x_scale_warns_by_default_and_fails_in_strict_mode() -> None:
    base = load_toml(PROFILES_DIR / "xenia-canary.config.toml")
    merged = merge_configs(base, {"GPU": {"draw_resolution_scale_x": 2}})
    warn_res = validate_config_dict(merged, strict_gmem_1x=False)
    assert warn_res.valid
    assert any("draw_resolution_scale_x" in w for w in warn_res.warnings)

    strict_res = validate_config_dict(merged, strict_gmem_1x=True)
    assert not strict_res.valid


def test_game_file_name_must_be_a_title_id(tmp_path: Path) -> None:
    (tmp_path / "games").mkdir()
    base_text = (PROFILES_DIR / "xenia-canary.config.toml").read_text(encoding="utf-8")
    (tmp_path / "xenia-canary.config.toml").write_text(base_text, encoding="utf-8")
    (tmp_path / "games" / "fable2.toml").write_text(
        "[Vulkan]\nvulkan_mid_frame_submission_draws = 1312\n", encoding="utf-8"
    )
    res = validate_config_pack(tmp_path)
    assert not res.valid
    assert any("naming:" in e for e in res.errors), res.errors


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
