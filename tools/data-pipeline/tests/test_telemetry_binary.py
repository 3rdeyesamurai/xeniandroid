"""Tests for telemetry_ring binary wire parser, encoder, and exporters."""

from __future__ import annotations

import json
import struct
from pathlib import Path

import pytest

from xenia_data.telemetry.binary import (
    FLAG_HUD_ON,
    FLAG_SYSMEM_FALLBACK,
    FLAG_THERMAL_MODE,
    HEADER_SIZE_BYTES,
    MAGIC_XETL,
    SLOT_SIZE_BYTES,
    SessionMetadata,
    TelemetryRingError,
    TelemetryRingHeader,
    TelemetrySlot,
    encode_ring,
    export_csv,
    export_json_document,
    export_jsonl,
    parse_ring_bytes,
    parse_ring_file,
)
from xenia_data.telemetry.validator import validate_telemetry_document

FIXTURES_DIR = Path(__file__).resolve().parent.parent / "fixtures"


def test_header_and_slot_exact_byte_sizes_and_offsets() -> None:
    header = TelemetryRingHeader(
        magic=MAGIC_XETL,
        version_major=1,
        version_minor=0,
        capacity_slots=4096,
        slot_size_bytes=64,
        write_seq=10,
        dropped_records=2,
        read_seq=3,
    )
    raw_h = header.to_bytes()
    assert len(raw_h) == HEADER_SIZE_BYTES == 192
    # Verify exact cache-line offsets per telemetry_ring.md
    assert struct.unpack_from("<I", raw_h, 0)[0] == 0x5845544C
    assert struct.unpack_from("<H", raw_h, 4)[0] == 1
    assert struct.unpack_from("<H", raw_h, 6)[0] == 0
    assert struct.unpack_from("<I", raw_h, 8)[0] == 4096
    assert struct.unpack_from("<I", raw_h, 12)[0] == 64
    assert struct.unpack_from("<Q", raw_h, 64)[0] == 10  # CL1: write_seq
    assert struct.unpack_from("<Q", raw_h, 72)[0] == 2   # CL1: dropped_records
    assert struct.unpack_from("<Q", raw_h, 128)[0] == 3  # CL2: read_seq

    slot = TelemetrySlot(
        timestamp_ns=1_000_000_000,
        frame_index=42,
        frame_time_us=16667,
        cpu_work_us=5100,
        gpu_work_us=9200,
        thermal_headroom_x1000=850,
        thermal_tier=1,
        record_kind=1,
        gmem_loads=3,
        gmem_stores=2,
        fbo_switches=5,
        shader_stalls=1,
        audio_underruns_delta=0,
        io_read_stalls_delta=2,
        jit_cache_used_kib=24576,
        pipeline_cache_hit_permille=975,
        adpf_target_fps=60,
        flags=FLAG_THERMAL_MODE | FLAG_HUD_ON,
    )
    raw_s = slot.to_bytes()
    assert len(raw_s) == SLOT_SIZE_BYTES == 64
    assert struct.unpack_from("<Q", raw_s, 0)[0] == 1_000_000_000
    assert struct.unpack_from("<Q", raw_s, 8)[0] == 42
    assert struct.unpack_from("<I", raw_s, 16)[0] == 16667
    assert struct.unpack_from("<H", raw_s, 28)[0] == 850
    assert raw_s[30] == 1  # thermal_tier
    assert raw_s[31] == 1  # record_kind
    assert struct.unpack_from("<I", raw_s, 44)[0] == 24576
    assert struct.unpack_from("<H", raw_s, 48)[0] == 975
    assert raw_s[50] == 60
    assert raw_s[51] == (FLAG_THERMAL_MODE | FLAG_HUD_ON)

    decoded = TelemetrySlot.from_bytes(raw_s)
    assert decoded == slot
    assert decoded.thermal_mode_active is True
    assert decoded.sysmem_fallback_active is False
    assert decoded.hud_on is True


def test_ring_wraparound_and_dropped_records() -> None:
    parsed = parse_ring_file(FIXTURES_DIR / "ring_wraparound.bin")
    assert parsed.header.capacity_slots == 64
    assert parsed.header.read_seq == 100
    assert parsed.header.write_seq == 150
    assert parsed.dropped_records == 12
    assert len(parsed.slots) == 50
    assert [s.frame_index for s in parsed.slots] == list(range(1, 51))


def test_sequence_gap_detection() -> None:
    slots = [
        TelemetrySlot(
            timestamp_ns=1_000_000_000 + i * 16_667_000,
            frame_index=frame_idx,
            frame_time_us=16667,
            cpu_work_us=5000,
            gpu_work_us=8000,
            thermal_headroom_x1000=400,
            thermal_tier=0,
            record_kind=1,
            gmem_loads=2,
            gmem_stores=2,
            fbo_switches=4,
            shader_stalls=0,
            audio_underruns_delta=0,
            io_read_stalls_delta=0,
            jit_cache_used_kib=16384,
            pipeline_cache_hit_permille=990,
            adpf_target_fps=60,
            flags=FLAG_SYSMEM_FALLBACK,
        )
        for i, frame_idx in enumerate([1, 2, 5, 6, 10])
    ]
    parsed = parse_ring_bytes(encode_ring(slots, capacity_slots=16))
    assert parsed.sequence_gaps == (5 - 2 - 1) + (10 - 6 - 1) == 5


@pytest.mark.parametrize(
    ("fixture_name", "match"),
    [
        ("corrupted_magic.bin", "Invalid telemetry_ring magic"),
        ("truncated_header.bin", "Truncated telemetry_ring header"),
    ],
)
def test_corrupted_and_truncated_fixtures_fail(fixture_name: str, match: str) -> None:
    with pytest.raises(TelemetryRingError, match=match):
        parse_ring_file(FIXTURES_DIR / fixture_name)


def test_rejects_non_power_of_two_capacity_and_bad_version() -> None:
    raw = bytearray(parse_ring_file(FIXTURES_DIR / "ring_wraparound.bin").header.to_bytes())
    raw.extend(b"\x00" * (64 * 64))
    struct.pack_into("<I", raw, 8, 48)  # non-power-of-2 capacity
    with pytest.raises(TelemetryRingError, match="power of 2"):
        parse_ring_bytes(bytes(raw))

    struct.pack_into("<I", raw, 8, 64)
    struct.pack_into("<H", raw, 4, 2)  # unsupported major version
    with pytest.raises(TelemetryRingError, match="Unsupported telemetry_ring major version"):
        parse_ring_bytes(bytes(raw))


def test_json_jsonl_csv_exports_are_valid() -> None:
    parsed = parse_ring_file(FIXTURES_DIR / "healthy_60fps.bin")
    doc = export_json_document(parsed, session=SessionMetadata(title_id="544307D5"))
    res = validate_telemetry_document(doc)
    assert res.valid, res.errors

    jsonl = export_jsonl(parsed)
    lines = [line for line in jsonl.splitlines() if line.strip()]
    assert len(lines) == len(parsed.slots)
    assert json.loads(lines[0])["frame_index"] == 1

    csv_text = export_csv(parsed)
    csv_lines = csv_text.splitlines()
    assert csv_lines[0] == "# schema_version=1.0.0"
    assert len(csv_lines) == len(parsed.slots) + 2


def test_flags_bitmask_round_trip_binary_to_json_and_validator() -> None:
    expected_flags = FLAG_THERMAL_MODE | FLAG_SYSMEM_FALLBACK | FLAG_HUD_ON  # 0x07
    slot = TelemetrySlot(
        timestamp_ns=1_234_567_890,
        frame_index=1,
        frame_time_us=33333,
        cpu_work_us=10000,
        gpu_work_us=18000,
        thermal_headroom_x1000=820,
        thermal_tier=1,
        record_kind=1,
        gmem_loads=4,
        gmem_stores=4,
        fbo_switches=6,
        shader_stalls=0,
        audio_underruns_delta=0,
        io_read_stalls_delta=0,
        jit_cache_used_kib=20480,
        pipeline_cache_hit_permille=950,
        adpf_target_fps=30,
        flags=expected_flags,
    )
    raw = encode_ring([slot], capacity_slots=16)
    parsed = parse_ring_bytes(raw)
    assert parsed.slots[0].flags == expected_flags

    doc = export_json_document(parsed, session=SessionMetadata(title_id="544307D5"))
    assert doc["records"][0]["flags"] == expected_flags
    res = validate_telemetry_document(doc)
    assert res.valid, res.errors
