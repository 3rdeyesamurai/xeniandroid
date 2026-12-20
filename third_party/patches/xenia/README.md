# Upstream Xenia Patch Queue (P1–P10)

Minimal numbered patches applied on top of `has207/xenia-edge @ 8f8d7a3c70a388715e58161fdddbc98f921d0b8a` (`NFR-17`).
Every patch below is verified with `git apply --check` against clean `8f8d7a3c` both individually and in combination.

| # | Patch File | Target File(s) | Milestone | Purpose |
|---|---|---|---|---|
| P1 | `p01-vulkan-turnip-injected-loader.patch` | `src/xenia/ui/vulkan/vulkan_instance.cc` | M3 | Use host-injected Turnip handle (`xe_vulkan_get_injected_handle()`), zero `dlopen("libvulkan.so")` (`GATE-C6`, `NG-5`). |
| P2 | `p02-android-memfd-guest-arena.patch` | `src/xenia/base/memory_posix.cc` | M2 | Route Android `CreateFileMappingHandle` through Rust `xe_mem_create_guest_memfd()` on API 35+. |
| P3 | `p03-android-wx-default-false.patch` | `src/xenia/base/memory.cc` | M2 | Default `writable_executable_memory = false` on Android for dual-mapped W^X JIT views. |
| P4 | `p04-a64-flush-code-range-rx-alias.patch` | `src/xenia/cpu/backend/a64/a64_code_cache.cc` | M2 | Flush both RW and RX aliases in `A64CodeCache::FlushCodeRange` under dual-mapped W^X. |
| P5 | `p05-a64-forbid-x18-platform-reg.patch` | `src/xenia/cpu/backend/a64/a64_emitter.h` | M2 | Document and enforce Android SCS `x18/w18` reservation (scratch `x0-x17`). |
| P6 | `p06-arm64-getauxval-caps.patch` | `src/xenia/base/platform_arm64.cc` | M4 | Query `getauxval(AT_HWCAP)` on Android instead of Xbyak `/sys` CPU probing. |
| P7 | `p07-vulkan-mid-frame-submission-cvar.patch` | `src/xenia/gpu/vulkan/vulkan_command_processor.cc` | M3 | Expose `vulkan_mid_frame_submission_draws` cvar in `EndSubmissionIfGpuStarved()`. |
| P8 | `p08-android-rust-audio-driver.patch` | `src/xenia/apu/android/rust_audio_driver.{h,cc}` | M4 | Add `RustAudioDriver` (`--apu=android`) forwarding XMA2 PCM to Rust SPSC ring + AAudio bridge. |
| P9 | `p09-turnip-android-config-defaults.patch` | `src/xenia/gpu/gpu_flags.cc`, `src/xenia/base/clock.cc` | M3/M4 | Default `shared_memory_zero_copy=false`, `enable_host_buffer=false`, `clock_no_scaling=true`, `clock_source_raw=true` on Android. |
| P10 | `p10-m01-android-ndk.patch` | Root `CMakeLists.txt`, `XeniaHelpers.cmake`, POSIX threading/mutex/imgui | M0.1 | Android NDK r29 `arm64-v8a` CMake/Boost.Context/host-shader-cc build support. |
