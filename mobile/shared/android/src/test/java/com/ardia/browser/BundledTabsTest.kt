package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class BundledTabsTest {
    @Test
    fun webPagesWithoutProviderStateUseChromium() {
        val urls = listOf("https://example.test", "http://example.test", "file:///secret", "content://test", "data:text/html,hi", "javascript:void(0)", null)
        for (url in urls) for (kind in VisitKind.entries) for (private in listOf(false, true)) {
            for (state in listOf(null, byteArrayOf(1))) {
                val setup = PageSetup(url, isPrivate = private, savedState = state, firstVisit = kind)
                assertEquals(url in urls.take(2) && state == null, setup.canUseBundledChromium())
            }
        }
    }
}
