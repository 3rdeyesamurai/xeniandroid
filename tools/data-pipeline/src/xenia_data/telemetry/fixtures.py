"""Deterministic synthetic telemetry_ring fixtures for host verification."""

from __future__ import annotations

import json
import struct
from pathlib import Path

from xenia_data.telemetry.binary import (
    FLAG_HUD_ON,
    FLAG_SYSMEM_FALLBACK,
    FLAG_THERMAL_MODE,
    MAGIC_XETL,
    SessionMetadata,
    TelemetrySlot,
    encode_ring,
    export_json_document,
    parse_ring_bytes,
)


def make_healthy_60fps_slots(count: int = 120) -> list[TelemetrySlot]:
    """Steady ~60fps (16.5-16.9ms), T0 cool, low GMEM ops, high pipeline cache hit."""
    slots: list[TelemetrySlot] = []
    ts_ns = 1_000_000_000
    jit_kib = 16384
    for i in range(count):
        jitter_us = ((i * 37) % 400) - 150  # -150..+249 us
        ft_us = 16_667 + jitter_us
        cpu_us = 5_800 + ((i * 19) % 400)
        gpu_us = 8_900 + ((i * 29) % 600)
        if i % 20 == 0 and i > 0:
            jit_kib += 64
        slots.append(
            TelemetrySlot(
                timestamp_ns=ts_ns,
                frame_index=i + 1,
                frame_time_us=ft_us,
                cpu_work_us=cpu_us,
                gpu_work_us=gpu_us,
                thermal_headroom_x1000=420 + (i % 40),
                thermal_tier=0,
                record_kind=1,
                gmem_loads=2,
                gmem_stores=2,
                fbo_switches=4,
                shader_stalls=0,
                audio_underruns_delta=0,
                io_read_stalls_delta=0,
                jit_cache_used_kib=jit_kib,
                pipeline_cache_hit_permille=985 + (i % 10),
                adpf_target_fps=60,
                flags=FLAG_HUD_ON,
            )
        )
        ts_ns += ft_us * 1000
    return slots


def make_thermal_throttled_slots(count: int = 150) -> list[TelemetrySlot]:
    """Simulates ADPF two-tier ladder: T0 (60fps) -> T1 (30fps) -> T2 (24fps) -> T1 recovery."""
    slots: list[TelemetrySlot] = []
    ts_ns = 2_000_000_000
    jit_kib = 22000
    for i in range(count):
        if i < 40:
            tier, target_fps, ft_us, headroom = 0, 60, 16_700 + (i % 5) * 100, 650 + i * 3
            flags = FLAG_HUD_ON
        elif i < 90:
            tier, target_fps, ft_us, headroom = 1, 30, 33_300 + (i % 7) * 200, 810 + (i - 40) * 3
            flags = FLAG_HUD_ON | FLAG_THERMAL_MODE
        elif i < 125:
            tier, target_fps, ft_us, headroom = 2, 24, 41_700 + (i % 6) * 350, 960 + (i - 90) * 4
            flags = FLAG_HUD_ON | FLAG_THERMAL_MODE
        else:
            tier, target_fps, ft_us, headroom = 1, 30, 33_400 + (i % 5) * 150, 820 - (i - 125) * 2
            flags = FLAG_HUD_ON | FLAG_THERMAL_MODE

        slots.append(
            TelemetrySlot(
                timestamp_ns=ts_ns,
                frame_index=i + 1,
                frame_time_us=ft_us,
                cpu_work_us=int(ft_us * 0.38),
                gpu_work_us=int(ft_us * 0.55),
                thermal_headroom_x1000=min(1500, headroom),
                thermal_tier=tier,
                record_kind=1,
                gmem_loads=3,
                gmem_stores=3,
                fbo_switches=5,
                shader_stalls=1 if i in (45, 95) else 0,
                audio_underruns_delta=0,
                io_read_stalls_delta=0,
                jit_cache_used_kib=jit_kib + (i // 15) * 128,
                pipeline_cache_hit_permille=960,
                adpf_target_fps=target_fps,
                flags=flags,
            )
        )
        ts_ns += ft_us * 1000
    return slots


def make_gmem_thrash_regression_slots(count: int = 120) -> list[TelemetrySlot]:
    """Simulates GMEM thrash, FBO switches, shader hitches, audio underruns & JIT evictions."""
    slots: list[TelemetrySlot] = []
    ts_ns = 3_000_000_000
    jit_kib = 58_000
    for i in range(count):
        is_hitch = i % 15 == 5
        ft_us = 62_000 if is_hitch else 24_500 + ((i * 53) % 2500)
        if i % 12 == 0 and i > 0:
            jit_kib -= 4096  # Eviction pressure
        elif i % 4 == 0:
            jit_kib += 1024  # Recompilation churn
        slots.append(
            TelemetrySlot(
                timestamp_ns=ts_ns,
                frame_index=i + 1,
                frame_time_us=ft_us,
                cpu_work_us=9_500,
                gpu_work_us=ft_us - 4_000,
                thermal_headroom_x1000=840,
                thermal_tier=1,
                record_kind=1,
                gmem_loads=14 + (i % 4),
                gmem_stores=12 + (i % 3),
                fbo_switches=18 + (i % 5),
                shader_stalls=2 if is_hitch else 0,
                audio_underruns_delta=1 if i in (20, 65) else 0,
                io_read_stalls_delta=1 if i % 30 == 0 else 0,
                jit_cache_used_kib=max(4096, jit_kib),
                pipeline_cache_hit_permille=740,
                adpf_target_fps=60,
                flags=FLAG_SYSMEM_FALLBACK | FLAG_HUD_ON,
            )
        )
        ts_ns += ft_us * 1000
    return slots


def write_all_fixtures(out_dir: Path) -> list[Path]:
    """Generate all binary and JSON synthetic fixtures into out_dir."""
    out_dir.mkdir(parents=True, exist_ok=True)
    written: list[Path] = []

    datasets = [
        (
            "healthy_60fps",
            make_healthy_60fps_slots(),
            SessionMetadata(title_id="544307D5", tu_debug_sysmem=False),
            256,
            0,
            0,
        ),
        (
            "thermal_throttled",
            make_thermal_throttled_slots(),
            SessionMetadata(title_id="4D5307F1", tu_debug_sysmem=False),
            256,
            0,
            0,
        ),
        (
            "gmem_thrash_regression",
            make_gmem_thrash_regression_slots(),
            SessionMetadata(title_id="544307D5", tu_debug_sysmem=True),
            256,
            0,
            3,
        ),
    ]

    for name, slots, session, cap, start_seq, dropped in datasets:
        raw = encode_ring(
            slots,
            capacity_slots=cap,
            start_read_seq=start_seq,
            dropped_records=dropped,
        )
        bin_path = out_dir / f"{name}.bin"
        bin_path.write_bytes(raw)
        written.append(bin_path)

        doc = export_json_document(parse_ring_bytes(raw), session=session)
        json_path = out_dir / f"{name}.json"
        json_path.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
        written.append(json_path)

    # Ring wrap-around fixture: capacity=64, read_seq=100, write_seq=150 (wraps past 128!)
    wrap_slots = make_healthy_60fps_slots(50)
    wrap_raw = encode_ring(
        wrap_slots,
        capacity_slots=64,
        start_read_seq=100,
        dropped_records=12,
    )
    wrap_path = out_dir / "ring_wraparound.bin"
    wrap_path.write_bytes(wrap_raw)
    written.append(wrap_path)

    # Negative fixtures: corrupted magic and truncated header
    bad_magic = bytearray(wrap_raw)
    struct.pack_into("<I", bad_magic, 0, MAGIC_XETL ^ 0xFFFFFFFF)
    bad_magic_path = out_dir / "corrupted_magic.bin"
    bad_magic_path.write_bytes(bytes(bad_magic))
    written.append(bad_magic_path)

    trunc_path = out_dir / "truncated_header.bin"
    trunc_path.write_bytes(wrap_raw[:96])
    written.append(trunc_path)

    return written
