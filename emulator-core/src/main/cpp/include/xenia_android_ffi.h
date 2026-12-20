#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Unified panic-free status codes (docs/architecture/contracts/ffi/README.md).
typedef enum XeStatus {
  XE_STATUS_OK = 0,
  XE_STATUS_INVALID_ARG = -1,
  XE_STATUS_NOT_INITIALIZED = -2,
  XE_STATUS_ALREADY_INITIALIZED = -3,
  XE_STATUS_OUT_OF_MEMORY = -4,
  XE_STATUS_IO_ERROR = -5,
  XE_STATUS_PERMISSION_DENIED = -6,
  XE_STATUS_JIT_WX_MAPPING_DENIED = -7,
  XE_STATUS_DRIVER_SHA_MISMATCH = -8,
  XE_STATUS_DRIVER_ZIP_UNSAFE = -9,
  XE_STATUS_DRIVER_ELF_INVALID = -10,
  XE_STATUS_DRIVER_LOAD_FAILED = -11,
  XE_STATUS_CACHE_CORRUPT = -12,
  XE_STATUS_CACHE_STORAGE_LOW = -13,
  XE_STATUS_RING_FULL = -14,
  XE_STATUS_RING_EMPTY = -15,
  XE_STATUS_AUDIO_STREAM_DISCONNECTED = -16,
  XE_STATUS_UNSUPPORTED_PLATFORM_API = -17,
  XE_STATUS_INTERNAL_ERROR = -99,
} XeStatus;

const char* xe_hello_from_rust(void);
size_t xe_page_size_bytes(void);
size_t xe_page_align_up(size_t value);
size_t xe_telemetry_header_size(void);
size_t xe_telemetry_slot_size(void);

#ifdef __cplusplus
}
#endif
