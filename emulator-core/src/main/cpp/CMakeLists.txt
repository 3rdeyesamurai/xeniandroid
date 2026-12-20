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

# GATE-C6: Never link libvulkan.so; Vulkan is loaded exclusively via turnip_loader.
# GATE-C9: Audio uses NDK libaaudio.so exclusively (zero AudioTrack).
target_link_libraries(xenia_android_core PRIVATE
  xenia_android_runtime
  aaudio
  android
  log
)
