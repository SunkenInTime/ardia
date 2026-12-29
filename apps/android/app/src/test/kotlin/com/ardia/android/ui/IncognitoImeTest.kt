package com.ardia.android.ui

import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class IncognitoImeTest {
    @Test
    fun incognitoImeOptionsAddsFlagWithoutClearingExistingFlags() {
        val base = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_FULLSCREEN
        val normal = incognitoImeOptions(base, incognito = false)
        assertEquals(base, normal)
        assertEquals(0, normal and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING)

        val incognito = incognitoImeOptions(base, incognito = true)
        assertTrue((incognito and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING) != 0)
        assertEquals(EditorInfo.IME_ACTION_SEARCH, incognito and EditorInfo.IME_MASK_ACTION)
        assertTrue((incognito and EditorInfo.IME_FLAG_NO_FULLSCREEN) != 0)
    }
}
