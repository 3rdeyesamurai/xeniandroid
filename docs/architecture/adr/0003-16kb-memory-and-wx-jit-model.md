# ADR-0003: 16 KiB Memory Arena, Register Map & Dual-Mapped W^X JIT Model

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** `UPSTREAM-AUDIT.md` (§2, §3.1, §3.3), `PRD.md` v0.1 (`EC-2`, `EC-3`, `NFR-7`)

## Context
Galaxy Z Fold 7 runs a **16 KiB Linux kernel** on ARMv8.7-A (Oryon Gen 2) with Android SELinux W^X enforcement and Android's reserved platform register (`x18` for ShadowCallStack). Upstream `has207/xenia-edge` already implements 16 KiB host-page handling, but three Android-specific corrections and patches are required:
1. Upstream allocates a **4.5 GiB single sparse `memfd`** (`0x120000000 + granularity`: 4 GiB guest virtual + 512 MiB physical), NOT a 512 MiB `memfd` as initially assumed in the Plan.
2. Upstream defaults `writable_executable_memory = true` (RWX), which triggers Android SELinux denials, and calls `__builtin___clear_cache` only on the RW alias.
3. Upstream's `A64Backend` uses `x19 = A64BackendContext`, `x20 = PPCContext*`, `x21 = membase`, `x22–x28` allocatable, and comments list `x0–x18` as scratch (though `x18` is not currently emitted).

## Decision
1. **Runtime Page Size (`page_size` crate):** Query `sysconf(_SC_PAGESIZE)` once at startup. All host allocations, `mprotect` ranges, guard pages, and write-watch strides derive from this value. Hardcoded `4096`/`0x1000` is forbidden by CI (`check-no-4kb-hardcode.sh`) except for the single allowlisted conditional guest physical-remap constant (`NeedsPhysicalRemap()` at `0xE0000000`, tagged `// ALLOW_4KB_GUEST_OFFSET: ADR-0003`).
2. **4.5 GiB Single Sparse Guest `memfd` (Patch P2):** Rust `page_size` creates the 4.5 GiB sparse guest `memfd` and JIT `memfd` via `memfd_create(..., MFD_CLOEXEC)` (API 30+) and supplies the FDs to `memory_posix.cc`. Keep upstream `memory.cc` 16 KiB heap/translation-table logic in C++.
3. **Dual-Mapped RW/RX W^X JIT Default (Patches P3 & P4):** Set `writable_executable_memory = false` by default on Android (P3), forcing separate `MAP_SHARED` RW and RX mappings of the JIT `memfd` (using edge's OS-chosen VA + encoded rel32 fallback if fixed `0x80000000/0xA0000000` is unavailable on Android's 39-bit VA). Flush I-cache (`FlushCodeRange`) on **both** RW and RX aliases (P4). On SELinux `EACCES`/`EPERM`, abort launch cleanly with `RuntimeError::JitWxMappingDenied(errno)` (`EC-3`).
4. **ARM64 Register Map & `x18` Prohibition (Patch P5):** Adopt upstream's `x19/x20/x21` register map. Fix `a64_emitter.h` scratch comments to `x0–x17` and add a debug assert + Capstone unit test forbidding `x18/w18`.
5. **Inline `CNTVCT_EL0` Clock Guard:** Keep edge's inline `MRS CNTVCT_EL0` (`clock_no_scaling = true`, `clock_source_raw = true`), strictly guarded at emit time on `CNTFRQ_EL0 == 19.2 MHz` (50 MHz / 19.2 MHz = 125/48), falling back to the helper call if Oryon reports any other frequency.
6. **Write-Watch & Signal Handling:** Keep ARM64 `esr_context` decoding in upstream `exception_handler_posix.cc`; Rust `exception_bridge` wraps/installs the async-signal-safe `sigaltstack` trampoline and feeds 16 KiB host-page dirty marks into `writewatch_tracker`.

## Consequences
- **Positive:** Full 16 KiB compliance out of the box from `xenia-edge`; zero RWX mappings; Android ShadowCallStack safety; accurate alignment with upstream register and memory internals.
- **Negative:** 16 KiB write-watch pages are 4x coarser than 4 KiB guest pages (mitigated by `writewatch_tracker` LSE/NEON range coalescing); 39-bit Android VA alias headroom (`1<<n`, `n <= 38`) and SELinux `memfd` RX behavior are verified only by the one title run on the test phone, which uses 4 KiB pages (`m4-verification.md`); a 16 KiB kernel is unverified.

## Alternatives Considered
- **512 MiB physical-only `memfd`:** Rejected because upstream `memory.cc` maps both 4 GiB virtual and 512 MiB physical from one sparse `0x120000000` backing file; diverging would require rewriting `memory.cc`.
- **RWX JIT with `mprotect` toggling:** Rejected due to Android SELinux W^X denials and heavy TLB shootdown cost.

## Verification
- Parameterized host tests for 4 KiB / 16 KiB / 64 KiB page sizes; negative `EACCES` test for `JitWxMappingDenied`; Capstone JIT test for zero `x18/w18`; `GATE-C4` (`readelf -l >= 0x4000`); `check-no-4kb-hardcode.sh`.
