package com.ardia.browser

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaControllersTest {
    @Test
    fun onlyArdiaItselfAndTheSystemsTrustedControllersMayConnect() {
        val ardia = 10_207
        assertTrue(PageMediaControllers.accepts(controllerUid = ardia, ownUid = ardia, trusted = false))
        assertTrue(PageMediaControllers.accepts(controllerUid = 1_000, ownUid = ardia, trusted = true))
        assertTrue(PageMediaControllers.accepts(controllerUid = 10_150, ownUid = ardia, trusted = true))
        assertFalse(PageMediaControllers.accepts(controllerUid = 10_300, ownUid = ardia, trusted = false))
        assertFalse(PageMediaControllers.accepts(controllerUid = -1, ownUid = ardia, trusted = false))
    }
}
