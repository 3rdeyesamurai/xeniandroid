# M5 60 FPS Memory Rules: Decisions per Rule

- **Status:** Accepted (Principal Systems Architect, 2026-12-24). Binding for the M5 implementers on `fable/m5-perf-60fps`.
- **Source:** the paper "Rust Memory Management for Compression and Binning in Original Xbox and Xbox 360 Emulation on Android at 60 FPS". Only the Xbox 360 (Xenia) rules are covered. The Original Xbox rules (NV2A, xemu, MCPX, XDVDFS, QCOW2) do not apply to this project.
- **Evidence base:** upstream `has207/xenia-edge` @ `8f8d7a3c` (every upstream `file:line` below is at that commit; patches P1 to P18 do not touch the cited lines), this repository at commit `484985e`, and the owner decisions of 2026-12-24.
- **Related decisions:** [ADR-0003](adr/0003-16kb-memory-and-wx-jit-model.md) (0x1000 rule), [ADR-0005](adr/0005-twelve-crate-rust-workspace.md) amendment 1 (14 crates), [ADR-0011](adr/0011-emulator-host-and-vulkan-loader-baseline.md) (host, loader, signal ownership), [ADR-0012](adr/0012-external-rust-crate-policy.md) (external crates), FFI contracts in [contracts/ffi/](contracts/ffi/README.md).

Labels used in the decision column:
- **IMPLEMENT** `<crate>`: the implementers build or fix it. The API is in section 3.
- **ALREADY UPSTREAM** `<file:line>`: Xenia already does it. Rust must not duplicate it.
- **ALREADY IN THIS REPO**: an existing gate or module covers it.
- **REJECTED**: not done, with the evidence. "For now" means a named trigger would reopen it.

Nothing in this document is a device measurement. Every performance effect the paper reports is **unverified on device** for this project (`AGENTS.md` §7).

---

## 1. Owner decisions this document applies

1. No upstream patch for the A64 `+0x1000` bias, for KGSL `PWR_MAX`, or for an eDRAM render-target-cache rewrite. The wrong Rust copies are fixed or deleted.
2. Keep `gpu_mem_pool` and `xenos_texture` as library-only crates ([ADR-0005](adr/0005-twelve-crate-rust-workspace.md) amendment 1).
3. Use maintained external crates where they replace hand-rolled code ([ADR-0012](adr/0012-external-rust-crate-policy.md)).
4. Upstream patch P19 (`third_party/patches/xenia/p19-android-present-mode-fifo.patch`) makes FIFO the default present mode on Android.

---

## 2. Decision table

### 2.1 Guest memory topology, aliasing and write-watch

| ID | Paper rule | Decision |
|---|---|---|
| M-1 | Build 16 KiB-aligned arm64 ELF segments (`max-page-size=16384`). | **ALREADY IN THIS REPO.** `emulator-core/src/main/rust/.cargo/config.toml` passes both link args, and `GATE-C4` (`scripts/ci/check-elf-16kb.sh`) checks every `PT_LOAD`. Running on a 16 KiB kernel is unverified: the Fold 7 used so far reports 4 KiB pages. |
| M-2 | Map `0xE0000000` at file offset 0 and apply the `+0x1000` physical bias inside translated A64 loads and stores. | **ALREADY UPSTREAM.** `src/xenia/cpu/backend/a64/a64_seq_util.h:300-302` (`NeedsPhysicalRemap()` is true only when `allocation_granularity() > 0x1000`), `:306-316` (`ApplyPhysicalRemapW0`), `:324-326` (constant addresses); `src/xenia/base/memory_posix.cc:96` (`allocation_granularity()` is the page size); `src/xenia/memory.cc:510-513` and `:764-770` (`vE0000000` `host_address_offset`). **Rust: IMPLEMENT a fix in `page_size`** (API P-1). The Rust constant applies the bias unconditionally and claims an effect on A64 codegen, but Rust emits no code. It is replaced by one tagged constant and a helper that mirrors upstream's condition. No upstream patch (owner decision 1). |
| M-3 | Never create `&[u8]`/`&mut [u8]` over live guest RAM. Store the base as `*mut UnsafeCell<u8>`. | **IMPLEMENT `page_size`** (API P-2). Today `GuestMemoryArena::from_raw` is a safe function that takes any pointer and returns a `Copy + Send + Sync` value, which is unsound. No production code reads guest RAM from Rust: upstream C++ owns it. The type stays a tested building block. |
| M-4 | Cross-thread guest inspection uses relaxed 64-bit atomic chunk reads, paired with `fence(Release)` + store on the writer and load + `fence(Acquire)` on the reader. | **IMPLEMENT `page_size`** (API P-2): read and write chunk methods with exactly that fence placement. |
| M-5 | Read MMIO registers as raw integers through volatile accessors and validate them before building enums. | **ALREADY UPSTREAM** for Xenos registers: `src/xenia/cpu/mmio_handler.h:49` (`MMIOHandler`) and the GPU register file are C++. **Rust: IMPLEMENT `page_size`** (API P-3): `MmioRegister` with an `unsafe` constructor and raw `u32` access only. It has no consumer. |
| M-6 | Register the write-watch `SIGSEGV` handler with `SA_SIGINFO` so ART's libsigchain forwards foreign faults, and chain to the previous handler. | **ALREADY UPSTREAM.** `exception_handler_posix.cc` installs it, and [ADR-0011](adr/0011-emulator-host-and-vulkan-loader-baseline.md) says upstream owns `SIGSEGV`, `SIGBUS`, `SIGILL` and `SIGTRAP`. The host installs no handler. The Rust `exception_bridge` handler is never installed (its exports have no caller, see [contracts/ffi/core-runtime-and-memory.md](contracts/ffi/core-runtime-and-memory.md) section 4) and must never be installed alongside upstream's. |
| M-7 | Accept a fault only when `si_addr` lies in `[physical_membase, physical_membase + 512 MiB)`. | **REJECTED as stated.** Upstream write watches act on the virtual views. Accesses through `physical_membase_` do not trigger callbacks (`src/xenia/memory.cc:851-854`), and `vE0000000.EnableAccessCallbacks` protects a virtual view (`memory.cc:1105-1111`). That bound would therefore drop every real watch fault. Upstream already bounds faults to its own mapping and passes everything else on: `src/xenia/cpu/mmio_handler.cc:436-443` (user views) and `:444-448` (`[virtual_membase_, memory_end_]`, otherwise `return false`), installed at `memory.cc:355-357`. **Rust: IMPLEMENT a bind-time check in `exception_bridge`** (API W-1): a trampoline may be bound only to a write-watch bitmap that covers its whole `[guest_base, guest_base + len)` range. |
| M-8 | Coalesce adjacent `mprotect` ranges when unprotecting. | **ALREADY UPSTREAM.** Physical-heap access callbacks protect and unprotect whole host-page ranges (`src/xenia/memory.cc:1040-1046`, `:1698-1741`). `writewatch_tracker::drain_ranges` already merges runs in Rust and is kept for tests. |
| M-9 | Fault granularity is one host page (4-page blocks raised faults per frame). | **ALREADY UPSTREAM** (`memory.cc:1741`, `user_membase + host_page * host_page_size`) and **ALREADY IN THIS REPO** (`WriteWatchBitmap` uses `page_size::host_page_size()`). |
| M-10 | Zero-copy `AHardwareBuffer` blob as an opt-in shared-memory backend. | **REJECTED.** The paper itself records it as a dead end on Adreno 830 and Mali. Shared memory is upstream C++ (`src/xenia/gpu/shared_memory.cc`). |

### 2.2 Allocator binning

| ID | Paper rule | Decision |
|---|---|---|
| A-1 | Every Rust-allocated object handed to C needs a paired Rust deallocator. | **ALREADY IN THIS REPO.** No export hands Rust-owned memory to C: every export copies into a buffer the caller owns (`xe_rt_last_error`, `xe_tel_snapshot_hud`, `xe_ww_drain_ranges`). **`xe_rust_free_bytes` is removed.** It frees a `Box<[u8]>` that no function produces, so any call would be undefined behaviour. |
| A-2 | Use `offset-allocator` (256 float bins, O(1)) for staging belts and eDRAM ranges. | **IMPLEMENT `gpu_mem_pool`** (API G-1). The hand-rolled `OffsetAllocator` is replaced by `offset-allocator =0.2.0`. The crate is library-only: Vulkan staging and eDRAM are upstream C++. |
| A-3 | Use one thread-local `rlsf` TLSF pool per worker for shader IR, command recorders and scratch buffers. | **REJECTED for now.** No Rust code allocates per-worker scratch memory, and those subsystems are upstream C++. There is no hand-rolled TLSF to replace. Reopen when a Rust hot path needs scratch memory ([ADR-0012](adr/0012-external-rust-crate-policy.md) lists `rlsf` as deferred). |
| A-4 | Use `gpu-allocator` for `VkDeviceMemory` slabs and stay under Adreno's 1 GB single-allocation ceiling. | **REJECTED for now.** Upstream C++ allocates every `VkDeviceMemory`, and no Rust code owns Vulkan memory. If it ever does, `ash` must use `loaded` with the injected handle ([ADR-0012](adr/0012-external-rust-crate-policy.md)). The "1 GB ceiling" is the paper's observation on Adreno 750 and is unverified for Adreno 830. `MAX_ADRENO_SLAB_BYTES` is deleted with its claim. |
| A-5 | Texture cache = pre-allocated `slotmap` arena + intrusive LRU + `offset-allocator` slices, with eviction gated on Vulkan timeline values. | **IMPLEMENT `gpu_mem_pool`** (API G-2). Today's version never fills `pending_retire` (there is no retire API) and leaks the caller's slice when the table is full. |
| A-6 | Derive every `madvise(MADV_DONTNEED)` threshold from `sysconf(_SC_PAGESIZE)`. | **IMPLEMENT `page_size`** (API P-4): discards cover whole host pages only. |
| A-7 | Dense-first slab allocation: take the fullest partial slab. | **IMPLEMENT `gpu_mem_pool`** (API G-3), with the defects fixed: a slot larger than the slab, the 64-slot cap, a free that always reports "release", no double-free check, and unbounded growth. |
| A-8 | Align slab spans to exact multiples of the runtime page size. | **IMPLEMENT `gpu_mem_pool`** (API G-3): the slab size is the host page size, passed in or read from `page_size::host_page_size()`. |
| A-9 | When a cached temporary buffer larger than 64 KiB is returned, `madvise(MADV_DONTNEED)` it at once and keep the address range. | **IMPLEMENT `page_size`** (API P-4). The safe `reclaim_large_buffer(ptr, len)` (`madvise` on any pointer) and its wrapper `gpu_mem_pool::return_temp_buffer_to_cache` are deleted. An owned private mapping type replaces them. |
| A-10 | No general-purpose heap traffic inside the frame loop (Scudo lock stalls). | **IMPLEMENT** through the `alloc_guard` tests (row V-3). Upstream's frame loop is C++ and is not covered. |

### 2.3 eDRAM, render targets and tile binning

| ID | Paper rule | Decision |
|---|---|---|
| G-1 | Track eDRAM ownership as tile intervals modulo 2048 and skip transfers between regions that do not overlap. | **ALREADY UPSTREAM.** `src/xenia/gpu/render_target_cache.cc:463-481` (`ownership_ranges_`), `:1442` (lookup), `:2210` (`ChangeOwnership`, through `:2395`), `:1097` and `:2390` (wraparound). No upstream patch (owner decision 1). **`gpu_mem_pool::EdramTileTracker` is deleted.** A Rust bitset cannot test the C++ cache, has no caller, and its claim semantics (all-or-nothing range claims) are not upstream's ownership transfer. |
| G-2 | Apply `mrt_edram_used_range_clamp_to_min` on unclipped draws. | **ALREADY UPSTREAM.** `render_target_cache.cc:193` (cvar, default `true`) and `:999`. |
| G-3 | `vulkan_msaa_4x_as_2x2`. | **REJECTED.** No such cvar exists at `8f8d7a3c`; only `debug_msaa_2x_as_4x` exists (`src/xenia/gpu/vulkan/vulkan_render_target_cache.cc:276`). Adding one is a render-target-cache change in upstream C++ (owner decision 1). |
| G-4 | Use Vulkan programmable sample positions for Xenos MSAA. | **ALREADY UPSTREAM.** `src/xenia/gpu/vulkan/deferred_command_buffer.cc:77-82` (`VkSampleLocationsInfoEXT`). |
| G-5 | TBDR render graph: `VK_KHR_dynamic_rendering_local_read`, `LOAD_OP_CLEAR`, transient lazily allocated attachments, `VK_QCOM_tile_memory_heap`. | **REJECTED for Rust.** Render passes are upstream C++, and no Rust code records Vulkan commands. For reference, the presenter already uses `LOAD_OP_CLEAR` (`src/xenia/ui/vulkan/vulkan_presenter.cc:741`). |
| G-6 | When sysmem is active, never request `VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT`. | **REJECTED (nothing to apply it to).** Upstream requests neither `LAZILY_ALLOCATED` nor `TRANSIENT_ATTACHMENT` (`rg` finds no match under `src/xenia` at `8f8d7a3c`), and Rust allocates no Vulkan memory. `sanitize_vulkan_memory_properties`, the `VK_MEMORY_PROPERTY_*` copies and the `gpu_mem_pool → turnip_loader` edge are deleted. |
| G-7 | Force `TU_DEBUG=sysmem,nobin` on Adreno 830 under Turnip. | **IMPLEMENT `xenia-android-runtime`** (API R-1): keep the user toggle and the `sysmem,nobin` merge, and reword the comment. The variable is read only by Mesa Turnip. The only run on the phone used the stock Qualcomm driver (root `README.md`, "Verified and unverified"). Turnip is not usable until a hooked loader is vendored (ADR-0011), so the paper's reason (3-slice GMEM faults and ringbuffer lockups) is unverified for this project. The contract in [contracts/ffi/core-runtime-and-memory.md](contracts/ffi/core-runtime-and-memory.md) now states the merge. |
| G-8 | Per-game `TU_DEBUG` extras (`,nolrz`, `,flushall`). | **REJECTED for now.** In this repo, per-title settings come from upstream cvar presets: `app/src/main/assets/profiles/games/<TITLEID>.toml` is copied to `<filesDir>/xenia/config/<TITLEID>.config.toml` and loaded by upstream `config::LoadGameConfigForFile` (`emulator-core/src/main/cpp/host/host.cc:381` and `:427`, ADR-0011 decision 7), together with the launch's `override_toml`. They hold cvars, not environment variables, and are read at launch, after `xe_rt_init` has set the environment. A per-title variable would need a new preset key and an export before the driver reads it. With no usable Turnip, nothing would read it. Reopen together with the Turnip loader. |
| G-9 | Hold `KGSL_PROP_PWR_CONSTRAINT = PWR_MAX` from `/dev/kgsl-3d0` every 1,000 submissions. | **REJECTED.** `IOCTL_KGSL_SETPROPERTY` power constraints apply to contexts created on the same file descriptor, so an app-opened descriptor cannot affect the Vulkan driver's context. No upstream patch (owner decision 1). The `kgsl_pwr_max_submission_interval` field is removed with the swapchain-pacing export (row P-4). |
| G-10 | Turnip with Mesa MR 44838 (non-blocking KGSL fence checks). | **ALREADY IN THIS REPO** as a driver requirement ([ADR-0004](adr/0004-turnip-loader-and-driver-distribution.md) requires a Turnip build that includes it). Turnip is unusable today (ADR-0011), so there is no effect. |

### 2.4 Textures and framebuffer compression

| ID | Paper rule | Decision |
|---|---|---|
| T-1 | Keep native BC formats when `textureCompressionBC` is available. Decompress only console-only formats. | **ALREADY UPSTREAM.** `src/xenia/gpu/vulkan/vulkan_texture_cache.cc:198-199` (BC1 host format with a decompression fallback) and the per-format load shaders. |
| T-2 | Separate `BlockCount` and `TexelCount` (the BC3 3D slice-stride bug). | **IMPLEMENT `xenos_texture`** (API X-4): the newtypes and `bc_slice_stride_bytes` move from `gpu_mem_pool` into `xenos_texture`. |
| T-3 | Xenos 32×32 macro-tile and micro-tile addressing. | **ALREADY UPSTREAM** (`src/xenia/gpu/texture_address.h:174` `TiledCombine`, `:190` `Tiled2D`, `:213` `Tiled3D`; `src/xenia/gpu/texture_util.cc:474` `GetTiledOffset2D`, `:492` `GetTiledOffset3D`). **Rust: IMPLEMENT a fix in `xenos_texture`** (API X-1). The current `tiled_offset_2d` matches `GetTiledOffset2D` except for a final `>> 6`, so it returns a 64-byte unit index instead of a byte offset. Checked: over 291,840 coordinates (pitches 32 to 256, `log2(bytes per block)` 0 to 4), upstream `Tiled2D`, upstream `GetTiledOffset2D` and the Rust formula without the shift agree on every value. The doc comment's attribution to `xenolith` is wrong. |
| T-4 | Pack every mip whose shorter edge is 16 texels or less into one 4 KiB tail. | **ALREADY UPSTREAM** (`src/xenia/gpu/texture_util.h:41` `GetPackedMipLevel`, `src/xenia/gpu/texture_util.cc:123` `GetPackedMipOffset`). **Rust: IMPLEMENT a port in `xenos_texture`** (API X-2) that replaces the heuristic `packed_mip_tail_offset`. |
| T-5 | Big-endian 16-bit data and swap modes. | **ALREADY UPSTREAM** (`src/xenia/gpu/xenos.h:191-202` `enum class Endian {kNone, k8in16, k8in32, k16in32}`; `:1119-1158` `GpuSwap`). **Rust: IMPLEMENT `xenos_texture`** (API X-3), replacing the single `swap_16bit_endian_in_place`. |
| T-6 | Decode DXT5A, DXT3A and CTX1 (CTX1 to `R8G8`, reconstruct Z). | **ALREADY UPSTREAM** on the GPU: `src/xenia/gpu/shaders/texture_load_ctx1.cs.slang`, `texture_load_dxt5a_r8.cs.slang`, `texture_load_dxt3a.cs.slang`, `texture_load_dxt3aas1111_argb4.cs.slang`, `texture_load_dxn_rg8.cs.slang`. **Rust: the decoders stay test oracles only** (API X-5). `reconstruct_normal_z` is deleted: it has no caller, and upstream does not reconstruct Z during the load. |
| T-7 | CPU NEON untiling and S3TC fallback. | **REJECTED.** Upstream untiles and decodes in compute shaders (the same `texture_load_*` shaders), so a CPU path would duplicate work. The Rust functions are references for tests. |
| F-1 | Pick Vulkan image flags that keep UBWC or AFBC active (`TILING_OPTIMAL`, no `STORAGE`, no `MUTABLE_FORMAT` before Adreno 750). | **REJECTED for Rust.** No Rust code creates `VkImage`s. Image creation is upstream C++, and whether UBWC is active on the Adreno 830 is unverified. `is_ubwc_safe_image_flags`, `is_afbc_safe_image_flags` and their `VK_*` copies are deleted. Their doc comments stated vendor behaviour (UBWC v5.0/v6.0) as fact. |
| F-2 | Inject a Turnip patched with `01-u_gralloc-always-use-ubwc-detection.patch` through libadrenotools and export `FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1` before `vkCreateInstance`. | **REJECTED (cannot be enforced).** libadrenotools is not vendored (ADR-0004 P1, ADR-0011), the driver is chosen by the user, and its patches cannot be checked. **IMPLEMENT `xenia-android-runtime`** (API R-1): delete the unconditional `FD_DEV_FEATURES` export. Today it changes the environment of every launch, including the stock-driver path, and the only reader would be a Turnip that cannot be loaded. What can be checked: (a) unit tests show the runtime sets `TU_DEBUG` before the host starts any thread; (b) telemetry records `driver_name`, so a capture shows which driver ran. |
| F-3 | AFRC fixed-rate compression. | **REJECTED.** It applies to Mali, not the Adreno target. |

### 2.5 Storage and executables

| ID | Paper rule | Decision |
|---|---|---|
| S-1 | Decompress XEX2 LZX with `xenon_lzx` into a caller-supplied window. | **ALREADY UPSTREAM** (`src/xenia/cpu/lzx.cc`, mspack). The `xenon_lzx` crate is rejected ([ADR-0012](adr/0012-external-rust-crate-policy.md)). |
| S-2 | Read ZArchive `.zar` (64 KiB Zstandard blocks) with capped windows. | **ALREADY UPSTREAM** (`src/xenia/vfs/devices/disc_zarchive_device.cc`, bundled `third_party/zarchive`). `ruzstd` is rejected ([ADR-0012](adr/0012-external-rust-crate-policy.md)). |
| S-3 | Remap GoD/SVOD/STFS blocks arithmetically. | **ALREADY UPSTREAM** (`src/xenia/vfs/devices/xcontent_devices/svod_container_device.h`, `stfs_container_device.h`). |
| S-4 | Read titles over a detached SAF descriptor with `pread`. | **ALREADY IN THIS REPO** (`saf_vfs`; P15 passes `/proc/self/fd/N`, ADR-0011). |

### 2.6 Audio, reclamation, pacing and power

| ID | Paper rule | Decision |
|---|---|---|
| P-1 | Use a wait-free SPSC ring (`rtrb`) between the guest audio thread and the AAudio callback. | **IMPLEMENT `audio_pipeline`** (API A-1): `rtrb =0.4.1` replaces the storage and indices of `AudioSpscRing`. The FFI contract does not change. |
| P-2 | Back the ring with `basedrop` (`rtrb_basedrop`) so the callback never frees memory. | **REJECTED.** That guarantee already holds: `swap_audio_engine` (`audio_pipeline/src/lib.rs:391`) frees the old engine on the control thread under `AUDIO_LIFECYCLE_LOCK`, after `AUDIO_ACTIVE_READERS` reaches zero. |
| P-3 | Use `seize` for concurrently retired metadata and code caches. | **REJECTED.** Only two Rust structures are retired while other threads may still read them: the audio engine (read in the AAudio callback) and the write-watch handle slots (read from a signal handler). `seize` registers threads in thread-local state, which is neither real-time safe nor async-signal-safe. Both structures already wait for readers to quiesce before the control thread frees them. The paper's targets (page tables, descriptor caches, code caches) are upstream C++. |
| P-4 | Forbid `IMMEDIATE`, use `FIFO` with `minImageCount = 3`. | **ALREADY UPSTREAM** for the image count. Upstream requests `max(3, minImageCount)`, capped at `maxImageCount` when the surface reports one (`src/xenia/ui/vulkan/vulkan_presenter.cc:1227-1233`; `kSubmissionCount = 3` at `vulkan_presenter.h:316`). A surface whose `maxImageCount` is below 3 gets fewer than 3 images. FIFO as the Android default is **P19** (owner decision 4). Pristine upstream prefers `IMMEDIATE > MAILBOX > FIFO_RELAXED > FIFO` (`vulkan_presenter.cc:1291-1305`). **The Rust copy is removed:** `xe_rt_get_swapchain_pacing`, `XeSwapchainPacingConfig` and `adpf_governor::SwapchainPacingConfig`. No C++ code reads them, P19 makes them redundant, and `is_valid` is a tautology. |
| P-5 | Lock `preferredDisplayModeId` to 120 Hz. | **REJECTED.** ADR-0011 sets pacing by having the host vote `ANativeWindow_setFrameRate` with 60 or the active frame limit (`emulator-core/src/main/cpp/host/host_ui.cc:109`). Forcing a 120 Hz mode would override that vote, and its benefit is unmeasured. |
| P-6 | Use `VK_GOOGLE_display_timing` or Swappy for frame pacing. | **REJECTED for now.** The presenter is upstream C++, and Swappy is a C++ library ([ADR-0012](adr/0012-external-rust-crate-policy.md) rule 3). Reopen with a frame-time measurement on the device that shows judder under P19's FIFO mode. |
| P-7 | Do not enable ADPF performance hints blindly. Validate per SoC. | **ALREADY IN THIS REPO.** The host creates no hint session: `host.cc:499` calls `xe_adpf_ndk_start(nullptr, 0, 0)`, which polls thermal headroom only. **`adpf_governor::AdpfSocPolicy` is deleted** (API D-1). Nothing calls it and there is no session to gate. Its rule that Qualcomm devices are enabled had no validation behind it. A change that creates a hint session must add the per-SoC gate in the same change, consulted by `xe_adpf_ndk_start`, and must name its device measurement. |
| P-8 | Frame interpolation; ahead-of-time recompilation. | **REJECTED.** These are outside the memory architecture and are not planned. |

### 2.7 Build and verification protocol

| ID | Paper rule | Decision |
|---|---|---|
| V-1 | Check `PT_LOAD` alignment of every `.so`, and `getconf PAGE_SIZE` on a 16 KiB kernel. | **ALREADY IN THIS REPO** (`GATE-C4`). Running on a 16 KiB kernel is unverified on device. |
| V-2 | PGO: call `__llvm_profile_set_filename` and `__llvm_profile_write_file` from an Android lifecycle hook. | **IMPLEMENT** (kept): `xe_rt_flush_pgo_profile`, contract in [contracts/ffi/core-runtime-and-memory.md](contracts/ffi/core-runtime-and-memory.md). DevOps wires the Kotlin lifecycle call (`lifecycle_jni.cpp` `nativeRtFlushPgoProfile`). Any PGO speedup is unverified on device. |
| V-3 | Register `assert_no_alloc::AllocDisabler` in debug/CI builds and wrap the hot closures. | **IMPLEMENT** (API V-3, [ADR-0012](adr/0012-external-rust-crate-policy.md) rule 6), behind the `alloc_guard` feature that `ci-local.sh` gate `C2d` already runs. |
| V-4 | Profile heap churn (heapprofd) and SIMD use (simpleperf). | **Not a code rule.** These are device procedures for the operations checklist. No result exists, so any claim is unverified on device. |
| V-5 | Judge changes by GPU work per frame (Perfetto render stages, GPU counters, RenderDoc), not by throttled FPS. | **Not a code rule**, as for V-4. The telemetry ring already reports `gpu_work_ns` per window (`XeFrameMetrics`). |

---

## 3. APIs to build

All Rust rules in `AGENTS.md` §5 apply. Every new `unsafe fn` documents its invariants in a `# Safety` section, and every `unsafe` block has its `// SAFETY:` line.

### 3.1 `page_size` (implementer set 1)

**P-1. The `0xE0000000` host-view bias (replaces `XBOX360_E000_PHYSICAL_BIAS` and `GuestMemoryArena::translate_e000_offset`).**

```rust
/// Xenos maps guest 0xE0000000..=0xFFFFFFFF to physical memory one 4 KiB guest page higher.
pub const XENOS_E000_PHYSICAL_SKEW: u32 = 0x1000; // ALLOW_4KB_GUEST_OFFSET: ADR-0003

/// Mirrors upstream `NeedsPhysicalRemap()` (a64_seq_util.h:300-302).
pub const fn needs_physical_remap(allocation_granularity: usize) -> bool;
// = allocation_granularity > XENOS_E000_PHYSICAL_SKEW as usize

/// Bias added to a 32-bit guest address before it is used as a host offset; mirrors
/// `ApplyPhysicalRemapW0` (a64_seq_util.h:306-316). Callers add it with `u32::wrapping_add`,
/// matching upstream's 32-bit `W`-register add.
pub const fn e000_host_view_bias(guest_addr: u32, allocation_granularity: usize) -> u32;
// = if guest_addr >= 0xE000_0000 && needs_physical_remap(allocation_granularity) { SKEW } else { 0 }
```
- `allocation_granularity` is `host_page_size()` on Android (`memory_posix.cc:96`).
- The tagged line above is the only `0x1000`, `4096` or `4_096` literal in the crate, tests included. Tests spell a 4 KiB granularity as `1 << 12` and compare against `XENOS_E000_PHYSICAL_SKEW`. `scripts/ci/check-no-4kb-hardcode.sh` must pass.
- Test table: `(0xE000_0000, 1 << 12) → 0`, `(0xE000_0000, 1 << 14) → SKEW`, `(0xDFFF_FFFF, 1 << 14) → 0`, `(0xFFFF_FFFF, 1 << 16) → SKEW` (the caller's `wrapping_add` gives `0x0000_0FFF`).

**P-2. `GuestMemoryArena` (sound guest-RAM handle).**

```rust
pub struct GuestMemoryArena { base: NonNull<UnsafeCell<u8>>, len: usize }   // no Copy, no Clone
// SAFETY: every access goes through raw pointers and atomics; see `from_raw_parts`.
unsafe impl Send for GuestMemoryArena {}
unsafe impl Sync for GuestMemoryArena {}

impl GuestMemoryArena {
    /// # Safety
    /// - `[base, base + len)` is one live mapping that stays mapped, and is not remapped,
    ///   for the whole lifetime of the returned value;
    /// - the mapping is readable, and writable if `write_u64_chunks` is used;
    /// - no Rust reference (`&`/`&mut` to `[u8]` or any other type) to any byte of the range
    ///   exists or is created while the value lives; Rust code touches the range only through
    ///   this type's methods;
    /// - code outside Rust (JIT, C++, GPU) that writes the range synchronises with Rust readers
    ///   only through the fence protocol below; such writes are outside the Rust memory model,
    ///   and this type promises atomicity only for its own 8-byte accesses.
    /// None unless `base` is 8-byte aligned and `len` is a multiple of 8 (checked in release builds).
    pub unsafe fn from_raw_parts(base: NonNull<u8>, len: usize) -> Option<Self>;
    pub fn len(&self) -> usize;
    /// Relaxed `AtomicU64` loads of `dst.len()` chunks starting at `offset`, then `fence(Acquire)`.
    /// `Err(XeStatus::InvalidArg)` when `offset % 8 != 0` or the range leaves the arena (checked math).
    pub fn read_u64_chunks(&self, offset: usize, dst: &mut [u64]) -> Result<(), i32>;
    /// `fence(Release)`, then relaxed `AtomicU64` stores; the same argument checks.
    pub fn write_u64_chunks(&self, offset: usize, src: &[u64]) -> Result<(), i32>;
}
```
- Deviation recorded after implementation: the alignment and length rule moved out of the `# Safety` list. `from_raw_parts` now checks both in every build profile and returns `None` instead of relying on a `debug_assert!` (`page_size/src/lib.rs:725-728`).
- No method returns a reference, slice or raw pointer into the arena.
- `from_raw` (safe, `const`, `Option`) and the `Copy`/`Clone` derives are removed.
- Miri test: an arena over a `Box<[AtomicU64]>`-backed buffer, one writer thread and one reader thread, with the documented fence pairing and no data-race report.

**P-3. `MmioRegister`.**

```rust
pub struct MmioRegister<'a> { ptr: NonNull<u32>, _life: PhantomData<&'a ()> }  // no Copy, no Clone
impl<'a> MmioRegister<'a> {
    /// # Safety
    /// `ptr` is 4-byte aligned and valid for volatile `u32` reads and writes for `'a`,
    /// and reading or writing it has no effect beyond the register's own semantics.
    pub unsafe fn new(ptr: NonNull<u32>) -> Self;
    pub fn read_raw(&self) -> u32;          // read_volatile
    pub fn write_raw(&self, value: u32);    // write_volatile
}
```
- Callers turn raw values into enums with `TryFrom<u32>` and never with `transmute`.
- The doc says there is no consumer, and that guest MMIO is handled by upstream `MMIOHandler`. The "NV2A" mention is removed.

**P-4. `ScratchMapping` (replaces `reclaim_large_buffer` and `madvise_dontneed_threshold`).**

```rust
/// Private anonymous mapping owned by this value (MAP_PRIVATE | MAP_ANONYMOUS, PROT_READ | PROT_WRITE).
pub struct ScratchMapping { ptr: NonNull<u8>, len: usize }   // len = requested length rounded up to host_page_size()
impl ScratchMapping {
    pub fn new(len: usize) -> Result<Self, i32>;              // INVALID_ARG for 0, OUT_OF_MEMORY on mmap failure
    pub fn len(&self) -> usize;
    pub fn as_mut_slice(&mut self) -> &mut [u8];
    /// MADV_DONTNEED over the whole mapping when `len() > LARGE_BUFFER_DISCARD_BYTES`, otherwise no-op.
    /// Afterwards every byte reads as zero; the address range stays reserved.
    pub fn discard(&mut self) -> Result<(), i32>;
}
impl Drop for ScratchMapping { /* munmap */ }
pub const LARGE_BUFFER_DISCARD_BYTES: usize = 64 * 1024;   // the paper's 64 KiB policy, not a page size
```
- The type uses private mappings only. On a `MAP_SHARED` memfd, `MADV_DONTNEED` frees nothing, because the pages stay in the file. Guest RAM is never passed here.
- Tests: zeroed contents after `discard` on a mapping of `1 << 20` bytes; `len()` is a multiple of `host_page_size()`; no-op below the threshold.

### 3.2 `exception_bridge` and `writewatch_tracker` (implementer set 1)

**W-1. Bind-time bound check.**
- `writewatch_tracker` adds `WriteWatchBitmap::covered_bytes(&self) -> u64` (page count × page size) and `pub fn handle_covered_bytes(handle: usize) -> Option<u64>`. The second is a control-plane lookup through the existing handle-slot table, taking the same reader guard as `xe_ww_mark_dirty`.
- `xe_exc_bind_writewatch(writewatch_handle)`: `0` still unbinds. Any other value returns `XE_STATUS_NOT_INITIALIZED` when no trampoline is installed. It returns `XE_STATUS_INVALID_ARG` when the handle is unknown or `handle_covered_bytes(handle) < guest_len` of the installed trampoline. The tracker's offsets are `fault_addr - guest_base`, so equal coverage means the same range. The fault path keeps its `[guest_base, guest_base + len)` check (`dispatch_fault`). No `physical_membase` bound is added (row M-7).
- Added after review: install, bind and uninstall are serialised by a control-plane `Mutex` in `TrampolineState`. This closes the race in which a bind checked against one range could survive a reinstall with another. The fault path takes no lock. `install` clears any binding and returns `XE_STATUS_ALREADY_INITIALIZED` when a trampoline is already installed. `uninstall` returns `XE_STATUS_NOT_INITIALIZED` when none is installed (`exception_bridge/src/lib.rs:39-129`).
- Added after review: write-watch handles are opaque. A handle encodes a slot index plus a per-slot generation, and every `xe_ww_destroy` bumps the slot's generation. A handle minted before a slot was reused therefore resolves to nothing: `xe_ww_*` returns `INVALID_ARG`, and binding it fails (`writewatch_tracker/src/lib.rs:196-264, 307-323`). The generation is 56 bits on a 64-bit `usize`. On a 32-bit `usize` it is 24 bits and wraps after 2^24 destroys of one slot. Callers unbind (`xe_exc_bind_writewatch(0)`) before `xe_ww_destroy`. If a destroyed handle is still bound, it resolves to nothing. The C++ handler still runs, but the write is silently missing from the dirty bitmap (`exception_bridge/src/lib.rs:153-158`).
- Added after review: an unhandled fault chains to the action saved at install. That action is called directly: `SA_SIGINFO` handlers with the kernel's three arguments, one-argument handlers with the signal number. `SIG_DFL` is reset and re-raised. A saved `SIG_IGN` is treated like `SIG_DFL`, because returning from a synchronous `SIGSEGV`/`SIGBUS` re-runs the faulting instruction forever. Our handler stays installed (`exception_bridge/src/lib.rs:381-413`).
- Add to the crate docs, and to section 4 of [contracts/ffi/core-runtime-and-memory.md](contracts/ffi/core-runtime-and-memory.md) where it already says "Callers: none": the handler must never be installed in a process where upstream's `exception_handler_posix.cc` owns `SIGSEGV` (ADR-0011).
- `alloc_guard` tests: `TrampolineState::dispatch_fault` on an in-range and an out-of-range address; `WriteWatchBitmap::mark_dirty_offset`; `drain_ranges` into a caller-provided `[XeDirtyRange; N]`. All are wrapped in `assert_no_alloc`. `drain_dirty_pages(&mut Vec)` allocates and stays outside the guard.

### 3.3 `xenia-android-runtime` (implementer set 1)

**R-1. Driver environment.**
- Keep `tu_debug_with_sysmem` (`sysmem,nobin` merged into any existing `TU_DEBUG`), exported only when `tu_debug_sysmem != 0`. Replace its comment with what is known: the variable is read by Mesa Turnip only; the flags follow the paper's Turnip A8xx guidance; the effect on Adreno 830 is unverified on device; the stock Qualcomm driver does not use it.
- Delete `fd_dev_features_with_ubwc`, `export_fd_dev_features_ubwc` and their call in `xe_rt_init` (row F-2).
- Remove `pub use gpu_mem_pool::...`, `pub use xenos_texture::...` and both path dependencies from `crates/xenia-android-runtime/Cargo.toml` (ADR-0005 amendment 1).

**R-2. Exports.**
- Remove `xe_rt_get_swapchain_pacing` (row P-4). Remove it, `XeSwapchainPacingConfig` and `xe_rust_free_bytes` from `emulator-core/src/main/cpp/include/xenia_android_ffi.h`. Set 1 owns the header; set 2 deletes the Rust function `xe_rust_free_bytes`.
- Keep `xe_rt_flush_pgo_profile` exactly as the contract describes. Do not change its signature: DevOps is wiring the Kotlin call.

### 3.4 `adpf_governor` (implementer set 1)

**D-1.** Delete `SwapchainPacingConfig` (lines 275-305) and `AdpfSocPolicy`/`for_gpu_vendor` (from line 310) with their tests. No replacement (row P-7). The `FPS_LADDER` comment ("the divisors of the 120 Hz panel") is arithmetic, not a device claim, and stays.

### 3.5 `audio_pipeline` (implementer set 1)

**A-1. `rtrb` ring.**
- `AudioSpscRing` keeps its public surface and the contract in [contracts/ffi/media-and-io.md](contracts/ffi/media-and-io.md) section 1. Capacity is still rounded up to a power of two (minimum 64, `INVALID_ARG` above `1 << 20`), and `RING_FULL`/`RING_EMPTY` mean what they meant.
- Internally it holds `UnsafeCell<rtrb::Producer<f32>>` and `UnsafeCell<rtrb::Consumer<f32>>`, built by `rtrb::RingBuffer::new(capacity_samples)`. The existing `producer_busy`/`consumer_busy` compare-and-swap guards stay, because the FFI may be called from any thread. The guards are what make the `&mut` access to each half exclusive: they are taken with `Acquire` and released with `Release`, and each `// SAFETY:` comment says so.
- Added after review: `available_samples()` returns `Option<usize>`. It takes the consumer guard with one compare-and-swap and returns `None` when a pop is in flight. It never spins, so it cannot delay the AAudio callback (`audio_pipeline/src/lib.rs:135-146`).
- Push uses `Producer::write_chunk_uninit` or `push_partial_slice`. Pop uses `Consumer::read_chunk` or `pop_partial_slice`. Neither allocates. The cache-padded indices and their unsafe slot access are deleted.
- The engine-swap scheme stays unchanged (row P-2). The ring is dropped with the engine, on the control thread.
- Miri: the existing ring tests run under `cargo miri test -p audio_pipeline`.
- `alloc_guard` tests: render a full callback period from a pre-filled engine with the stereo render path, and submit a 6-channel block that goes through the 5.1 downmix. Both are wrapped in `assert_no_alloc`.

### 3.6 `gpu_mem_pool` (implementer set 2)

The crate is `#![forbid(unsafe_code)]` and declares no `#[no_mangle]` function. Delete: `xe_rust_free_bytes`, `return_temp_buffer_to_cache`, `EdramTileTracker`, `sanitize_vulkan_memory_properties`, all `VK_MEMORY_PROPERTY_*` constants, `MAX_ADRENO_SLAB_BYTES`, the hand-rolled `OffsetAllocator`/`OffsetAlloc`, and the `turnip_loader` dependency. `BlockCount`, `TexelCount` and `bc3d_slice_stride_bytes` move to `xenos_texture` (X-4).

`gpu_mem_pool` has no 64 KiB discard policy and no `mmap`/`madvise`: it hands out offsets and indices only (`gpu_mem_pool/src/lib.rs:5`). The 64 KiB threshold of row A-9 is `page_size::LARGE_BUFFER_DISCARD_BYTES`, applied by `ScratchMapping::discard` (API P-4; `page_size/src/lib.rs:596, 658-668`).

**G-1. Offset allocation.** Re-export `offset_allocator::{Allocator as OffsetAllocator, Allocation as OffsetAlloc}`. No wrapper is needed.

**G-2. `ZeroAllocTextureCache`** (the paper's listing, completed):

```rust
slotmap::new_key_type! { pub struct TexHandle; }
pub struct CachedTexture {
    pub guest_addr: u32,
    pub vram_slice: OffsetAlloc,
    pub last_used_timeline: u64,
    lru_prev: Option<TexHandle>,
    lru_next: Option<TexHandle>,
}
pub enum CacheError { Full, RetireQueueFull, UnknownHandle }

impl ZeroAllocTextureCache {
    /// Clamps max_entries to 1..=MAX_CACHE_ENTRIES ((u32::MAX - 3) / 4), then reserves everything
    /// up front: SlotMap::with_capacity_and_key(max_entries),
    /// Allocator::with_max_allocs(vram_units, 4 * max_entries + 1),
    /// VecDeque::with_capacity(2 * max_entries) for `pending_retire`.
    pub fn new(vram_units: u32, max_entries: u32) -> Self;
    /// Frees retired slices whose timeline <= completed_timeline, then allocates, evicting LRU
    /// tail entries whose last use <= completed_timeline; None (never panic) for units == 0,
    /// units > vram_units, when the tail is still in flight, or when nothing fits.
    pub fn allocate_slice(&mut self, units: u32, completed_timeline: u64) -> Option<OffsetAlloc>;
    /// Moves `slice` into the cache at the LRU head. When `max_entries` entries are live it
    /// returns `Err((CacheError::Full, slice))`, handing the slice back so the caller can free it.
    pub fn insert(&mut self, guest_addr: u32, slice: OffsetAlloc, timeline: u64)
        -> Result<TexHandle, (CacheError, OffsetAlloc)>;
    pub fn get(&self, h: TexHandle) -> Option<&CachedTexture>;
    /// Moves to the LRU head and records max(recorded, timeline); false for a stale handle.
    pub fn touch(&mut self, h: TexHandle, timeline: u64) -> bool;
    /// Unlinks and removes the entry; its slice goes to `pending_retire` tagged
    /// max(last_use_timeline, the entry's recorded last use, the newest queued tag) and is freed
    /// by a later `allocate_slice`/`reclaim` once the GPU passed that value.
    /// Err(RetireQueueFull) leaves the entry in place; never grows the queue.
    pub fn retire(&mut self, h: TexHandle, last_use_timeline: u64) -> Result<(), CacheError>;
    /// Frees every pending slice with timeline <= completed_timeline; returns how many.
    pub fn reclaim(&mut self, completed_timeline: u64) -> usize;
    pub fn free_slice(&mut self, slice: OffsetAlloc);   // for slices that were never inserted
    pub fn len(&self) -> usize;
}
```
- Deviations recorded after implementation (`gpu_mem_pool/src/lib.rs`). Each changes the API above from the first draft:
  - `new` clamps `max_entries` to `[1, MAX_CACHE_ENTRIES]` instead of panicking inside `offset-allocator` (`:49-51, :74`; ADR-0012 rule 7).
  - `touch` keeps the larger timeline. A stale, smaller value cannot make an in-flight entry evictable (`:144-150`).
  - `retire` tags with the maximum of the given value, the entry's own last use and the newest queued tag. The queue therefore stays sorted, so `reclaim` can stop at the first tag that is still in flight, and a slice is never freed before its last recorded use (`:158-180`).
  - `offset-allocator` rounds each request up to its bin size (at most 12.5% more). `allocate_slice` can therefore return `None` even when a free region of exactly `units` exists (`:91-94`).
  - `free_slice` documents that a second free panics or corrupts another allocation (`:197-205`; ADR-0012 rule 7).
- Invariants to test: no method grows the slot map, the allocator node pool or `pending_retire` after `new`; each slice is freed exactly once (a test counts `storage_report()` free space back to `vram_units` after everything is retired and reclaimed); a stale `TexHandle` from before a remove is rejected; the LRU list stays consistent after random insert/touch/retire/evict sequences.
- Miri: mandatory (ADR-0005 amendment 1).
- `alloc_guard` test: after `new`, a loop of `allocate_slice`, `insert`, `touch`, `retire` and `reclaim` runs inside `assert_no_alloc`.

**G-3. `DenseSlabPool`** (index bookkeeping only; it owns no memory):

```rust
pub struct SlotRef { pub slab: u32, pub slot: u32 }
pub enum SlabError { ZeroSlot, SlotLargerThanSlab, Exhausted, OutOfRange, DoubleFree }
pub enum FreeOutcome { StillUsed, SlabNowEmpty }   // SlabNowEmpty: the owner may discard that slab's page(s)

impl DenseSlabPool {
    /// slab_bytes = page_size; slots_per_slab = page_size / slot_bytes (no 64 cap: bitmap uses
    /// slots_per_slab.div_ceil(64) words per slab); all vectors sized for `max_slabs` here.
    pub fn new(slot_bytes: usize, max_slabs: u32, page_size: usize) -> Result<Self, SlabError>;
    pub fn with_host_page_size(slot_bytes: usize, max_slabs: u32) -> Result<Self, SlabError>;
    /// Takes a free slot from the partially used slab with the most live slots; when no partial
    /// slab has room, reuses an already opened empty slab, and opens a never-used slab only when
    /// no opened slab has room; Err(Exhausted) when all `max_slabs` are full.
    pub fn alloc(&mut self) -> Result<SlotRef, SlabError>;
    pub fn free(&mut self, r: SlotRef) -> Result<FreeOutcome, SlabError>;
    pub fn slots_per_slab(&self) -> u32;
    pub fn live_slots(&self, slab: u32) -> u32;
}
```
- `new` rejects `slot_bytes == 0` and `slot_bytes > page_size`. Nothing allocates after `new`. Selection may scan `max_slabs`, which the caller bounds; O(1) is not required.
- What dense-first can and cannot promise. The paper's model is 1,000 live 128-byte objects in 16 KiB pages, so 128 slots per slab, with 90% then freed in a scattered pattern. The first draft of this section asked for "at most `ceil(100 / 128) + 1` = 2 slabs in use" after those frees. That is impossible: a free never moves an object, so if the 100 survivors are scattered over 8 full slabs, all 8 stay in use whatever the allocator does. The tests check three statements instead (`gpu_mem_pool/src/tests.rs`):
  - (a) **Interleaved lifetimes** (`dense_first_packs_survivors_of_scattered_frees`, `:373-413`). The 1,000 objects are allocated one after another. The 900 transient ones die a short pseudo-random time after allocation, while 100 survivors are kept. With these lifetimes, slabs in use ≤ `ceil(live / slots_per_slab) + 1`, here `ceil(100 / 128) + 1 = 2`. The run is deterministic, with the pinned `XorShift` seed `0x9E37_79B9_7F4A_7C15`. This is a property of that seed and pattern, not a bound for every lifetime order.
  - (b) **Refill policy** (`slab_prefers_most_full_partial_then_emptied_then_fresh`, `:350-371`; `dense_first_refills_fullest_slabs_after_scattered_frees`, `:415-444`, with seed `0xD1B5_4A32_D192_ED03`):
    - each allocation goes to the fullest partial slab;
    - an opened empty slab is reused before a never-used one;
    - no new slab is opened while any opened slab has room. After the literal 1,000-then-90% model, 900 refills keep `opened == 8`.
  - (c) **After scattered frees**, slabs in use equal exactly the slabs that hold a survivor. `slabs_in_use()` counts slabs with at least one live slot (`lib.rs:424-428`). Dense-first controls only where later allocations go.
- The paper's RSS figures are not reproduced as claims.

### 3.7 `xenos_texture` (implementer set 2)

The crate is `#![forbid(unsafe_code)]`, has no workspace dependency and declares no `#[no_mangle]` function. Every port names its upstream function in the doc comment. Delete `is_ubwc_safe_image_flags`, `is_afbc_safe_image_flags`, their `VK_*` constants and `reconstruct_normal_z`.

**X-1. Tiled addressing** (port of `texture_address.h`):

```rust
pub const STORAGE_PITCH_HEIGHT_ALIGNMENT_BLOCKS: u32 = 32;   // kStoragePitchHeightAlignmentBlocks
pub fn tiled_2d(x: i32, y: i32, pitch_aligned: u32, bytes_per_block_log2: u32) -> i32;            // Tiled2D, byte offset
pub fn tiled_3d(x: i32, y: i32, z: i32, pitch_aligned: u32, height_aligned: u32,
                bytes_per_block_log2: u32) -> i64;                                              // Tiled3D, byte offset
```
- `debug_assert!` that pitch and height are multiples of 32, as upstream does. Coordinates are signed because upstream allows negative offsets.
- Tests: a test-only port of `texture_util.cc:474` `GetTiledOffset2D` and `:492` `GetTiledOffset3D` must agree with `tiled_2d`/`tiled_3d` over a grid (pitch 32 to 256 in steps of 32, y 0 to 95, `log2` 0 to 4; for 3D also z 0 to 7 and height 32 to 64). Add a fixed vector: `tiled_2d(5, 9, 64, 2) == 1204`. Rename or delete the old `tiled_offset_2d`.

**X-2. Packed mips** (port of `texture_util.h:41` and `texture_util.cc:123`):

```rust
pub fn packed_mip_level(width: u32, height: u32) -> u32;                     // GetPackedMipLevel
/// Offset of `mip` inside the packed tail, in blocks; None when `mip` is not packed.
pub fn packed_mip_offset(width: u32, height: u32, depth: u32, mip: u32,
                         block_width_log2: u32, block_height_log2: u32) -> Option<(u32, u32, u32)>; // GetPackedMipOffset
```
- Upstream takes `xenos::TextureFormat` and shifts by `FormatInfo` block dimensions. The port takes the two shifts as parameters. Tests use hand-computed values from the upstream function for a 1D-like, a square and a wide texture, including the `packed_mip < 3` branch.

**X-3. Endian modes** (port of `xenos.h:191-202` and `:1119-1158`):

```rust
#[repr(u32)] pub enum Endian { None = 0, K8in16 = 1, K8in32 = 2, K16in32 = 3 }
impl TryFrom<u32> for Endian { /* reject > 3 */ }
/// In-place swap of whole units (2 bytes for K8in16, 4 bytes otherwise); Err when the length is not a multiple.
pub fn gpu_swap_in_place(data: &mut [u8], endian: Endian) -> Result<(), i32>;
```
- Recorded after implementation: `Endian::None` swaps nothing, but it still uses the 4-byte unit. `gpu_swap_in_place(data, Endian::None)` therefore returns `XE_STATUS_INVALID_ARG` unless `data.len() % 4 == 0` (`xenos_texture/src/lib.rs:228-240`). Upstream's `GpuSwap` works on 32-bit values, so a length that is not a multiple of 4 is a caller error in every mode except `K8in16`.
- Doc comments say nothing about what the compiler emits (`rev16` and similar).

**X-4. Units.** Move `BlockCount`, `TexelCount` and the slice-stride helper here as `bc_slice_stride_bytes(row_pitch_bytes: u32, height: TexelCount) -> u64`, keeping the hakuX BC3 regression test.

**X-5. Decoder oracles.** `decode_ctx1_block_to_rg8`, `decode_dxt5a_block` and `decode_dxt3a_block` stay, and their docs say "test oracle; production decoding is upstream's `texture_load_*.cs.slang`". Each gets test vectors computed by hand from the matching upstream shader (index bit order, endpoint order, and the 6- and 8-value DXT5A modes). Until those vectors pass, the docs mark the decoders as unverified against upstream.

**V-3 for set 2.** `alloc_guard` tests wrap `tiled_2d` over a full 32×32 tile into a preallocated output and `gpu_swap_in_place` on a preallocated buffer.

---

## 4. FFI export decisions

| Export | Decision | Where |
|---|---|---|
| `xe_rt_flush_pgo_profile` | **Keep.** The contract is added. | [contracts/ffi/core-runtime-and-memory.md](contracts/ffi/core-runtime-and-memory.md) section 1 |
| `xe_rt_get_swapchain_pacing` + `XeSwapchainPacingConfig` | **Remove** (row P-4). | Header and runtime: set 1. `adpf_governor::SwapchainPacingConfig`: set 1. |
| `xe_rust_free_bytes` | **Remove.** Nothing produces the buffer it would free (row A-1). | Header: set 1. Rust function: set 2. |

---

## 5. Comments that state unverified device effects as fact

`AGENTS.md` §7 requires these to be reworded or deleted. Line numbers are at `484985e`.

| File:line | Text today | Action |
|---|---|---|
| `xenia-android-runtime/src/lib.rs:176-178` | "Adreno 830 (SM8750) Turnip builds require `sysmem,nobin` to prevent 3-slice GMEM write page faults and KGSL ringbuffer lockups." | Reword (R-1). |
| `xenia-android-runtime/src/lib.rs:201-202`, `:216-217` | `FD_DEV_FEATURES` "for One UI 8/9 gralloc UBWC detection" | Delete with the export (R-1). |
| `xenia-android-runtime/src/lib.rs:243-244` | "120 Hz LTPO swapchain pacing ... KGSL `PWR_MAX` every 1,000 submissions" | Delete with the export (R-2). |
| `adpf_governor/src/lib.rs:275` | "120 Hz LTPO swapchain pacing contract for 2:1 integer cadence against 60 Hz NTSC frames" | Delete (D-1). |
| `adpf_governor/src/lib.rs:310-317` | `AdpfSocPolicy`: Adreno/Qualcomm enabled for ADPF and KGSL, without validation | Delete (D-1). |
| `page_size/src/lib.rs:566-567` | "applying this bias in A64 codegen avoids `EINVAL` on 16 KB Android kernels" | Replace (P-1). |
| `page_size/src/lib.rs:610` | "Tree-Borrows-sound handle" on a type with a safe constructor | Replace (P-2). |
| `page_size/src/lib.rs:711`, `:732`, `:738` | "raw hardware MMIO registers (e.g. Xenos PM4 / NV2A)", "points to hardware MMIO" | Replace (P-3). |
| `gpu_mem_pool/src/lib.rs:539` | "staying safely under Adreno's 1 GB ceiling" | Delete (row A-4). |
| `gpu_mem_pool/src/lib.rs:529`, `:543-545` | "Adreno 830 sysmem LAZILY_ALLOCATED_BIT Guard"; "Critically disables ... to avoid ..." | Delete (row G-6). |
| `xenos_texture/src/lib.rs:11` | "(`xenolith` bit-permutation arithmetic)" | Replace with the upstream function name (X-1). |
| `xenos_texture/src/lib.rs:44` | "which LLVM vectorizes cleanly onto ARM64 NEON `rev16` instructions" | Delete (X-3). |
| `xenos_texture/src/lib.rs:156`, `:164`, `:180` | "Qualcomm Adreno UBWC v5.0/v6.0 compression", AFBC rules | Delete (row F-1). |

---

## 6. Gate status found during this review

`scripts/ci/check-no-4kb-hardcode.sh` (`EC-2`/`GATE-C4` source check) **fails at `484985e`** with six untagged hits. The changes above clear all six:

| Hit | Cleared by |
|---|---|
| `gpu_mem_pool/src/lib.rs:709` (`4_096`), `:730` (`insert(0x1000, ...)`) | Set 2: test rewrite (G-2/X-4 tests use non-page-sized values or `1 << 12`). |
| `page_size/src/lib.rs:568` (bias constant), `:650` (doc), `:922` (`Some(0x1000)` in a test) | Set 1: P-1 (one tagged constant; tests compare against it). |
| `xenos_texture/src/lib.rs:233` (`4096`) | Set 2: X-4 regression test written as `16 * 256` or against `bc_slice_stride_bytes`. |

---

## 7. Implementer work breakdown

The two sets touch disjoint files and can run in parallel.

**Set 1: `page_size`, `exception_bridge`, `writewatch_tracker`, `xenia-android-runtime`, `adpf_governor`, `audio_pipeline`.**
- Rows and APIs: M-2/P-1, M-3/M-4/P-2, M-5/P-3, A-6/A-9/P-4, M-7/W-1, G-7/F-2/R-1, P-4/R-2, P-7/D-1, P-1/A-1, V-3 for these crates, and section 5 rows in these crates.
- Files: `crates/{page_size,exception_bridge,writewatch_tracker,xenia-android-runtime,adpf_governor,audio_pipeline}/**` and `emulator-core/src/main/cpp/include/xenia_android_ffi.h`. It may not touch `cpp/bridges/` or `cpp/host/` (no caller changes are needed).
- `Cargo.toml` files: `crates/audio_pipeline/Cargo.toml` (`rtrb = "=0.4.1"`; dev-dependency `assert_no_alloc = "=1.1.2"`; `[features] alloc_guard = []`), `crates/writewatch_tracker/Cargo.toml` and `crates/exception_bridge/Cargo.toml` (the same dev-dependency and feature), `crates/xenia-android-runtime/Cargo.toml` (remove the `gpu_mem_pool` and `xenos_texture` path dependencies). `page_size` and `adpf_governor` manifests need no change.

**Set 2: `gpu_mem_pool`, `xenos_texture`.**
- Rows and APIs: A-1 (Rust side), A-2/G-1, A-5/G-2, A-7/A-8/G-3, G-1 (delete the tracker), G-6, T-2 to T-6/X-1 to X-5, F-1, V-3 for these crates, and section 5 rows in these crates.
- Files: `crates/gpu_mem_pool/**` and `crates/xenos_texture/**` only.
- `Cargo.toml` files: `crates/gpu_mem_pool/Cargo.toml` (`offset-allocator = "=0.2.0"`, `slotmap = "=1.1.1"` (default features; `serde` stays off), keep `page_size`, drop `turnip_loader`, dev-dependency `assert_no_alloc = "=1.1.2"`, `alloc_guard = []`) and `crates/xenos_texture/Cargo.toml` (drop `gpu_mem_pool`, dev-dependency `assert_no_alloc = "=1.1.2"`, `alloc_guard = []`).
- Order: today `xenia-android-runtime/src/lib.rs:22-41` re-exports items that set 2 deletes or moves (`EdramTileTracker`, `sanitize_vulkan_memory_properties`, `OffsetAllocator`, `tiled_offset_2d`, and others). Set 1's removal of those re-exports and of the two path dependencies (R-1, last bullet) must merge before set 2 or together with it. Set 2 develops against that change applied locally (it is three lines plus two manifest lines).

**Shared files (neither set owns them):** the workspace `Cargo.toml` needs no change. For `Cargo.lock`, each set runs `cargo check --workspace` after editing its manifests, and the second set to merge resolves a conflict by ADR-0012 rule 2. `scripts/ci/ci-local.sh` belongs to DevOps: add `gpu_mem_pool` to the `gate_miri` crate list (ADR-0005 amendment 1).
