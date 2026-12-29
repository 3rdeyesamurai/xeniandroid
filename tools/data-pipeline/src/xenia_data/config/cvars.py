"""Xenia cvars a profile may set: the single source of truth for profile keys.

Xenia loads a profile value from the TOML table named by the cvar's category
(``config::ReadConfig`` looks up ``<category>.<name>``) and ignores every other
key. Each entry below names the category, the type, and the upstream definition
in has207/xenia-edge @ 8f8d7a3c (the patch queue in third_party/patches/xenia/
applied), checked against the Android build: only sources compiled into the
``xenia-*`` static libraries count.

``config.schema.json`` is generated from this table (``build_schema``).
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True, slots=True)
class CVar:
    section: str
    name: str
    kind: str  # "bool", "int" or "str"
    source: str  # upstream DEFINE_* location, relative to src/xenia
    default: bool | int | str  # Android default
    minimum: int | None = None
    maximum: int | None = None
    multiple_of: int | None = None
    enum: tuple[int, ...] | tuple[str, ...] | None = None


CVARS: tuple[CVar, ...] = (
    # Only the base profile sets this: without it Xenia replaces values that equal former defaults.
    CVar("Config", "defaults_date", "int", "config.cc:40", 0, minimum=0),
    CVar("CPU", "clock_no_scaling", "bool", "base/clock.cc:30", True),
    CVar("CPU", "clock_source_raw", "bool", "base/clock.cc:34", True),
    CVar("CPU", "inline_loadclock", "bool", "cpu/backend/a64/a64_seq_memory.cc:29", False),
    CVar(
        "CPU",
        "context_promote_vec128",
        "bool",
        "cpu/compiler/passes/context_promotion_pass.cc:22",
        True,
    ),
    CVar("Memory", "writable_executable_memory", "bool", "base/memory.cc:25", False),
    CVar("GPU", "draw_resolution_scale_x", "int", "gpu/texture_cache.cc:38", 1, enum=(1, 2)),
    CVar("GPU", "draw_resolution_scale_y", "int", "gpu/texture_cache.cc:51", 1, enum=(1, 2)),
    CVar("GPU", "shared_memory_zero_copy", "bool", "gpu/gpu_flags.cc:25", False),
    CVar("GPU", "enable_host_buffer", "bool", "gpu/gpu_flags.cc:41", False),
    # Host present cap in FPS (0 = unlimited); guest vblank timing is unchanged. The host
    # applies min(this, thermal target) while the thermal tier is above Cool.
    CVar("GPU", "framerate_limit", "int", "gpu/gpu_flags.cc:76", 0, minimum=0),
    # Any other string falls back to "fake" (ParseZPDMode, gpu/command_processor.cc:177).
    CVar(
        "GPU",
        "occlusion_query",
        "str",
        "gpu/command_processor.cc:61",
        "strict",
        enum=("fake", "fast", "fast-alt", "strict"),
    ),
    # True uses the host's reciprocal, square root, exponent and logarithm instead of the Xenos
    # lookup tables (patch P24).
    CVar(
        "GPU",
        "spirv_native_estimates",
        "bool",
        "gpu/spirv_shader_translator_alu.cc:23",
        False,
    ),
    # True imitates the Xenos rounding toward zero in vertex shaders with 15-25 extra instructions
    # per sum or product, as the Adreno 830 has no such rounding mode.
    CVar("GPU", "alu_round_toward_zero", "bool", "gpu/gpu_flags.cc:260", True),
    # Longest wait per frame, in ms, for new pipelines of a scene not drawn recently (patch P27);
    # draws still without one are skipped. 0 waits for all of them.
    CVar(
        "GPU",
        "async_shader_max_wait_ms",
        "int",
        "gpu/gpu_flags.cc:210",
        500,
        minimum=0,
    ),
    CVar(
        "Vulkan",
        "vulkan_dynamic_rendering",
        "bool",
        "gpu/vulkan/vulkan_command_processor.cc:43",
        True,
    ),
    # False allocates the whole 512 MiB shared-memory buffer at start instead of binding 4 MiB
    # pieces to it with vkQueueBindSparse while the title runs.
    CVar(
        "Vulkan",
        "vulkan_sparse_shared_memory",
        "bool",
        "gpu/vulkan/vulkan_shared_memory.cc:27",
        True,
    ),
    # EndSubmissionIfGpuStarved() only tests draw counts that are multiples of 16, so a
    # threshold behaves as 16 * ceil(T / 16); 0 disables the mid-frame flush.
    CVar(
        "Vulkan",
        "vulkan_mid_frame_submission_draws",
        "int",
        "gpu/vulkan/vulkan_command_processor.cc:58",
        128,
        minimum=0,
        maximum=4096,
        multiple_of=16,
    ),
)

# Upstream cvars defined in the Android build that never take effect here, with the reason.
# The host injects its own audio system (RustAudioSystem, with the RustAudioDriver class in
# host_audio.cc) and graphics factories, so the selection cvars are only recorded by
# Emulator::SetupSubsystems (emulator.cc:499).
INERT: dict[tuple[str, str], str] = {
    ("GPU", "gpu"): "defined at emulator.cc:149 but the host always uses Vulkan",
    ("APU", "apu"): "defined at emulator.cc:148 but the host injects the Rust audio path",
    ("APU", "mute"): "not a cvar; the legacy key maps to volume = 0 only when true",
}

_BY_KEY: dict[tuple[str, str], CVar] = {(c.section, c.name): c for c in CVARS}


def lookup(section: str, name: str) -> CVar | None:
    return _BY_KEY.get((section, name))


def sections() -> tuple[str, ...]:
    return tuple(dict.fromkeys(c.section for c in CVARS))


def _property(cvar: CVar) -> dict[str, Any]:
    prop: dict[str, Any] = {
        "type": {"bool": "boolean", "int": "integer", "str": "string"}[cvar.kind]
    }
    if cvar.enum is not None:
        prop["enum"] = list(cvar.enum)
    if cvar.minimum is not None:
        prop["minimum"] = cvar.minimum
    if cvar.maximum is not None:
        prop["maximum"] = cvar.maximum
    if cvar.multiple_of is not None:
        prop["multipleOf"] = cvar.multiple_of
    prop["default"] = cvar.default
    prop["description"] = f"src/xenia/{cvar.source}"
    return prop


def build_schema() -> dict[str, Any]:
    """JSON Schema (Draft 2020-12) of a profile, generated from ``CVARS``."""
    properties: dict[str, Any] = {}
    for section in sections():
        properties[section] = {
            "type": "object",
            "additionalProperties": False,
            "properties": {c.name: _property(c) for c in CVARS if c.section == section},
        }
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://xenia-fold7.local/schemas/config.schema.json",
        "title": "Xenia Fold 7 Configuration & Per-Game Override Schema",
        "description": (
            "Generated from tools/data-pipeline/src/xenia_data/config/cvars.py. Each table is "
            "a Xenia cvar category and each key a cvar defined in the Android build. "
            "Precedence: user override > per-game profile > base xenia-canary.config.toml."
        ),
        "type": "object",
        "additionalProperties": False,
        "properties": properties,
    }
