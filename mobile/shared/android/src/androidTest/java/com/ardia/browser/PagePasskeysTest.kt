package com.ardia.browser

import android.content.pm.PackageManager
import android.os.Build
import android.webkit.WebView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.webkit.WebSettingsCompat
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PagePasskeysTest {
    private val harness = PageHarness()

    @Before
    fun setUp() {
        harness.server.page("/", "<title>ready</title>")
    }

    @After
    fun tearDown() = harness.close()

    private fun liveWebView(page: Page): WebView = harness.poll { onMain { (page as WebViewPage).webViewOrNull } }

    @Suppress("RequiresFeature")
    private fun support(webView: WebView): Int = onMain { WebSettingsCompat.getWebAuthenticationSupport(webView.settings) }

    @Test
    fun normalAndPrivatePagesLetAnySiteAskForPasskeys() {
        assumeTrue(PagePasskeys.featureSupported())
        val normal = harness.open("normal", "/")
        assertEquals(WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_BROWSER, support(liveWebView(normal)))
        assertEquals(true, PagePasskeys.entitled(harness.context))
        assumeTrue(onMain { harness.engine.separatesPrivatePages })
        val hidden = harness.open("private", "/", isPrivate = true)
        assertEquals(WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_BROWSER, support(liveWebView(hidden)))
    }

    @Test
    fun aSavedAnswerFromAnotherWebViewVersionIsNotReported() {
        PagePasskeys.noteEntitled(harness.context, true, provider = "com.example.webview/1")
        assertEquals(true, PagePasskeys.entitled(harness.context, provider = "com.example.webview/1"))
        assertEquals(null, PagePasskeys.entitled(harness.context, provider = "com.example.webview/2"))
        assertEquals(null, PagePasskeys.entitled(harness.context, provider = null))
        PagePasskeys.noteEntitled(harness.context, false, provider = "com.example.webview/2")
        assertEquals(false, PagePasskeys.entitled(harness.context, provider = "com.example.webview/2"))
        assertEquals(null, PagePasskeys.entitled(harness.context, provider = "com.example.webview/1"))
    }

    @Test
    fun theAppMayPassAPagesOriginToCredentialManager() {
        assumeTrue(Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
        assertEquals(PackageManager.PERMISSION_GRANTED, harness.context.checkSelfPermission("android.permission.CREDENTIAL_MANAGER_SET_ORIGIN"))
    }

    @Test
    fun withoutTheWebViewFeatureNothingChanges() {
        onMain { harness.engine.passkeysSupported = false }
        val normal = harness.open("unsupported", "/")
        val webView = liveWebView(normal)
        harness.awaitTitle(normal, "ready")
        assertEquals(false, PagePasskeys.entitled(harness.context))
        assertFalse(onMain { PagePasskeys.allowForAnySite(webView.settings, supported = false) })
        if (PagePasskeys.featureSupported()) assertEquals(WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_NONE, support(webView))
        assumeTrue(onMain { harness.engine.separatesPrivatePages })
        val hidden = harness.open("unsupported-private", "/", isPrivate = true)
        val privateView = liveWebView(hidden)
        harness.awaitTitle(hidden, "ready")
        if (PagePasskeys.featureSupported()) assertEquals(WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_NONE, support(privateView))
        assertTrue(onMain { hidden.state.value.isLive })
    }
}
