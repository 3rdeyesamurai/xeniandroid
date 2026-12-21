# android-ndk.cmake — NDK r29 arm64-v8a flags (ADR-0006, GATE-C4/C5/C6/C10)
option(XENIA_CROSS_LTO "Enable Cross-Language ThinLTO with Rust LLVM 21" OFF)

add_compile_definitions(
  VK_NO_PROTOTYPES=1
  XE_ARCH_ARM64=1
)

# The Android emulator's arm64 translator implements baseline ARMv8.0 only; a
# test build for it passes -DXENIA_ANDROID_MARCH=armv8-a (the upstream build
# takes the same option).
set(XENIA_ANDROID_MARCH "armv8.7-a+crc+dotprod+fp16+lse" CACHE STRING
    "Android -march value; the default is the Fold 7 target")

add_compile_options(
  -march=${XENIA_ANDROID_MARCH}
  -ffile-prefix-map=${CMAKE_SOURCE_DIR}=/src
  -ffile-prefix-map=${CMAKE_BINARY_DIR}=/build
  -fdebug-prefix-map=${CMAKE_SOURCE_DIR}=/src
  -fdebug-prefix-map=${CMAKE_BINARY_DIR}=/build
)

add_link_options(
  -Wl,-z,max-page-size=16384
  -Wl,-z,common-page-size=16384
  -Wl,--build-id=sha1
)

if(XENIA_CROSS_LTO)
  add_compile_options(-flto=thin)
  add_link_options(-flto=thin -fuse-ld=lld)
endif()
