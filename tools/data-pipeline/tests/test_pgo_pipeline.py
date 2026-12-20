"""Tests for PGO profile-ingest and validation pipeline (mocked + live NDK r29)."""

from __future__ import annotations

import json
import os
import stat
from pathlib import Path

import pytest

from xenia_data.pgo.cli import main as pgo_main
from xenia_data.pgo.pipeline import (
    LLVM_PROFRAW_MAGIC_64_LE,
    PgoError,
    PgoLanguage,
    detect_llvm_profdata,
    ingest_pgo_profiles,
    parse_llvm_version,
    validate_profraw_header,
)

LIVE_NDK_PROFDATA = Path(
    "/workspace/toolchains/android-sdk/ndk/29.0.14206865/"
    "toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-profdata"
)
LIVE_RUST_PROFDATA = Path(
    "/workspace/toolchains/rustup/toolchains/1.94.1-x86_64-unknown-linux-gnu/"
    "lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-profdata"
)


def _make_stub_llvm_profdata(
    path: Path,
    *,
    llvm_version: str = "21.1.8",
    functions: list[str] | None = None,
    max_count: int = 4200,
) -> Path:
    fns = functions if functions is not None else ["xe_adpf_step", "xe_tel_push_record"]
    fn_blocks = "\n".join(
        f"  {fn}:\n    Hash: 0x0000000000000001\n    Counters: 1\n    Block counts: [{max_count}]"
        for fn in fns
    )
    script = f"""#!/usr/bin/env python3
import pathlib, sys
args = sys.argv[1:]
if "--version" in args:
    print("LLVM (http://llvm.org/):")
    print("  LLVM version {llvm_version}")
    sys.exit(0)
if args and args[0] == "merge":
    out = pathlib.Path(args[args.index("-o") + 1])
    out.write_bytes(b"MOCK_PROFDATA_V21")
    sys.exit(0)
if args and args[0] == "show":
    print("Counters:")
    print({fn_blocks!r})
    print("Functions shown: {len(fns)}")
    print("Total functions: {len(fns)}")
    print("Maximum function count: {max_count}")
    print("Total count: {max_count * max(1, len(fns))}")
    sys.exit(0)
sys.exit(2)
"""
    path.write_text(script, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return path


def _write_fake_profraw(path: Path, payload: bytes = b"\x00" * 64) -> Path:
    path.write_bytes(LLVM_PROFRAW_MAGIC_64_LE + payload)
    return path


def test_parse_llvm_version_and_profraw_header(tmp_path: Path) -> None:
    assert parse_llvm_version("LLVM version 21.0.0\n") == (21, 0, 0)
    assert parse_llvm_version("LLVM version 21.1.8\n") == (21, 1, 8)
    with pytest.raises(PgoError):
        parse_llvm_version("not-an-llvm-banner")

    good = _write_fake_profraw(tmp_path / "run1.profraw")
    assert validate_profraw_header(good) == "profraw"

    empty = tmp_path / "empty.profraw"
    empty.write_bytes(b"")
    with pytest.raises(PgoError, match="empty"):
        validate_profraw_header(empty)

    corrupt = tmp_path / "corrupt.profraw"
    corrupt.write_bytes(b"NOT_A_PROFRAW_HEADER")
    with pytest.raises(PgoError, match=r"Invalid LLVM \.profraw magic"):
        validate_profraw_header(corrupt)


def test_rust_pgo_ingest_with_stub_manifest_and_symbol_checks(tmp_path: Path) -> None:
    stub = _make_stub_llvm_profdata(
        tmp_path / "llvm-profdata-rust",
        llvm_version="21.1.8",
        functions=["xe_adpf_step", "xe_tel_push_record", "xe_writewatch_drain"],
    )
    in_dir = tmp_path / "rust_raw"
    in_dir.mkdir()
    _write_fake_profraw(in_dir / "rust_ng2_01.profraw", b"\x01" * 48)
    _write_fake_profraw(in_dir / "rust_ng2_02.profraw", b"\x02" * 48)

    out_prof = tmp_path / "out" / "rust.profdata"
    manifest = tmp_path / "out" / "pgo-manifest.json"
    res = ingest_pgo_profiles(
        language=PgoLanguage.RUST,
        input_dir=in_dir,
        output_path=out_prof,
        llvm_profdata_override=stub,
        expected_llvm_version="21.1.8",
        expected_symbols=["xe_adpf_step", "xe_tel_push_record"],
        manifest_path=manifest,
    )
    assert res.llvm_version == "21.1.8"
    assert res.output_sha256 is not None and len(res.output_sha256) == 64
    assert res.summary is not None
    assert res.summary["total_functions"] == 3
    assert manifest.is_file()
    loaded = json.loads(manifest.read_text(encoding="utf-8"))
    assert loaded["language"] == "rust"
    assert len(loaded["input_files"]) == 2


def test_prevents_cross_language_mixing_and_incompatible_llvm_major(tmp_path: Path) -> None:
    stub_23 = _make_stub_llvm_profdata(tmp_path / "llvm-profdata-23", llvm_version="23.1.5")
    in_dir = tmp_path / "raw"
    in_dir.mkdir()
    _write_fake_profraw(in_dir / "ng2_01.profraw")

    with pytest.raises(PgoError, match="Incompatible LLVM major version"):
        ingest_pgo_profiles(
            language=PgoLanguage.RUST,
            input_dir=in_dir,
            output_path=tmp_path / "rust.profdata",
            llvm_profdata_override=stub_23,
        )

    # Cross-language file naming guard
    mixed_dir = tmp_path / "mixed"
    mixed_dir.mkdir()
    _write_fake_profraw(mixed_dir / "rust_trace.profraw")
    stub_21 = _make_stub_llvm_profdata(tmp_path / "llvm-profdata-21", llvm_version="21.0.0")
    with pytest.raises(PgoError, match="Cross-language PGO mixing refused"):
        ingest_pgo_profiles(
            language=PgoLanguage.CPP,
            input_dir=mixed_dir,
            output_path=tmp_path / "cpp.profdata",
            llvm_profdata_override=stub_21,
        )


def test_zero_counts_and_missing_expected_symbols_fail(tmp_path: Path) -> None:
    in_dir = tmp_path / "raw"
    in_dir.mkdir()
    _write_fake_profraw(in_dir / "cpp_01.profraw")

    zero_stub = _make_stub_llvm_profdata(
        tmp_path / "zero", llvm_version="21.0.0", functions=["foo"], max_count=0
    )
    with pytest.raises(PgoError, match="zero execution counts"):
        ingest_pgo_profiles(
            language=PgoLanguage.CPP,
            input_dir=in_dir,
            output_path=tmp_path / "zero.profdata",
            llvm_profdata_override=zero_stub,
        )

    ok_stub = _make_stub_llvm_profdata(
        tmp_path / "ok", llvm_version="21.0.0", functions=["xe_vulkan_present"], max_count=500
    )
    with pytest.raises(PgoError, match="Expected symbol coverage"):
        ingest_pgo_profiles(
            language=PgoLanguage.CPP,
            input_dir=in_dir,
            output_path=tmp_path / "missing.profdata",
            llvm_profdata_override=ok_stub,
            expected_symbols=["xe_vulkan_present", "xe_a64_emit_block"],
            min_symbol_match_ratio=1.0,
        )


def test_dry_run_and_cli(tmp_path: Path) -> None:
    stub = _make_stub_llvm_profdata(tmp_path / "stub", llvm_version="21.0.0")
    in_dir = tmp_path / "raw"
    in_dir.mkdir()
    _write_fake_profraw(in_dir / "cpp_01.profraw")
    out_prof = tmp_path / "cpp.profdata"

    rc = pgo_main(
        [
            "ingest",
            "--lang",
            "cpp",
            "--input-dir",
            str(in_dir),
            "--output",
            str(out_prof),
            "--llvm-profdata",
            str(stub),
            "--dry-run",
        ]
    )
    assert rc == 0
    assert not out_prof.exists()


@pytest.mark.skipif(not LIVE_NDK_PROFDATA.is_file(), reason="NDK r29 llvm-profdata not present")
def test_live_ndk_r29_llvm_profdata_merge_and_show(tmp_path: Path) -> None:
    """Real end-to-end integration test against installed NDK r29 llvm-profdata (LLVM 21.0.0)."""
    detected = detect_llvm_profdata(PgoLanguage.CPP)
    assert detected.llvm_major == 21
    assert detected.path.is_file()

    in_dir = tmp_path / "cpp_proftext"
    in_dir.mkdir()
    (in_dir / "trace1.proftext").write_text(
        "# IR level Instrumentation Flag\n:ir\nxe_vulkan_present\n# Func Hash:\n12345678\n"
        "# Num Counters:\n2\n# Counter Values:\n1500\n420\n\n"
        "xe_a64_emit_block\n# Func Hash:\n87654321\n# Num Counters:\n1\n"
        "# Counter Values:\n9800\n",
        encoding="utf-8",
    )
    (in_dir / "trace2.proftext").write_text(
        "# IR level Instrumentation Flag\n:ir\nxe_vulkan_present\n# Func Hash:\n12345678\n"
        "# Num Counters:\n2\n# Counter Values:\n500\n180\n",
        encoding="utf-8",
    )

    out_prof = tmp_path / "merged_cpp.profdata"
    manifest = tmp_path / "cpp_manifest.json"
    res = ingest_pgo_profiles(
        language=PgoLanguage.CPP,
        input_dir=in_dir,
        output_path=out_prof,
        allow_proftext=True,
        expected_symbols=["xe_vulkan_present", "xe_a64_emit_block"],
        manifest_path=manifest,
    )
    assert res.llvm_version == "21.0.0"
    assert out_prof.is_file() and out_prof.stat().st_size > 0
    assert res.summary is not None
    assert res.summary["total_functions"] == 2
    assert res.summary["max_function_count"] == 9800
    assert set(res.summary["matched_expected_symbols"]) == {
        "xe_vulkan_present",
        "xe_a64_emit_block",
    }
    assert os.access(
        Path(__file__).resolve().parents[3] / "scripts" / "pgo" / "ingest-profdata.sh",
        os.X_OK,
    )


@pytest.mark.skipif(
    not LIVE_RUST_PROFDATA.is_file(),
    reason="Provisioned Rust 1.94.1 llvm-profdata not present",
)
def test_live_rust_1_94_1_llvm_profdata_merge_and_show(tmp_path: Path) -> None:
    """Real end-to-end integration test against Rust 1.94.1 llvm-tools (LLVM 21.1.8)."""
    detected = detect_llvm_profdata(PgoLanguage.RUST)
    assert detected.llvm_version == "21.1.8"
    assert detected.path.is_file()

    in_dir = tmp_path / "rust_proftext"
    in_dir.mkdir()
    (in_dir / "rust_trace.proftext").write_text(
        "# IR level Instrumentation Flag\n:ir\nxe_adpf_step\n# Func Hash:\n11223344\n"
        "# Num Counters:\n1\n# Counter Values:\n3200\n",
        encoding="utf-8",
    )
    out_prof = tmp_path / "merged_rust.profdata"
    res = ingest_pgo_profiles(
        language=PgoLanguage.RUST,
        input_dir=in_dir,
        output_path=out_prof,
        expected_llvm_version="21.1.8",
        allow_proftext=True,
        expected_symbols=["xe_adpf_step"],
    )
    assert res.llvm_version == "21.1.8"
    assert out_prof.is_file() and out_prof.stat().st_size > 0
    assert res.summary is not None
    assert res.summary["total_functions"] == 1
    assert res.summary["max_function_count"] == 3200
