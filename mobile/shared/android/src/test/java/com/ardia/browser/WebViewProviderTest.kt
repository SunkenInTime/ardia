package com.ardia.browser

import android.content.pm.PackageInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowWebView

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class WebViewProviderTest {
    @Test
    fun theShippingEngineIdentifiesItself() {
        val engine = DevelopmentWebViewEngine(RuntimeEnvironment.getApplication())
        assertFalse(engine.isDevelopmentOnly)
        assertEquals("Android WebView", engine.name)
    }

    @Test
    fun detailsIdentifyTheActualProviderAndKeepItsFullVersion() {
        val engine = DevelopmentWebViewEngine(RuntimeEnvironment.getApplication())
        val provider = PackageInfo().apply {
            packageName = "org.example.webview"
            versionName = "131.0.6778.260"
        }
        ShadowWebView.setCurrentWebViewPackage(provider)
        assertEquals("131.0.6778.260\norg.example.webview", engine.providerDetails())
        for (missing in listOf(null, "", " ")) {
            provider.versionName = missing
            assertEquals("Version unavailable\norg.example.webview", engine.providerDetails())
        }
        assertEquals("Version unavailable", webViewProviderDetails(null))
    }
}
