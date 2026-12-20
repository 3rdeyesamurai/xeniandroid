package com.xenia.fold7.nativebridge

/**
 * App-side helpers for the canonical [XeStatus] that lives in :emulator-core (single source of truth for the FFI code table,
 * docs/architecture/contracts/ffi/README.md section 1). Kept here so :emulator-core stays Backend-owned.
 */
val XeStatus.isOk: Boolean get() = this == XeStatus.OK
