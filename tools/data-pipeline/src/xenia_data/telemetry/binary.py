"""Binary wire parser and encoder for telemetry_ring.

Matches docs/architecture/contracts/telemetry_ring.md (Schema Version 1.0.0):
- TelemetryRingHeader: #[repr(C, align(64))], 192 bytes (3 x 64B cache lines), little-endian
- TelemetrySlot:       #[repr(C, align(64))],  64 bytes (1 x 64B cache line), little-endian
"""

from __future__ import annotations

import csv
import io
import json
import statistics
import struct
from dataclasses import dataclass
from pathlib import Path
from typing import Any

SCHEMA_VERSION = "1.0.0"
MAGIC_XETL = 0x5845544C  # "XETL"
SUPPORTED_VERSION_MAJOR = 1
HEADER_SIZE_BYTES = 192
SLOT_SIZE_BYTES = 64

# 3 cache lines (64B each):
# CL0: magic(u32), version_major(u16), version_minor(u16), capacity_slots(u32),
#      slot_size_bytes(u32), _pad0(48B)
# CL1: write_seq(u64), dropped_records(u64), _pad1(48B)
# CL2: read_seq(u64), _pad2(56B)
_HEADER_STRUCT = struct.Struct("<IHHII48sQQ48sQ56s")
assert _HEADER_STRUCT.size == HEADER_SIZE_BYTES

# 64-byte slot layout:
# 0..8   timestamp_ns(u64)
# 8..16  frame_index(u64)
# 16..20 frame_time_us(u32)
# 20..24 cpu_work_us(u32)
# 24..28 gpu_work_us(u32)
# 28..30 thermal_headroom_x1000(u16)
# 30     thermal_tier(u8)
# 31     record_kind(u8)
# 32..34 gmem_loads(u16)
# 34..36 gmem_stores(u16)
# 36..38 fbo_switches(u16)
# 38..40 shader_stalls(u16)
# 40..42 audio_underruns_delta(u16)
# 42..44 io_read_stalls_delta(u16)
# 44..48 jit_cache_used_kib(u32)
# 48..50 pipeline_cache_hit_permille(u16)
# 50     adpf_target_fps(u8)
# 51     flags(u8)
# 52..64 _reserved(12B)
_SLOT_STRUCT = struct.Struct("<QQIIIHBBHHHHHHIHBB12s")
assert _SLOT_STRUCT.size == SLOT_SIZE_BYTES

RECORD_KIND_MAP: dict[int, str] = {
    1: "frame",
    2: "thermal",
    3: "audio",
    4: "cache",
}
RECORD_KIND_REVERSE: dict[str, int] = {v: k for k, v in RECORD_KIND_MAP.items()}

VALID_THERMAL_TIERS = frozenset({0, 1, 2})
VALID_ADPF_TARGET_FPS = frozenset({20, 24, 30, 60})

FLAG_THERMAL_MODE = 1 << 0
FLAG_SYSMEM_FALLBACK = 1 << 1
FLAG_HUD_ON = 1 << 2

CSV_COLUMNS = [
    "timestamp_ns",
    "frame_index",
    "record_kind",
    "frame_time_us",
    "cpu_work_us",
    "gpu_work_us",
    "thermal_headroom",
    "thermal_tier",
    "adpf_target_fps",
    "gmem_loads",
    "gmem_stores",
    "fbo_switches",
    "shader_stalls",
    "audio_underruns_delta",
    "io_read_stalls_delta",
    "jit_cache_used_kib",
    "pipeline_cache_hit_permille",
    "flags",
]


class TelemetryRingError(ValueError):
    """Raised when a binary telemetry_ring buffer fails structural validation."""


@dataclass(frozen=True, slots=True)
class TelemetryRingHeader:
    magic: int
    version_major: int
    version_minor: int
    capacity_slots: int
    slot_size_bytes: int
    write_seq: int
    dropped_records: int
    read_seq: int

    def validate(self) -> None:
        if self.magic != MAGIC_XETL:
            raise TelemetryRingError(
                f"Invalid telemetry_ring magic: 0x{self.magic:08X} (expected 0x{MAGIC_XETL:08X})"
            )
        if self.version_major != SUPPORTED_VERSION_MAJOR:
            raise TelemetryRingError(
                f"Unsupported telemetry_ring major version: {self.version_major} "
                f"(supported: {SUPPORTED_VERSION_MAJOR})"
            )
        if self.slot_size_bytes != SLOT_SIZE_BYTES:
            raise TelemetryRingError(
                f"Invalid slot_size_bytes: {self.slot_size_bytes} (expected {SLOT_SIZE_BYTES})"
            )
        if self.capacity_slots == 0 or (self.capacity_slots & (self.capacity_slots - 1)) != 0:
            raise TelemetryRingError(
                f"capacity_slots must be a non-zero power of 2, got {self.capacity_slots}"
            )
        pending = (self.write_seq - self.read_seq) & 0xFFFFFFFFFFFFFFFF
        if pending > self.capacity_slots:
            raise TelemetryRingError(
                f"Corrupted ring cursors: write_seq={self.write_seq}, read_seq={self.read_seq}, "
                f"pending={pending} exceeds capacity_slots={self.capacity_slots}"
            )

    def to_bytes(self) -> bytes:
        self.validate()
        return _HEADER_STRUCT.pack(
            self.magic,
            self.version_major,
            self.version_minor,
            self.capacity_slots,
            self.slot_size_bytes,
            b"\x00" * 48,
            self.write_seq,
            self.dropped_records,
            b"\x00" * 48,
            self.read_seq,
            b"\x00" * 56,
        )

    @classmethod
    def from_bytes(cls, data: bytes) -> TelemetryRingHeader:
        if len(data) < HEADER_SIZE_BYTES:
            raise TelemetryRingError(
                f"Truncated telemetry_ring header: got {len(data)} bytes, "
                f"need at least {HEADER_SIZE_BYTES}"
            )
        (
            magic,
            version_major,
            version_minor,
            capacity_slots,
            slot_size_bytes,
            _pad0,
            write_seq,
            dropped_records,
            _pad1,
            read_seq,
            _pad2,
        ) = _HEADER_STRUCT.unpack_from(data, 0)
        header = cls(
            magic=magic,
            version_major=version_major,
            version_minor=version_minor,
            capacity_slots=capacity_slots,
            slot_size_bytes=slot_size_bytes,
            write_seq=write_seq,
            dropped_records=dropped_records,
            read_seq=read_seq,
        )
        header.validate()
        return header


@dataclass(frozen=True, slots=True)
class TelemetrySlot:
    timestamp_ns: int
    frame_index: int
    frame_time_us: int
    cpu_work_us: int
    gpu_work_us: int
    thermal_headroom_x1000: int
    thermal_tier: int
    record_kind: int
    gmem_loads: int
    gmem_stores: int
    fbo_switches: int
    shader_stalls: int
    audio_underruns_delta: int
    io_read_stalls_delta: int
    jit_cache_used_kib: int
    pipeline_cache_hit_permille: int
    adpf_target_fps: int
    flags: int = 0

    def validate(self) -> None:
        if self.record_kind not in RECORD_KIND_MAP:
            raise TelemetryRingError(
                f"Invalid record_kind={self.record_kind} "
                f"(expected one of {sorted(RECORD_KIND_MAP)})"
            )
        if self.thermal_tier not in VALID_THERMAL_TIERS:
            raise TelemetryRingError(
                f"Invalid thermal_tier={self.thermal_tier} (expected 0, 1, or 2)"
            )
        if self.adpf_target_fps not in VALID_ADPF_TARGET_FPS:
            raise TelemetryRingError(
                f"Invalid adpf_target_fps={self.adpf_target_fps} "
                f"(expected one of {sorted(VALID_ADPF_TARGET_FPS)})"
            )
        if not (0 <= self.thermal_headroom_x1000 <= 2000):
            raise TelemetryRingError(
                f"thermal_headroom_x1000={self.thermal_headroom_x1000} out of range 0..2000"
            )
        if not (0 <= self.pipeline_cache_hit_permille <= 1000):
            raise TelemetryRingError(
                f"pipeline_cache_hit_permille={self.pipeline_cache_hit_permille} "
                "out of range 0..1000"
            )

    @property
    def record_kind_name(self) -> str:
        return RECORD_KIND_MAP[self.record_kind]

    @property
    def thermal_headroom(self) -> float:
        return round(self.thermal_headroom_x1000 / 1000.0, 3)

    @property
    def thermal_mode_active(self) -> bool:
        return bool(self.flags & FLAG_THERMAL_MODE)

    @property
    def sysmem_fallback_active(self) -> bool:
        return bool(self.flags & FLAG_SYSMEM_FALLBACK)

    @property
    def hud_on(self) -> bool:
        return bool(self.flags & FLAG_HUD_ON)

    def to_bytes(self) -> bytes:
        self.validate()
        return _SLOT_STRUCT.pack(
            self.timestamp_ns,
            self.frame_index,
            self.frame_time_us,
            self.cpu_work_us,
            self.gpu_work_us,
            self.thermal_headroom_x1000,
            self.thermal_tier,
            self.record_kind,
            self.gmem_loads,
            self.gmem_stores,
            self.fbo_switches,
            self.shader_stalls,
            self.audio_underruns_delta,
            self.io_read_stalls_delta,
            self.jit_cache_used_kib,
            self.pipeline_cache_hit_permille,
            self.adpf_target_fps,
            self.flags,
            b"\x00" * 12,
        )

    @classmethod
    def from_bytes(cls, data: bytes, offset: int = 0) -> TelemetrySlot:
        if len(data) - offset < SLOT_SIZE_BYTES:
            raise TelemetryRingError(
                f"Truncated TelemetrySlot at offset {offset}: "
                f"only {len(data) - offset} bytes available"
            )
        (
            timestamp_ns,
            frame_index,
            frame_time_us,
            cpu_work_us,
            gpu_work_us,
            thermal_headroom_x1000,
            thermal_tier,
            record_kind,
            gmem_loads,
            gmem_stores,
            fbo_switches,
            shader_stalls,
            audio_underruns_delta,
            io_read_stalls_delta,
            jit_cache_used_kib,
            pipeline_cache_hit_permille,
            adpf_target_fps,
            flags,
            _reserved,
        ) = _SLOT_STRUCT.unpack_from(data, offset)
        slot = cls(
            timestamp_ns=timestamp_ns,
            frame_index=frame_index,
            frame_time_us=frame_time_us,
            cpu_work_us=cpu_work_us,
            gpu_work_us=gpu_work_us,
            thermal_headroom_x1000=thermal_headroom_x1000,
            thermal_tier=thermal_tier,
            record_kind=record_kind,
            gmem_loads=gmem_loads,
            gmem_stores=gmem_stores,
            fbo_switches=fbo_switches,
            shader_stalls=shader_stalls,
            audio_underruns_delta=audio_underruns_delta,
            io_read_stalls_delta=io_read_stalls_delta,
            jit_cache_used_kib=jit_cache_used_kib,
            pipeline_cache_hit_permille=pipeline_cache_hit_permille,
            adpf_target_fps=adpf_target_fps,
            flags=flags,
        )
        slot.validate()
        return slot

    def to_schema_record(self) -> dict[str, Any]:
        """Convert to a record dict matching telemetry_ring.schema.json (including flags)."""
        return {
            "timestamp_ns": self.timestamp_ns,
            "frame_index": self.frame_index,
            "record_kind": self.record_kind_name,
            "frame_time_us": self.frame_time_us,
            "cpu_work_us": self.cpu_work_us,
            "gpu_work_us": self.gpu_work_us,
            "thermal_headroom": self.thermal_headroom,
            "thermal_tier": self.thermal_tier,
            "adpf_target_fps": self.adpf_target_fps,
            "gmem_loads": self.gmem_loads,
            "gmem_stores": self.gmem_stores,
            "fbo_switches": self.fbo_switches,
            "shader_stalls": self.shader_stalls,
            "audio_underruns_delta": self.audio_underruns_delta,
            "io_read_stalls_delta": self.io_read_stalls_delta,
            "jit_cache_used_kib": self.jit_cache_used_kib,
            "pipeline_cache_hit_permille": self.pipeline_cache_hit_permille,
            "flags": self.flags,
        }


@dataclass(frozen=True, slots=True)
class SessionMetadata:
    title_id: str = "544307D5"
    device_model: str = "host-ci-synthetic-runner"
    host_page_size_bytes: int = 16384
    driver_name: str = "Turnip A8xx (Mesa 26.3.2+ pinned)"
    driver_sha256: str = "0" * 64
    driver_status: str = "Verified"
    tu_debug_sysmem: bool = False
    audio_mode: str = "AAudioExclusiveLowLatency"
    verification_status: str = "host_simulated"

    def to_dict(self) -> dict[str, Any]:
        return {
            "title_id": self.title_id,
            "device_model": self.device_model,
            "host_page_size_bytes": self.host_page_size_bytes,
            "driver_name": self.driver_name,
            "driver_sha256": self.driver_sha256,
            "driver_status": self.driver_status,
            "tu_debug_sysmem": self.tu_debug_sysmem,
            "audio_mode": self.audio_mode,
            "verification_status": self.verification_status,
        }


@dataclass(frozen=True, slots=True)
class ParsedRing:
    header: TelemetryRingHeader
    slots: tuple[TelemetrySlot, ...]
    sequence_gaps: int

    @property
    def dropped_records(self) -> int:
        return self.header.dropped_records


def encode_ring(
    slots: list[TelemetrySlot],
    *,
    capacity_slots: int = 4096,
    start_read_seq: int = 0,
    dropped_records: int = 0,
    version_minor: int = 0,
) -> bytes:
    """Encode a list of TelemetrySlots into a binary telemetry_ring image.

    Places slots at modulo indices (start_read_seq + i) & (capacity_slots - 1)
    to accurately exercise ring wrap-around.
    """
    if capacity_slots == 0 or (capacity_slots & (capacity_slots - 1)) != 0:
        raise TelemetryRingError(f"capacity_slots must be a power of 2, got {capacity_slots}")
    if len(slots) > capacity_slots:
        raise TelemetryRingError(
            f"Cannot fit {len(slots)} unconsumed slots into capacity_slots={capacity_slots}"
        )

    write_seq = (start_read_seq + len(slots)) & 0xFFFFFFFFFFFFFFFF
    header = TelemetryRingHeader(
        magic=MAGIC_XETL,
        version_major=SUPPORTED_VERSION_MAJOR,
        version_minor=version_minor,
        capacity_slots=capacity_slots,
        slot_size_bytes=SLOT_SIZE_BYTES,
        write_seq=write_seq,
        dropped_records=dropped_records,
        read_seq=start_read_seq & 0xFFFFFFFFFFFFFFFF,
    )
    buf = bytearray(HEADER_SIZE_BYTES + capacity_slots * SLOT_SIZE_BYTES)
    buf[0:HEADER_SIZE_BYTES] = header.to_bytes()
    mask = capacity_slots - 1
    for i, slot in enumerate(slots):
        idx = (start_read_seq + i) & mask
        off = HEADER_SIZE_BYTES + idx * SLOT_SIZE_BYTES
        buf[off : off + SLOT_SIZE_BYTES] = slot.to_bytes()
    return bytes(buf)


def parse_ring_bytes(data: bytes) -> ParsedRing:
    """Parse a binary telemetry_ring buffer from memory, handling wrap-around."""
    header = TelemetryRingHeader.from_bytes(data)
    expected_size = HEADER_SIZE_BYTES + header.capacity_slots * SLOT_SIZE_BYTES
    if len(data) < expected_size:
        raise TelemetryRingError(
            f"Truncated telemetry_ring buffer: got {len(data)} bytes, "
            f"expected at least {expected_size} bytes for capacity_slots={header.capacity_slots}"
        )

    pending = (header.write_seq - header.read_seq) & 0xFFFFFFFFFFFFFFFF
    mask = header.capacity_slots - 1
    slots: list[TelemetrySlot] = []
    for i in range(pending):
        seq = (header.read_seq + i) & 0xFFFFFFFFFFFFFFFF
        slot_idx = seq & mask
        off = HEADER_SIZE_BYTES + slot_idx * SLOT_SIZE_BYTES
        slots.append(TelemetrySlot.from_bytes(data, off))

    # Detect non-contiguous frame_index jumps among frame records
    sequence_gaps = 0
    prev_frame_idx: int | None = None
    for s in slots:
        if s.record_kind == 1:
            if prev_frame_idx is not None and s.frame_index > prev_frame_idx + 1:
                sequence_gaps += s.frame_index - prev_frame_idx - 1
            prev_frame_idx = s.frame_index

    return ParsedRing(header=header, slots=tuple(slots), sequence_gaps=sequence_gaps)


def parse_ring_file(path: Path) -> ParsedRing:
    """Parse a binary telemetry_ring dump from disk."""
    return parse_ring_bytes(path.read_bytes())


def _percentile(sorted_values: list[float], pct: float) -> float:
    if not sorted_values:
        return 0.0
    if len(sorted_values) == 1:
        return sorted_values[0]
    k = (len(sorted_values) - 1) * (pct / 100.0)
    lo = int(k)
    hi = min(lo + 1, len(sorted_values) - 1)
    frac = k - lo
    return sorted_values[lo] + frac * (sorted_values[hi] - sorted_values[lo])


def export_json_document(
    parsed: ParsedRing,
    session: SessionMetadata | None = None,
) -> dict[str, Any]:
    """Export ParsedRing into a telemetry_ring.schema.json-compliant JSON dict."""
    meta = session or SessionMetadata()
    frame_slots = [s for s in parsed.slots if s.record_kind == 1]
    frame_times_ms = sorted(s.frame_time_us / 1000.0 for s in frame_slots if s.frame_time_us > 0)

    if frame_times_ms:
        median_ft_ms = statistics.median(frame_times_ms)
        fps_median = round(1000.0 / median_ft_ms, 2) if median_ft_ms > 0 else 0.0
        ft_p95_ms = round(_percentile(frame_times_ms, 95.0), 3)
        ft_p99_ms = round(_percentile(frame_times_ms, 99.0), 3)
    else:
        fps_median = 0.0
        ft_p95_ms = 0.0
        ft_p99_ms = 0.0

    hit_rate = (
        round(
            sum(s.pipeline_cache_hit_permille for s in parsed.slots)
            / (len(parsed.slots) * 1000.0),
            4,
        )
        if parsed.slots
        else 0.0
    )
    peak_tier = max((s.thermal_tier for s in parsed.slots), default=0)

    return {
        "schema_version": SCHEMA_VERSION,
        "session": meta.to_dict(),
        "summary": {
            "frame_count": len(frame_slots),
            "dropped_records": parsed.dropped_records,
            "fps_median": fps_median,
            "frame_time_p95_ms": ft_p95_ms,
            "frame_time_p99_ms": ft_p99_ms,
            "shader_compile_stalls_total": sum(s.shader_stalls for s in parsed.slots),
            "pipeline_cache_hit_rate": hit_rate,
            "audio_underruns_total": sum(s.audio_underruns_delta for s in parsed.slots),
            "peak_thermal_tier": peak_tier,
        },
        "records": [s.to_schema_record() for s in parsed.slots],
    }


def export_jsonl(parsed: ParsedRing) -> str:
    """Export ParsedRing records as newline-delimited JSON (JSONL)."""
    lines = [json.dumps(s.to_schema_record(), separators=(",", ":")) for s in parsed.slots]
    return "\n".join(lines) + ("\n" if lines else "")


def export_csv(parsed: ParsedRing) -> str:
    """Export ParsedRing slots as CSV with leading '# schema_version=1.0.0' line."""
    buf = io.StringIO()
    buf.write(f"# schema_version={SCHEMA_VERSION}\n")
    writer = csv.DictWriter(buf, fieldnames=CSV_COLUMNS)
    writer.writeheader()
    for slot in parsed.slots:
        row = slot.to_schema_record()
        row["flags"] = slot.flags
        writer.writerow(row)
    return buf.getvalue()
