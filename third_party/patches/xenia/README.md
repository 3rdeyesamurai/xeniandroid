# Upstream Xenia Patch Queue

Minimal numbered patches applied on top of `has207/xenia-edge @ 8f8d7a3c70a388715e58161fdddbc98f921d0b8a` (`NFR-17`).
Applied in file-name order to a clean checkout of that commit, the queue gives tree
`9ff16932e858154cee54e1f785f54d008138b1d8`. Check it without touching a working tree:

```bash
export GIT_INDEX_FILE="$(mktemp -u)"
git read-tree 8f8d7a3c70a388715e58161fdddbc98f921d0b8a
for p in /path/to/third_party/patches/xenia/p*.patch; do git apply --cached "$p"; done
git write-tree   # 9ff16932e858154cee54e1f785f54d008138b1d8
```

Patch numbers are stable identifiers that code and docs refer to, so they are never reused.
There is no P8: audio output is the host's `RustAudioDriver`
(`emulator-core/src/main/cpp/host/host_audio.cc`), which needs no upstream change.

| # | Patch File | Target File(s) | Milestone | Purpose |
|---|---|---|---|---|
| P1 | `p01-vulkan-turnip-injected-loader.patch` | `src/xenia/ui/vulkan/vulkan_instance.cc` | M3 | Take the Vulkan loader handle from the Rust runtime (`xe_vulkan_get_injected_handle()`): the selected driver or, by default, the system loader opened at run time. `libvulkan.so` is never a `DT_NEEDED` entry (`GATE-C6`, ADR-0011). |
| P2 | `p02-android-memfd-guest-arena.patch` | `src/xenia/base/memory_posix.cc` | M2 | Route Android `CreateFileMappingHandle` through Rust `xe_mem_create_guest_memfd()` on API 35+. |
| P3 | `p03-android-wx-default-false.patch` | `src/xenia/base/memory.cc` | M2 | Default `writable_executable_memory = false` on Android for dual-mapped W^X JIT views. |
| P4 | `p04-a64-flush-code-range-rx-alias.patch` | `src/xenia/cpu/backend/a64/a64_code_cache.cc` | M2 | Flush both RW and RX aliases in `A64CodeCache::FlushCodeRange` under dual-mapped W^X. |
| P5 | `p05-a64-forbid-x18-platform-reg.patch` | `src/xenia/cpu/backend/a64/a64_emitter.h` | M2 | Document and enforce Android SCS `x18/w18` reservation (scratch `x0-x17`). |
| P6 | `p06-arm64-getauxval-caps.patch` | `src/xenia/base/platform_arm64.cc` | M4 | Query `getauxval(AT_HWCAP)` on Android instead of Xbyak `/sys` CPU probing. |
| P7 | `p07-vulkan-mid-frame-submission-cvar.patch` | `src/xenia/gpu/vulkan/vulkan_command_processor.cc` | M3 | Expose `vulkan_mid_frame_submission_draws` cvar in `EndSubmissionIfGpuStarved()`. |
| P9 | `p09-turnip-android-config-defaults.patch` | `src/xenia/gpu/gpu_flags.cc`, `src/xenia/base/clock.cc` | M3/M4 | Default `shared_memory_zero_copy=false`, `enable_host_buffer=false`, `clock_no_scaling=true`, `clock_source_raw=true` on Android. |
| P10 | `p10-m01-android-ndk.patch` | Root `CMakeLists.txt`, `XeniaHelpers.cmake`, POSIX threading/mutex/imgui | M0.1 | Android NDK r29 `arm64-v8a` CMake/Boost.Context/host-shader-cc build support. |
| P11 | `p11-android-ffmpeg-xma.patch` | `third_party/CMakeLists.txt` | M4 | Build the bundled FFmpeg (XMA decoding) for Android and leave SDL3 out of the Android build. |
| P12 | `p12-android-march-option.patch` | Root `CMakeLists.txt` | M4 | `XENIA_ANDROID_MARCH` cache option (default: the Fold 7 target) so a test build for the Android emulator's ARMv8.0 translator can pass `armv8-a`. |
| P13 | `p13-vulkan-debug-utils-cvar.patch` | `src/xenia/ui/vulkan/vulkan_instance.cc` | M4 | `vulkan_debug_utils` cvar, off on Android: object names and driver messages are a development aid, and the Android emulator's Vulkan driver crashes in `vkSetDebugUtilsObjectNameEXT`. Validation still enables the extension. |
| P14 | `p14-elf-module-is-not-a-xex.patch` | `src/xenia/kernel/user_module.{h,cc}` | M4 | `UserModule::xex_module()` is null for a module that is not a XEX, and an ELF module finishes loading without the XEX second stage. A file with ELF magic either runs or fails with a status instead of being read through `XexModule`'s layout. |
| P15 | `p15-android-descriptor-paths.patch` | `src/xenia/base/filesystem.h`, `filesystem_posix.cc`, `mapped_memory_posix.cc` | M4 | `OpenFile` and `MappedMemory::Open` duplicate the descriptor a `/proc/self/fd/N` path names instead of opening the path. A Storage Access Framework document reaches the app as an open descriptor, and Android refuses to open it a second time by path (ADR-0011). |
| P16 | `p16-android-register-jit-fdes.patch` | `src/xenia/cpu/backend/a64/a64_code_cache_posix.cc` | M4 | Register each JIT function's FDE on its own on Android, as on macOS: the NDK's `__register_frame` is LLVM libunwind's and takes one FDE, not a `[CIE | FDE | terminator]` block. Without it the unwinder knows no JIT frame, and the exception `XThread::Reenter` throws when a title switches stacks (`KeSetCurrentStackPointers`) ends the process. The library links the C++ runtime statically so that this registration and `throw` share one unwinder (`emulator-core/build.gradle.kts`). |
| P17 | `p17-android-gpu-stall-loop-parks.patch` | `src/xenia/gpu/command_processor.cc` | M4 | When the command ring is empty and the guest is not waiting on the graphics thread, spin 200 iterations without a system call and then block on the write-pointer event, instead of 500 `sched_yield` calls (the spin count is W12 in `docs/architecture/wolfram-derivations.md`). `CallInThread` sets the event so a posted call still wakes the thread; held signals and strict occlusion reports keep the yield loop. In the one scene measured on the phone the thread stalls about 25 times a second, so the patch removes at most 12,500 `sched_yield` calls a second there (est.: 25 stalls times the limit of 500), and the thread's CPU time did not change measurably (`docs/architecture/m4-verification.md`). |
| P18 | `p18-android-log-writer-blocks.patch` | `src/xenia/base/logging.cc` | M4 | The log writer waits with the blocking strategy on Android, as the timer queue already does off Windows. The spinning strategy never blocks: an idle writer makes 19 `sched_yield` calls and then sleeps 1 ms, forever, also while the title is paused. On the phone the writer's kernel time went from 4.1% of a core to none recorded. |
