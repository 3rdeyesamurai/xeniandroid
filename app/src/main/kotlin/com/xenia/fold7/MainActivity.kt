package com.xenia.fold7

import android.app.Activity
import android.os.Bundle
import android.widget.TextView
import com.xenia.fold7.nativebridge.NativeRuntime

/**
 * Minimal M0 shell activity proving the :app -> :emulator-core -> JNI -> Rust FFI path.
 * Replaced by Jetpack Compose Fold 7 UI in M5 (Frontend Engineer).
 */
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val greeting = NativeRuntime.helloFromRust()
        val pageSize = NativeRuntime.hostPageSizeBytes()
        val view = TextView(this).apply {
            text = "$greeting (pageSize=$pageSize)"
        }
        setContentView(view)
    }
}
