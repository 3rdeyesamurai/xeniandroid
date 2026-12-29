package com.xenia.fold7.ui.components

import androidx.compose.runtime.saveable.SaverScope
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CollapsibleStateTest {
    private val scope = SaverScope { true }

    private fun saveAndRestore(state: CollapsibleState): CollapsibleState {
        val saved = with(CollapsibleState.Saver) { scope.save(state) }
        return CollapsibleState.Saver.restore(requireNotNull(saved))!!
    }

    @Test
    fun startsInTheRequestedState() {
        assertTrue(CollapsibleState(initiallyExpanded = true).expanded)
        assertFalse(CollapsibleState(initiallyExpanded = false).expanded)
    }

    @Test
    fun toggleFlipsBothWays() {
        val s = CollapsibleState(initiallyExpanded = false)
        s.toggle()
        assertTrue(s.expanded)
        s.toggle()
        assertFalse(s.expanded)
    }

    @Test
    fun chevronAndTalkBackFollowTheState() {
        val s = CollapsibleState(initiallyExpanded = false)
        assertEquals(0f, s.chevronDegrees)
        assertEquals("Collapsed", s.stateLabel)
        s.toggle()
        assertEquals(180f, s.chevronDegrees)
        assertEquals("Expanded", s.stateLabel)
    }

    @Test
    fun saverRestoresTheUserChoiceNotTheInitialValue() {
        val s = CollapsibleState(initiallyExpanded = true)
        s.toggle()
        assertFalse(saveAndRestore(s).expanded)
        s.toggle()
        assertTrue(saveAndRestore(s).expanded)
    }

    @Test
    fun savedValueIsBundleable() {
        val saved = with(CollapsibleState.Saver) { scope.save(CollapsibleState(initiallyExpanded = true)) }
        assertEquals(true, saved)
    }
}
