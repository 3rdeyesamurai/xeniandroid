package com.xenia.fold7.about

import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import java.io.FileNotFoundException

class LicensesViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    @Test
    fun openingReadsTheNoticesOnceAndClosingHidesThem() {
        var reads = 0
        val v = LicensesViewModel({ reads++; "# Third-party notices\nMesa: MIT" }, Dispatchers.Unconfined)
        assertFalse(v.state.value.visible)
        v.open()
        assertTrue(v.state.value.visible)
        assertEquals("# Third-party notices\nMesa: MIT", v.state.value.text)
        assertNull(v.state.value.error)
        v.close()
        assertFalse(v.state.value.visible)
        v.open()
        assertEquals(1, reads)
    }

    @Test
    fun aMissingAssetIsExplainedNotFatal() {
        val v = LicensesViewModel({ throw FileNotFoundException(LicensesViewModel.LICENSES_ASSET) }, Dispatchers.Unconfined)
        v.open()
        assertTrue(v.state.value.visible)
        assertFalse(v.state.value.loading)
        assertNull(v.state.value.text)
        assertEquals(LicensesViewModel.MISSING_MESSAGE, v.state.value.error)
    }

    @Test
    fun anEmptyAssetCountsAsMissing() {
        val v = LicensesViewModel({ "  \n" }, Dispatchers.Unconfined)
        v.open()
        assertEquals(LicensesViewModel.MISSING_MESSAGE, v.state.value.error)
    }

    @Test
    fun theAssetPathIsTheOneDevopsPackages() = assertEquals("licenses/THIRD_PARTY_NOTICES.md", LicensesViewModel.LICENSES_ASSET)
}
