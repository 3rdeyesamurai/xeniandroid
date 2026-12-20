#include "xenia_android_ffi.h"

namespace xe::android::memory {

size_t host_page_size() noexcept { return xe_page_size_bytes(); }

size_t align_up(size_t value) noexcept { return xe_page_align_up(value); }

int32_t create_guest_memfd(uint64_t size_bytes, int32_t* out_fd) noexcept {
  return xe_mem_create_guest_memfd(size_bytes, out_fd);
}

int32_t map_wx_jit(size_t size_bytes, uintptr_t preferred_rx_addr,
                   XeWxMapping* out_mapping, int32_t* out_errno) noexcept {
  return xe_mem_map_wx_jit(size_bytes, preferred_rx_addr, out_mapping,
                           out_errno);
}

int32_t unmap_wx_jit(XeWxMapping* mapping) noexcept {
  return xe_mem_unmap_wx_jit(mapping);
}

int32_t install_thread_altstack() noexcept {
  return xe_exc_install_thread_altstack();
}

int32_t install_exception_trampoline(uintptr_t guest_base, size_t guest_len,
                                     XeCppFaultHandler handler) noexcept {
  return xe_exc_install_trampoline(guest_base, guest_len, handler);
}

int32_t uninstall_exception_trampoline() noexcept {
  return xe_exc_uninstall_trampoline();
}

int32_t create_writewatch(uint64_t region_bytes, size_t* out_handle) noexcept {
  return xe_ww_create(region_bytes, out_handle);
}

int32_t mark_writewatch_dirty(size_t handle, uint64_t guest_offset) noexcept {
  return xe_ww_mark_dirty(handle, guest_offset);
}

int32_t drain_writewatch_ranges(size_t handle, XeDirtyRange* out_ranges,
                                size_t max_ranges, size_t* out_count) noexcept {
  return xe_ww_drain_ranges(handle, out_ranges, max_ranges, out_count);
}

int32_t destroy_writewatch(size_t handle) noexcept {
  return xe_ww_destroy(handle);
}

}  // namespace xe::android::memory
