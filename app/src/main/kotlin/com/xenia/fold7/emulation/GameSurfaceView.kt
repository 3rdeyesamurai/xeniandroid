package com.xenia.fold7.emulation

import android.content.Context
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection

/**
 * Game [SurfaceView] that can take taps for Xenia dialogs and act as a text editor when a guest
 * profile field is focused, so the onboard keyboard can type a gamertag.
 */
class GameSurfaceView(
    context: Context,
    private val guestUi: GuestUiInput,
) : SurfaceView(context) {
    @Volatile
    var wantsText: Boolean = false

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    fun attachSurfaceCallbacks(onSurface: (android.view.Surface?) -> Unit) {
        holder.addCallback(
            object : SurfaceHolder.Callback {
                override fun surfaceCreated(h: SurfaceHolder) = onSurface(h.surface)

                override fun surfaceChanged(h: SurfaceHolder, format: Int, width: Int, height: Int) =
                    onSurface(h.surface)

                override fun surfaceDestroyed(h: SurfaceHolder) = onSurface(null)
            },
        )
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            requestFocus()
        }
        return guestUi.onTouch(event) || super.onTouchEvent(event)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        guestUi.onKey(event) || super.onKeyDown(keyCode, event)

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean =
        guestUi.onKey(event) || super.onKeyUp(keyCode, event)

    override fun onCheckIsTextEditor(): Boolean = wantsText

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        if (!wantsText) return null
        outAttrs.inputType = EditorInfo.TYPE_CLASS_TEXT or
            EditorInfo.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
            EditorInfo.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        outAttrs.imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        return object : BaseInputConnection(this, false) {
            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                if (!text.isNullOrEmpty()) guestUi.commitText(text)
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                if (beforeLength > 0) guestUi.deleteBackward(beforeLength)
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean = guestUi.onKey(event) || super.sendKeyEvent(event)

            override fun performEditorAction(actionCode: Int): Boolean {
                guestUi.pressEnter()
                return true
            }
        }
    }
}
