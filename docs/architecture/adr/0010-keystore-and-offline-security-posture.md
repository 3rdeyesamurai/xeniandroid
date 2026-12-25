# ADR-0010: Keystore, Offline Privacy & Security Posture

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #3, `PRD.md` v0.1 (`NFR-11`, `NFR-13..15`, `OQ-5`, `OQ-8`, `OQ-12`)

## Context
Xenia Fold 7 APK is an offline, local-only sideloaded emulator that executes JIT-compiled code and extracts user-supplied driver ZIPs. It must enforce a strict privacy, supply-chain, and signing posture from M0.

## Decision
1. **Strict Offline Posture (Zero `INTERNET` Permission):** Merged `AndroidManifest.xml` must not declare `android.permission.INTERNET` or `ACCESS_NETWORK_STATE` (`NFR-14`). Zero telemetry, crash reports, or update checks leave the device; diagnostic bundles are exported strictly via explicit user share intent (`FR-TEL-5`) and stripped of host paths and game content.
2. **Two-Stage Signing Keystore (Gate 1 Decision #3):**
   - **Dev / M6 Release Candidate:** Signed using a locally generated ephemeral/dev keystore outside git (never committed; enforced by `gitleaks`).
   - **Gate 4 Final Release:** Signed using the human's own release keystore supplied at Gate 4.
3. **Deterministic Unsigned APK (`OQ-8`, `GATE-C10`):** Build determinism is verified on the **unsigned release APK** (fixed ZIP timestamps, sorted entries, reproducible Cargo/CMake flags, stripped build paths via `--remap-path-prefix` / `-ffile-prefix-map`). Signing is applied as the final step.
4. **Supply-Chain & Legal Hygiene:**
   - `cargo-audit` and `gitleaks` run in `ci-local.sh` (`GATE-C11`).
   - Zero copyrighted ROMs/BIOS/keys in repo, tests, or APK (`NG-2`).
   - `THIRD_PARTY_NOTICES.md` and an in-app Notices screen attribute Xenia (BSD-3), Mesa Turnip (MIT), and Rust crates (`NFR-13`); `libadrenotools` and Oboe are not in the tree. Today `THIRD_PARTY_NOTICES.md` exists at the repo root but covers only the shipped Rust crate `rtrb`. The APK packages no notices and has no Notices screen; both are open follow-ups before public distribution.

## Consequences
- **Positive:** Strong user privacy guarantee verifiable by inspecting the APK manifest; clean separation of dev/RC vs production signing keys; verifiable reproducible builds.
- **Negative:** In-app driver downloads are intentionally out of scope for v1 (users import ZIPs via SAF or use the bundled Turnip build).

## Verification
- `check-no-internet-perm.sh`, `check-apk-determinism.sh`, `cargo-audit`, `gitleaks`, and AppSec Phase 3 audit.
