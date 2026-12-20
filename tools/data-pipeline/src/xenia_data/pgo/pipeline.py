"""PGO profile-ingest & validation pipeline wrapping llvm-profdata.

Enforces ADR-0006 separation between Rust (rustup llvm-tools, LLVM 21.1.8)
and C++ (Android NDK r29, LLVM 21.0.0) profile sets so incompatible LLVM
profile formats are never mixed.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
from dataclasses import asdict, dataclass
from enum import StrEnum
from pathlib import Path
from typing import Any

# LLVM 64-bit / 32-bit little-endian raw profile magic bytes:
# 64-bit LE: 0xff6c70726f667281 -> bytes b"\x81rforpl\xff"
# 32-bit LE: 0xff6c70726f665281 -> bytes b"\x81Rforpl\xff"
LLVM_PROFRAW_MAGIC_64_LE = b"\x81rforpl\xff"
LLVM_PROFRAW_MAGIC_32_LE = b"\x81Rforpl\xff"

_LLVM_VERSION_RE = re.compile(r"LLVM version\s+(\d+)\.(\d+)\.(\d+)")
_FUNC_HEADER_RE = re.compile(r"^\s{2}([^\s][^:]*):\s*$")
_TOTAL_FUNCS_RE = re.compile(r"^Total functions:\s*(\d+)", re.MULTILINE)
_MAX_FUNC_COUNT_RE = re.compile(r"^Maximum function count:\s*(\d+)", re.MULTILINE)
_TOTAL_COUNT_RE = re.compile(r"^Total count:\s*(\d+)", re.MULTILINE)

# Expected LLVM major version per ADR-0006 (Rust 1.94.1 = 21.1.8, NDK r29 = 21.0.0)
DEFAULT_EXPECTED_LLVM_MAJOR: dict[str, int] = {
    "cpp": 21,
    "rust": 21,
}


class PgoLanguage(StrEnum):
    CPP = "cpp"
    RUST = "rust"


class PgoError(RuntimeError):
    """Raised when PGO tool detection, merging, or validation fails."""


@dataclass(frozen=True, slots=True)
class DetectedTool:
    language: PgoLanguage
    path: Path
    llvm_version: str
    llvm_major: int
    llvm_minor: int
    llvm_patch: int
    source: str


@dataclass(frozen=True, slots=True)
class ProfileSummary:
    total_functions: int
    max_function_count: int
    total_count: int
    functions: tuple[str, ...]
    matched_expected_symbols: tuple[str, ...]
    missing_expected_symbols: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class PgoIngestResult:
    language: str
    dry_run: bool
    verification_status: str
    tool_path: str
    llvm_version: str
    input_files: list[dict[str, Any]]
    output_path: str
    output_sha256: str | None
    output_size_bytes: int
    merge_command: list[str]
    summary: dict[str, Any] | None

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_llvm_version(version_output: str) -> tuple[int, int, int]:
    """Extract (major, minor, patch) from 'llvm-profdata --version' output."""
    m = _LLVM_VERSION_RE.search(version_output)
    if not m:
        raise PgoError(
            f"Could not parse LLVM version from llvm-profdata --version output: "
            f"{version_output.strip()!r}"
        )
    return int(m.group(1)), int(m.group(2)), int(m.group(3))


def _probe_tool(path: Path, language: PgoLanguage, source: str) -> DetectedTool:
    if not path.is_file():
        raise PgoError(f"llvm-profdata binary does not exist: {path}")
    proc = subprocess.run(
        [str(path), "--version"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise PgoError(
            f"Failed to execute '{path} --version' (exit {proc.returncode}): {proc.stderr.strip()}"
        )
    major, minor, patch = parse_llvm_version(proc.stdout + "\n" + proc.stderr)
    return DetectedTool(
        language=language,
        path=path.resolve(),
        llvm_version=f"{major}.{minor}.{patch}",
        llvm_major=major,
        llvm_minor=minor,
        llvm_patch=patch,
        source=source,
    )


def _candidate_cpp_paths() -> list[tuple[Path, str]]:
    candidates: list[tuple[Path, str]] = []
    for env_var in ("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK_HOME"):
        val = os.environ.get(env_var)
        if val:
            candidates.append(
                (
                    Path(val) / "toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-profdata",
                    f"env:{env_var}",
                )
            )
    # Known local box & standard Android SDK NDK r29 locations
    xenia_tc = Path(os.environ.get("XENIA_TOOLCHAINS", "/workspace/toolchains"))
    known_ndk_roots = [
        xenia_tc / "android-sdk/ndk/29.0.14206865",
        Path("/workspace/devops-scratch/xenia-fold7/ndk-r29/android-ndk-r29"),
        Path.home() / "Android/Sdk/ndk/29.0.14206865",
        Path("/opt/android-ndk-r29"),
    ]
    for root in known_ndk_roots:
        candidates.append(
            (root / "toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-profdata", f"ndk:{root}")
        )
    return candidates


def _candidate_rust_paths() -> list[tuple[Path, str]]:
    candidates: list[tuple[Path, str]] = []
    rustc = shutil.which("rustc")
    if rustc:
        proc = subprocess.run(
            [rustc, "--print", "sysroot"],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0:
            sysroot = Path(proc.stdout.strip())
            for match in sorted(sysroot.glob("lib/rustlib/*/bin/llvm-profdata")):
                candidates.append((match, "rustc-sysroot"))

    xenia_tc = Path(os.environ.get("XENIA_TOOLCHAINS", "/workspace/toolchains"))
    rustup_roots: list[tuple[Path, str]] = []
    if "RUSTUP_HOME" in os.environ:
        rustup_roots.append((Path(os.environ["RUSTUP_HOME"]), "env:RUSTUP_HOME"))
    rustup_roots.append((xenia_tc / "rustup", f"toolchains:{xenia_tc}"))
    rustup_roots.append((Path.home() / ".rustup", "rustup-home"))
    seen: set[Path] = set()
    for root, src in rustup_roots:
        for pat in (
            "toolchains/1.94.1-*/lib/rustlib/*/bin/llvm-profdata",
            "toolchains/*/lib/rustlib/*/bin/llvm-profdata",
        ):
            for match in sorted(root.glob(pat)):
                if match not in seen:
                    seen.add(match)
                    candidates.append((match, src))
    return candidates


def detect_llvm_profdata(
    language: PgoLanguage,
    *,
    override_path: Path | None = None,
) -> DetectedTool:
    """Auto-detect the matching llvm-profdata binary for Rust or C++ NDK r29."""
    if override_path is not None:
        return _probe_tool(override_path, language, source="explicit-override")

    candidates = _candidate_cpp_paths() if language == PgoLanguage.CPP else _candidate_rust_paths()
    for path, source in candidates:
        if path.is_file():
            return _probe_tool(path, language, source=source)

    hint = (
        "Set ANDROID_NDK_HOME to NDK r29 or pass --llvm-profdata."
        if language == PgoLanguage.CPP
        else "Install rustup component 'llvm-tools' for Rust 1.94.1 or pass --llvm-profdata."
    )
    raise PgoError(f"Could not locate llvm-profdata for language={language.value}. {hint}")


def validate_profraw_header(path: Path) -> str:
    """Validate that an input profile file is non-empty and has a recognized header.

    Returns 'profraw' for binary LLVM raw profiles or 'proftext' for LLVM text profiles.
    """
    if not path.is_file():
        raise PgoError(f"Profile input does not exist: {path}")
    size = path.stat().st_size
    if size == 0:
        raise PgoError(f"Profile input is empty (0 bytes): {path}")

    head = path.read_bytes()[:16]
    if path.suffix == ".proftext":
        if b":ir" in head or b"#" in head or head[:1].isalpha():
            return "proftext"
        raise PgoError(f"Invalid .proftext header in {path}")

    if head.startswith((LLVM_PROFRAW_MAGIC_64_LE, LLVM_PROFRAW_MAGIC_32_LE)):
        return "profraw"
    raise PgoError(
        f"Invalid LLVM .profraw magic in {path.name}: got {head[:8].hex()} "
        f"(expected {LLVM_PROFRAW_MAGIC_64_LE.hex()} or {LLVM_PROFRAW_MAGIC_32_LE.hex()})"
    )


def _check_no_cross_language_mixing(language: PgoLanguage, inputs: list[Path]) -> None:
    """Prevent accidentally mixing Rust and C++ NDK profiles in a single merge."""
    other_tokens = ("rust", "cargo") if language == PgoLanguage.CPP else ("cpp", "cxx", "ndk")
    for p in inputs:
        lower = p.name.lower()
        for tok in other_tokens:
            if re.search(rf"(^|[^a-z0-9]){tok}([^a-z0-9]|$)", lower):
                raise PgoError(
                    f"Cross-language PGO mixing refused: file '{p.name}' looks like a "
                    f"'{tok}' profile, but target language is '{language.value}'. "
                    "Keep Rust (LLVM 21.1.8) and C++ NDK r29 (LLVM 21.0.0) profiles separate "
                    "per ADR-0006."
                )


def parse_profdata_show_output(
    show_stdout: str,
    *,
    expected_symbols: list[str] | None = None,
) -> ProfileSummary:
    """Parse 'llvm-profdata show --counts --all-functions' output."""
    m_funcs = _TOTAL_FUNCS_RE.search(show_stdout)
    m_max = _MAX_FUNC_COUNT_RE.search(show_stdout)
    m_total = _TOTAL_COUNT_RE.search(show_stdout)

    total_functions = int(m_funcs.group(1)) if m_funcs else 0
    max_function_count = int(m_max.group(1)) if m_max else 0
    total_count = int(m_total.group(1)) if m_total else max_function_count

    functions: list[str] = []
    for line in show_stdout.splitlines():
        m = _FUNC_HEADER_RE.match(line)
        if m:
            functions.append(m.group(1).strip())

    expected = expected_symbols or []
    matched: list[str] = []
    missing: list[str] = []
    for sym in expected:
        if any(sym in fn for fn in functions):
            matched.append(sym)
        else:
            missing.append(sym)

    return ProfileSummary(
        total_functions=total_functions,
        max_function_count=max_function_count,
        total_count=total_count,
        functions=tuple(functions),
        matched_expected_symbols=tuple(matched),
        missing_expected_symbols=tuple(missing),
    )


def ingest_pgo_profiles(
    *,
    language: PgoLanguage,
    input_dir: Path,
    output_path: Path,
    llvm_profdata_override: Path | None = None,
    expected_llvm_major: int | None = None,
    expected_llvm_version: str | None = None,
    expected_symbols: list[str] | None = None,
    min_symbol_match_ratio: float = 1.0,
    allow_proftext: bool = False,
    verification_status: str = "host_simulated",
    manifest_path: Path | None = None,
    dry_run: bool = False,
) -> PgoIngestResult:
    """Discover, validate, merge, and verify PGO profiles for Rust or C++ NDK r29."""
    if not input_dir.is_dir():
        raise PgoError(f"Input profile directory does not exist: {input_dir}")

    patterns = ["*.profraw"] + (["*.proftext"] if allow_proftext else [])
    inputs: list[Path] = []
    for pat in patterns:
        inputs.extend(sorted(input_dir.glob(pat)))
    if not inputs:
        raise PgoError(f"No profile files ({', '.join(patterns)}) found in {input_dir}")

    _check_no_cross_language_mixing(language, inputs)

    input_records: list[dict[str, Any]] = []
    for p in inputs:
        kind = validate_profraw_header(p)
        input_records.append(
            {
                "path": str(p),
                "filename": p.name,
                "kind": kind,
                "size_bytes": p.stat().st_size,
                "sha256": sha256_file(p),
            }
        )

    tool = detect_llvm_profdata(language, override_path=llvm_profdata_override)

    req_major = (
        expected_llvm_major
        if expected_llvm_major is not None
        else DEFAULT_EXPECTED_LLVM_MAJOR[language.value]
    )
    if tool.llvm_major != req_major:
        raise PgoError(
            f"Incompatible LLVM major version for {language.value}: "
            f"{tool.path} reports LLVM {tool.llvm_version}, expected major {req_major} "
            "(ADR-0006 requires LLVM 21 alignment)."
        )
    if expected_llvm_version and tool.llvm_version != expected_llvm_version:
        raise PgoError(
            f"Exact LLVM version mismatch for {language.value}: "
            f"got {tool.llvm_version}, expected {expected_llvm_version}"
        )

    merge_cmd = [
        str(tool.path),
        "merge",
        "--failure-mode=any",
        "-o",
        str(output_path),
        *[str(p) for p in inputs],
    ]

    if dry_run:
        result = PgoIngestResult(
            language=language.value,
            dry_run=True,
            verification_status=verification_status,
            tool_path=str(tool.path),
            llvm_version=tool.llvm_version,
            input_files=input_records,
            output_path=str(output_path),
            output_sha256=None,
            output_size_bytes=0,
            merge_command=merge_cmd,
            summary=None,
        )
        if manifest_path is not None:
            manifest_path.parent.mkdir(parents=True, exist_ok=True)
            manifest_path.write_text(
                json.dumps(result.to_dict(), indent=2) + "\n", encoding="utf-8"
            )
        return result

    output_path.parent.mkdir(parents=True, exist_ok=True)
    merge_proc = subprocess.run(merge_cmd, capture_output=True, text=True, check=False)
    if merge_proc.returncode != 0:
        raise PgoError(
            f"llvm-profdata merge failed (exit {merge_proc.returncode}): "
            f"{merge_proc.stderr.strip() or merge_proc.stdout.strip()}"
        )

    if not output_path.is_file() or output_path.stat().st_size == 0:
        raise PgoError(f"Merged .profdata is missing or empty: {output_path}")

    show_proc = subprocess.run(
        [str(tool.path), "show", "--counts", "--all-functions", str(output_path)],
        capture_output=True,
        text=True,
        check=False,
    )
    if show_proc.returncode != 0:
        raise PgoError(
            f"llvm-profdata show failed (exit {show_proc.returncode}): "
            f"{show_proc.stderr.strip()}"
        )

    summary = parse_profdata_show_output(show_proc.stdout, expected_symbols=expected_symbols)
    if summary.total_functions <= 0:
        raise PgoError("Merged .profdata contains 0 functions")
    if summary.max_function_count <= 0 or summary.total_count <= 0:
        raise PgoError(
            f"Merged .profdata has zero execution counts "
            f"(max={summary.max_function_count}, total={summary.total_count})"
        )

    if expected_symbols:
        ratio = len(summary.matched_expected_symbols) / len(expected_symbols)
        if ratio < min_symbol_match_ratio:
            raise PgoError(
                f"Expected symbol coverage {ratio:.2%} < required {min_symbol_match_ratio:.2%}; "
                f"missing: {list(summary.missing_expected_symbols)}"
            )

    result = PgoIngestResult(
        language=language.value,
        dry_run=False,
        verification_status=verification_status,
        tool_path=str(tool.path),
        llvm_version=tool.llvm_version,
        input_files=input_records,
        output_path=str(output_path),
        output_sha256=sha256_file(output_path),
        output_size_bytes=output_path.stat().st_size,
        merge_command=merge_cmd,
        summary=asdict(summary),
    )

    if manifest_path is not None:
        manifest_path.parent.mkdir(parents=True, exist_ok=True)
        manifest_path.write_text(
            json.dumps(result.to_dict(), indent=2) + "\n", encoding="utf-8"
        )
    return result
