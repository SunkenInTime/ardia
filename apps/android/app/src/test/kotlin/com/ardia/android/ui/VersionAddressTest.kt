package com.ardia.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class VersionAddressTest {
    @Test
    fun aboutKeepsGeneralAsItsParentOnBothLayouts() {
        assertEquals(listOf(SettingsPane.Root, SettingsPane.General, SettingsPane.About), SettingsNav.pathTo(SettingsPane.About))
        assertEquals(listOf(SettingsPane.Root, SettingsPane.SiteSettings), SettingsNav.pathTo(SettingsPane.SiteSettings))
    }

    @Test
    fun onlyExactUnscopedVersionAddressesOpenAbout() {
        for (scheme in listOf("ardia", "chrome")) {
            val address = "$scheme://version"
            for (text in listOf(address, "$address/", "  ${address.uppercase()}/  ")) {
                for (scoped in listOf(false, true)) {
                    assertEquals(text, !scoped, isVersionAddress(text, scoped))
                }
            }
            for (end in address.indices) assertFalse(isVersionAddress(address.take(end), false))
            for (suffix in listOf("//", "/more", "?a", "#top", "@example.org", ".example.org", ":443", " search")) {
                assertFalse(isVersionAddress(address + suffix, false))
            }
        }
        for (other in listOf("ardia://settings", "chrome://flags", "https://version", "find chrome://version", "chrome://verſion")) {
            assertFalse(isVersionAddress(other, false))
        }
    }
}
