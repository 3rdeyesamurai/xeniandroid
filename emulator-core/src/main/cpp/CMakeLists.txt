cmake_minimum_required(VERSION 3.22)
project(xenia_android_core LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

include(cmake/android-ndk.cmake)

set(XENIA_RUST_LIB_DIR "" CACHE PATH "Directory containing libxenia_android_runtime.a")
if(NOT XENIA_RUST_LIB_DIR)
  message(FATAL_ERROR "XENIA_RUST_LIB_DIR must point to the cargo-ndk output directory")
endif()

add_library(xenia_android_runtime STATIC IMPORTED)
set_target_properties(xenia_android_runtime PROPERTIES
  IMPORTED_LOCATION "${XENIA_RUST_LIB_DIR}/libxenia_android_runtime.a"
)

add_library(xenia_android_core SHARED
  bridges/lifecycle_jni.cpp
  bridges/surface_jni.cpp
  bridges/saf_fd_jni.cpp
  bridges/input_ndk_bridge.cpp
  bridges/xenia_memory_bridge.cpp
  bridges/xenia_telemetry_bridge.cpp
  bridges/aaudio_bridge.cpp
  bridges/adpf_ndk_bridge.cpp
  bridges/vulkan_loader_bridge.cpp
  bridges/driver_jni.cpp
)

target_include_directories(xenia_android_core PRIVATE
  ${CMAKE_CURRENT_SOURCE_DIR}/include
)

# GATE-C6: libvulkan.so is never a DT_NEEDED entry; the runtime opens the Vulkan
# loader with dlopen (turnip_loader).
# GATE-C9: Audio uses NDK libaaudio.so exclusively (zero AudioTrack).
target_link_libraries(xenia_android_core PRIVATE
  xenia_android_runtime
  aaudio
  android
  log
)

# Emulator host (ADR-0011): the patched Xenia core when XENIA_UPSTREAM_DIR is
# set, otherwise a stub that reports XE_STATUS_CORE_NOT_LINKED.
set(XENIA_UPSTREAM_DIR "" CACHE PATH "Patched xenia-edge source tree; empty builds without the Xenia core")
set(XENIA_UPSTREAM_BUILD_DIR "" CACHE PATH "Build tree holding the upstream static libraries")
if(XENIA_UPSTREAM_DIR)
  include(cmake/xenia-upstream.cmake)
else()
  target_sources(xenia_android_core PRIVATE host/host_stub.cc)
endif()
