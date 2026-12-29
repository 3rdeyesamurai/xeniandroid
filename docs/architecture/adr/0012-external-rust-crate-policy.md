# ADR-0012: External Rust Crate Policy

- **Status:** Accepted (owner decision, 2026-12-24)
- **Date:** 2026-12-24
- **Inputs:** owner decision 3 of 2026-12-24 ("use real external crates where they replace hand-rolled code"), [ADR-0005](0005-twelve-crate-rust-workspace.md) amendment 1, [ADR-0010](0010-keystore-and-offline-security-posture.md) (`cargo-audit`, `GATE-C11`), [ADR-0011](0011-emulator-host-and-vulkan-loader-baseline.md) (Vulkan loader), [`../perf-60fps.md`](../perf-60fps.md), the memory-architecture paper behind M5 ("Rust Memory Management for Compression and Binning ... at 60 FPS")

## Context
Until commit `484985e` the Cargo workspace had no external crate: `Cargo.lock` lists only the workspace's own path crates. M5 added hand-rolled copies of well-known data structures: a TLSF-style offset allocator and a generational arena in `gpu_mem_pool`, and an SPSC ring in `audio_pipeline`. These copies have defects that the maintained crates do not have (see [`../perf-60fps.md`](../perf-60fps.md) section 3). The owner decided to use the real crates where they replace hand-rolled code. Nothing so far says which crates are allowed, in which workspace crate, at which version, or under which rules.

Constraints that any external crate must respect:
- The shipped library is a `staticlib` linked into `libxenia_android_core.so`. Release builds use `panic = "abort"`, and nothing may panic across the FFI (`RK-12`).
- No shipped `.so` may list `libvulkan.so` in `DT_NEEDED` (`NG-5`, `GATE-C6`). Vulkan is opened at run time and passed to the core through Patch P1's injected handle.
- Release builds must have no SVE/SVE2 instructions (`GATE-C5`). Pure Rust crates build with the workspace's `-sve,-sve2` flags. A C or assembly dependency would need its own check.
- Unsigned release APKs must be byte-identical across builds (`GATE-C10`). The Gradle Rust build already passes `--locked` (`emulator-core/build.gradle.kts`).
- `cargo-audit` must be clean (`GATE-C11`).

## Decision

### 1. Allowed crates
Only the crates in this table may appear in `Cargo.lock`, apart from the workspace's own path crates. Each crate may be used only by the workspace crate named next to it. Versions are pinned with an exact requirement (`"=x.y.z"`) in that crate's `Cargo.toml`, and `Cargo.lock` pins every transitive dependency and its checksum.

| External crate | Pin | Used by | Kind | Replaces | Transitive crates (also allowed) | Ships in the APK |
|---|---|---|---|---|---|---|
| `offset-allocator` | `=0.2.0` | `gpu_mem_pool` | normal | the hand-rolled `OffsetAllocator` (256-bin offset allocator) | `log 0.4`, `nonmax 0.5` | No (`gpu_mem_pool` is not linked into the runtime; ADR-0005 amendment 1) |
| `slotmap` | `=1.1.1` | `gpu_mem_pool` | normal, default features (the optional `serde` feature stays off) | the hand-rolled generational slot table in `ZeroAllocTextureCache` | `version_check` (build script only) | No (as above) |
| `rtrb` | `=0.4.1` | `audio_pipeline` | normal, default features | the ring storage and indices of the hand-rolled `AudioSpscRing` | none | Yes |
| `assert_no_alloc` | `=1.1.2` | `audio_pipeline`, `writewatch_tracker`, `exception_bridge`, `gpu_mem_pool`, `xenos_texture` | `[dev-dependencies]` only | nothing (test-only allocation guard) | none | No (dev-dependencies are never linked into the library) |

Use the transitive versions that `cargo` resolves when the direct crate is first added, then keep them fixed with `--locked`. Run `cargo update` only for a named package (`cargo update -p <crate> --precise <version>`), with the change recorded in this ADR.

### 2. Crates considered and not adopted
| Crate | Decision | Reason |
|---|---|---|
| `rlsf 0.2.3` (TLSF) | Deferred | No hand-rolled TLSF exists to replace and no Rust code needs per-thread scratch memory today. Shader IR, command recording and scratch buffers belong to upstream C++. Adopt it only with its first caller. It also brings `libc`, `cfg-if`, `const-default` and `rustversion` into the graph. |
| `gpu-allocator 0.28.0` + `ash 0.38` | Deferred | Every `VkDeviceMemory` is allocated by upstream C++ (`src/xenia/ui/vulkan/`, `src/xenia/gpu/vulkan/`). No Rust code owns Vulkan memory. If Rust ever does, `ash` must be used with `default-features = false, features = ["loaded"]`, and its entry must come from the injected `PFN_vkGetInstanceProcAddr` (Patch P1). `ash` must never link `libvulkan.so`, and `ash::Entry::load()` (which calls `dlopen` itself) must not be used. |
| `seize 0.5.1` | Rejected | Only two Rust structures are retired while other threads may still read them: the audio engine (`audio_pipeline::swap_audio_engine`) and the write-watch handle slots (`writewatch_tracker`). Their readers run in the AAudio callback and in a `SIGSEGV` handler. `seize` registers threads in thread-local state on first use, which is neither async-signal-safe nor real-time safe. Both structures already free memory on the control thread after the readers have quiesced. The paper's targets (guest page tables, descriptor caches, code caches) are upstream C++. |
| `basedrop 0.1.3`, `rtrb_basedrop 0.1.2` | Rejected | The audio callback never frees memory. `swap_audio_engine` drops the old engine on the control thread under `AUDIO_LIFECYCLE_LOCK`, after `AUDIO_ACTIVE_READERS` reaches zero. A deferred collector would add a second reclamation scheme for the same guarantee. |
| `ruzstd 0.9.1` | Rejected | No Rust code reads Zstandard data. Upstream reads ZArchive `.zar` images with its bundled `zarchive` reader (`src/xenia/vfs/devices/disc_zarchive_device.cc`). `pipeline_cache_store` has its own blob codec and is not connected to the core (root `README.md`, "Known gaps"). |
| `xenon_lzx 0.6.0` | Rejected | It was 10 days old with 80 downloads when evaluated, and upstream already decompresses XEX LZX (`src/xenia/cpu/lzx.cc`, mspack). |
| `xenolith` (`x360-xenos-texture`) | Rejected | It is not published on crates.io. The upstream functions it duplicates (`texture_address.h` `Tiled2D`/`Tiled3D`, `texture_util.cc` `GetPackedMipOffset`) are ported directly into `xenos_texture` and tested against upstream's formulas. |
| `hardware-buffer` (AHardwareBuffer) | Rejected | The paper itself records zero-copy AHardwareBuffer as a dead end on Adreno 830 and Mali. Shared memory belongs to upstream C++. |

### 3. Rules
1. **One owner per crate.** An external crate may be used only by the workspace crate this ADR names. Using it from another crate, or adding a new external crate, requires an amendment to this ADR on an `arch/contract-<slug>` branch.
2. **Exact pins and `--locked`.** Write each direct dependency as `"=x.y.z"`. Every `cargo` invocation in CI and Gradle uses `--locked` (`ci-local.sh` `gate_test`, `emulator-core/build.gradle.kts`). Never hand-edit `Cargo.lock`. If two branches both add packages, take one side's `Cargo.lock` and run `cargo check --workspace` so cargo adds only the missing entries. Never run a blanket `cargo update`.
3. **No C, C++ or assembly dependencies without approval.** A crate whose graph builds or links foreign code (a `cc`/`cmake` build script, a `-sys` crate, `links =`) needs an ADR amendment. The amendment must name the `GATE-C5` (SVE) and `GATE-C10` (reproducibility) evidence for that code. The allowed set above is pure Rust. `libc` arrives only through deferred `rlsf`.
4. **No `libvulkan` linkage.** No crate may link `libvulkan.so` or load it on its own. Any Vulkan binding uses `ash` with `features = ["loaded"]` only, built from the injected `vkGetInstanceProcAddr` (`NG-5`, `GATE-C6`, ADR-0011).
5. **`unsafe` containment still applies.** A crate with `#![forbid(unsafe_code)]` may depend on an external crate that uses `unsafe` internally, but it may not call any `unsafe fn` of that crate. External crates count as audited third-party code. They are covered by `cargo-audit` (`GATE-C11`), not by `check-unsafe-safety.sh`.
6. **`assert_no_alloc` only behind a test feature.** Declare it under `[dev-dependencies]`. Each crate that uses it declares an empty `alloc_guard = []` feature. The allocator is registered only in that crate's unit-test binary:
   ```rust
   #[cfg(all(test, feature = "alloc_guard"))]
   #[global_allocator]
   static ALLOC_GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;
   ```
   Guarded tests wrap the hot closure in `assert_no_alloc::assert_no_alloc(|| ...)` and are marked `#[cfg(feature = "alloc_guard")]`. CI runs `cargo test --workspace --locked --features alloc_guard` (`ci-local.sh` `gate_alloc_guard`). The library, the `staticlib` and the Gradle build never enable the feature. `#[global_allocator]` is allowed nowhere else in the workspace.
7. **No panics across the FFI.** An external crate whose API can panic is called only from code that validates first. Release builds abort on panic, so these are crash bugs, not error paths. The known cases:
   - `slotmap` panics when the slot count passes `u32::MAX`.
   - `rtrb::RingBuffer::new` panics on capacity overflow.
   - `offset-allocator 0.2.0`: `Allocator::with_max_allocs` asserts `max_allocs < u32::MAX - 1` (`src/lib.rs:154`). `gpu_mem_pool` keeps below it by clamping `max_entries` to `MAX_CACHE_ENTRIES` (`crates/gpu_mem_pool/src/lib.rs:51,74`).
   - `offset-allocator` double free: the crate documents it as unspecified ("may or may not panic", `src/lib.rs:301-302`). In 0.2.0, `Allocator::free` runs `assert!(used)` in every build profile (`src/lib.rs:317`). Freeing an `Allocation` whose node is still free therefore panics, which aborts the process. Once a later `allocate` has reused that node, the stale `Allocation` passes the assert and frees the new owner's region with no diagnostic. That later corruption is the worse outcome.
   
   So callers must treat any second free as forbidden, not as a detectable error. `gpu_mem_pool` hands each `OffsetAlloc` back exactly once:
   - on eviction;
   - in `reclaim`;
   - in `Err((CacheError::Full, slice))` from `insert`.
   
   Its `free_slice` documents the panic.
8. **Fetching.** The first build of a clean clone downloads the pinned crates from crates.io, and the `Cargo.lock` checksums verify them. Offline or container builds must run `cargo fetch --locked` while network access is available. The provisioning scripts own that step.
9. **Licences.** Allowed licences are MIT, Apache-2.0, Zlib and BSD-2/3-Clause. BSD-1-Clause is also allowed, but only for `[dev-dependencies]` that never link into the library, `staticlib` or APK. Today that means only `assert_no_alloc 1.1.2`. The licences resolved today:
   - `offset-allocator`: MIT
   - `slotmap`: Zlib
   - `rtrb`, `log` and `nonmax`: MIT OR Apache-2.0
   - `version_check`: MIT/Apache-2.0
   - `assert_no_alloc`: BSD-1-Clause
   
   AppSec checks the resolved graph with `cargo tree --workspace --locked --format "{p} {l}"` when a crate is added. The notice of every crate that ships (today only `rtrb 0.4.1`, MIT) is kept in [`THIRD_PARTY_NOTICES.md`](../../../THIRD_PARTY_NOTICES.md) at the repo root, updated from `cargo tree --locked -p xenia-android-runtime -e normal`. The APK does not carry it yet: no notices file is packaged and there is no licences screen. Packaging it into the APK is an open follow-up before public distribution. The licence check is manual today. Follow-up (not done): enforce the list with `cargo-deny` (`[licenses] allow` plus a BSD-1-Clause exception scoped to `assert_no_alloc`, and `[bans]` for the Decision 1 set) as a CI gate.

## Consequences
- **Positive:** The defects in the hand-rolled allocator, arena and ring go away. These are an unbounded node list, a cache that leaks the caller's slice when full, and a retire queue that nothing fills. Maintained crates replace them, and their Miri and test coverage come with them. Only `rtrb` ships. The two library-only crates stay out of the APK until a production caller exists. CI can check the "no allocation on the hot path" rule.
- **Negative:** A clean build now needs crates.io or a prefetched cargo cache. `cargo-audit` now has real input, so a new advisory can fail `GATE-C11` without a code change. Two branches that each add a dependency must reconcile `Cargo.lock` by the rule above.

## Alternatives Considered
- **Keep zero external crates and fix the hand-rolled copies:** Rejected by the owner (decision 3). The copies already had correctness bugs that the maintained crates do not have.
- **Vendor crates into the repository (`cargo vendor`):** Rejected for now. It adds third-party source to review and keep up to date, and the `Cargo.lock` checksums already pin the content. Revisit it if the build machine loses network access.
- **One workspace-wide `[workspace.dependencies]` table:** Not used. Per-crate `"=x.y.z"` pins keep each workspace crate's `Cargo.toml` the only file a change touches, so parallel work on different crates does not conflict in the root manifest.

## Verification
- `cargo tree --workspace --locked -e normal,build` shows only the crates in Decision 1 and their listed transitive crates. `cargo tree -p xenia-android-runtime -e normal` shows only `rtrb` as an external crate.
- `cargo audit` (`GATE-C11`) reports no vulnerability.
- `cargo test --workspace --locked --features alloc_guard` passes (`ci-local.sh` gate `C2d`).
- `scripts/ci/check-no-libvulkan.sh` (`GATE-C6`) and `scripts/ci/check-zero-sve.sh` (`GATE-C5`) pass on the APK built after the change.
- `rg -n "global_allocator" emulator-core/src/main/rust/crates` matches only lines under `#[cfg(all(test, feature = "alloc_guard"))]`.
