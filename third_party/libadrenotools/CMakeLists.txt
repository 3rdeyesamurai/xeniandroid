# libadrenotools (ADR-0013 decision 1): three shared libraries, nothing else. This file is the repository's own,
# not upstream's. It is added by emulator-core/src/main/cpp/CMakeLists.txt after cmake/android-ndk.cmake, so the
# targets inherit -march (no SVE), the 16 KiB page-size link flags, --build-id=sha1 and ANDROID_STL=c++_static.
# All three must come from this one build with one STL: HookImplParams (std::string members) crosses from
# libadrenotools.so into libhook_impl.so. Nothing links these targets; turnip_loader dlopens libadrenotools.so
# at run time, and libadrenotools loads the other two from nativeLibraryDir.
cmake_minimum_required(VERSION 3.22)

if(NOT CMAKE_ANDROID_ARCH_ABI STREQUAL "arm64-v8a")
  message(FATAL_ERROR "libadrenotools supports arm64-v8a only, got '${CMAKE_ANDROID_ARCH_ABI}'")
endif()

set(ADRENOTOOLS_LINKERNSBYPASS_SOURCES
  ${CMAKE_CURRENT_SOURCE_DIR}/lib/linkernsbypass/android_linker_ns.cpp
  ${CMAKE_CURRENT_SOURCE_DIR}/lib/linkernsbypass/elf_soname_patcher.cpp
)

# The parent's -ffile-prefix-map covers only its own source tree; keep this directory's absolute path out of
# debug info and the build ID as well (GATE-C10).
set(ADRENOTOOLS_COMPILE_OPTIONS
  -Wall -Wextra
  -ffile-prefix-map=${CMAKE_CURRENT_SOURCE_DIR}=/third_party/libadrenotools
  -fdebug-prefix-map=${CMAKE_CURRENT_SOURCE_DIR}=/third_party/libadrenotools
)

add_library(adrenotools SHARED
  src/driver.cpp
  ${ADRENOTOOLS_LINKERNSBYPASS_SOURCES}
)
target_include_directories(adrenotools PRIVATE include lib/linkernsbypass)
target_compile_options(adrenotools PRIVATE ${ADRENOTOOLS_COMPILE_OPTIONS})
target_link_options(adrenotools PRIVATE
  -Wl,--exclude-libs,ALL
  -Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/adrenotools.map
)
set_target_properties(adrenotools PROPERTIES LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/adrenotools.map)
target_link_libraries(adrenotools PRIVATE android dl log)

add_library(hook_impl SHARED
  src/hook/hook_impl.cpp
  ${ADRENOTOOLS_LINKERNSBYPASS_SOURCES}
)
target_include_directories(hook_impl PRIVATE include lib/linkernsbypass)
target_compile_options(hook_impl PRIVATE ${ADRENOTOOLS_COMPILE_OPTIONS})
# No -z global here: it exposes linkernsbypass' data symbol android_get_exported_namespace (ADR-0013 R13-5).
target_link_options(hook_impl PRIVATE
  -Wl,--exclude-libs,ALL
  -Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/hook_impl.map
)
target_link_libraries(hook_impl PRIVATE android dl log)
set_target_properties(hook_impl PROPERTIES
  LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/hook_impl.map
  C_VISIBILITY_PRESET hidden
  CXX_VISIBILITY_PRESET hidden
  VISIBILITY_INLINES_HIDDEN ON
)

add_library(main_hook SHARED src/hook/main_hook.c)
target_compile_options(main_hook PRIVATE ${ADRENOTOOLS_COMPILE_OPTIONS})
# Its android_dlopen_ext / android_load_sphal_library must win symbol lookup inside the private libvulkan copy.
target_link_options(main_hook PRIVATE -Wl,-z,global)
target_link_libraries(main_hook PRIVATE hook_impl)
