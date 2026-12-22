# xenia-upstream.cmake — links the patched Xenia core (ADR-0011).
#
# The Gradle task :emulator-core:xeniaUpstreamBuild compiles the patched
# xenia-edge tree into static libraries under XENIA_UPSTREAM_BUILD_DIR. This
# file compiles the emulator host (host/*.cc) against upstream headers with
# upstream's own language level and definitions, then links everything into
# libxenia_android_core.so.

if(NOT EXISTS "${XENIA_UPSTREAM_DIR}/src/xenia/emulator.h")
  message(FATAL_ERROR "XENIA_UPSTREAM_DIR is not a xenia-edge tree: ${XENIA_UPSTREAM_DIR}")
endif()
if(NOT EXISTS "${XENIA_UPSTREAM_BUILD_DIR}/obj/Android/libxenia-core.a")
  message(FATAL_ERROR
    "No upstream libraries in XENIA_UPSTREAM_BUILD_DIR (${XENIA_UPSTREAM_BUILD_DIR}). "
    "Run :emulator-core:xeniaUpstreamBuild first.")
endif()

file(GLOB XENIA_UPSTREAM_ARCHIVES "${XENIA_UPSTREAM_BUILD_DIR}/obj/Android/*.a")
file(GLOB XENIA_HOST_SOURCES CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/host/*.cc")
list(FILTER XENIA_HOST_SOURCES EXCLUDE REGEX "/host_stub\\.cc$")

add_library(xenia_fold7_host OBJECT ${XENIA_HOST_SOURCES})
set_target_properties(xenia_fold7_host PROPERTIES
  CXX_STANDARD 20
  CXX_EXTENSIONS ON  # upstream headers are built as gnu++20
  POSITION_INDEPENDENT_CODE ON
)
# The exact definitions the upstream archives are compiled with. Upstream
# headers change class layouts and inline code on them, and the archives are
# always a Release build, so NDEBUG is set for every variant of this app.
target_compile_definitions(xenia_fold7_host PRIVATE
  NDEBUG
  IMGUI_DISABLE_DEFAULT_FONT_BITMAP
  IMGUI_DISABLE_OBSOLETE_FUNCTIONS
  IMGUI_USE_STB_SPRINTF
  IMGUI_USE_WCHAR32
  USE_CPP17
  VULKAN_HPP_NO_TO_STRING
  _LIB
  _NO_DEBUG_HEAP=1
)
target_compile_options(xenia_fold7_host PRIVATE
  -Wno-switch
  -Wno-attributes
  -Wno-deprecated-volatile
  -Wno-deprecated-enum-enum-conversion
  -Wno-nontrivial-memcall
)
target_include_directories(xenia_fold7_host PRIVATE
  ${CMAKE_CURRENT_SOURCE_DIR}/include
  ${XENIA_UPSTREAM_DIR}
  ${XENIA_UPSTREAM_DIR}/src
  ${XENIA_UPSTREAM_BUILD_DIR}  # generated version.h
  ${XENIA_UPSTREAM_DIR}/third_party/fmt/include
)
target_include_directories(xenia_fold7_host SYSTEM PRIVATE
  ${XENIA_UPSTREAM_DIR}/third_party
)

target_sources(xenia_android_core PRIVATE $<TARGET_OBJECTS:xenia_fold7_host>)

# The core, the Rust runtime and the host reference each other, so they share
# one link group. --exclude-libs keeps archive symbols (FFmpeg, mbedtls, zlib,
# zstd) out of the dynamic symbol table: they must not clash with platform
# libraries, and FFmpeg's NEON assembly only links against non-preemptible
# symbols.
get_target_property(XENIA_RUST_ARCHIVE xenia_android_runtime IMPORTED_LOCATION)
target_link_libraries(xenia_android_core PRIVATE
  -Wl,--start-group
  ${XENIA_UPSTREAM_ARCHIVES}
  ${XENIA_RUST_ARCHIVE}
  -Wl,--end-group
  dl
  m
  nativewindow  # ANativeWindow_setFrameRate (host_ui.cc)
)
target_link_options(xenia_android_core PRIVATE
  -Wl,--exclude-libs,ALL
  -Wl,--gc-sections
)
