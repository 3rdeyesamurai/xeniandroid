# Upstream Xenia Patch Queue (P1–P10)

Minimal numbered patches applied on top of `has207/xenia-edge @ 8f8d7a3c70a388715e58161fdddbc98f921d0b8a` (`NFR-17`):

- `p10-m01-android-ndk.patch` (**active, verified in M0.1**): Android NDK r29 `arm64-v8a` CMake/Boost.Context/host-shader-cc fixes. Used with `scripts/xenia-shader-cc-py`.
- `P1–P9`: Planned for M2–M4 (Turnip loader, 4.5 GiB sparse memfd, W^X JIT memfd, FlushCodeRange, audio bridge, Vulkan bring-up flags).
