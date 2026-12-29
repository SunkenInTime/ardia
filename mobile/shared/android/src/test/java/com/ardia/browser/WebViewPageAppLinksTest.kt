package com.ardia.browser

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.net.Uri
import android.os.Build
import android.os.Message
import android.webkit.WebResourceRequest
import android.webkit.WebView
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowWebView

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class WebViewPageAppLinksTest {
    private val app: Application = RuntimeEnvironment.getApplication()
    private var inApps = true
    private val sites = object : SitePreferences by SitePreferences.Defaults {
        override fun opensLinksInApps(host: String?, isPrivate: Boolean) = inApps
    }
    private val page = WebViewPage("tab-1", false, DevelopmentWebViewEngine(app, sitePreferences = sites), PageSetup.fresh("https://news.example/", VisitKind.Typed), null)
    private val webView = WebView(app).also { WebViewPage::class.java.getDeclaredField("webView").apply { isAccessible = true }.set(page, it) }

    @After
    fun close() = page.discard()

    private class Tap(private val url: String, private val redirect: Boolean = false) : WebResourceRequest {
        override fun getUrl(): Uri = Uri.parse(url)
        override fun isForMainFrame() = true
        override fun isRedirect() = redirect
        override fun hasGesture() = true
        override fun getMethod() = "GET"
        override fun getRequestHeaders() = emptyMap<String, String>()
    }

    private fun tapped(url: String, redirect: Boolean = false) = WebViewPageClient(page).shouldOverrideUrlLoading(webView, Tap(url, redirect))

    private fun opened(): String? = shadowOf(app).nextStartedActivity?.also { assertTrue(it.flags and Intent.FLAG_ACTIVITY_REQUIRE_NON_BROWSER != 0) }?.dataString

    private fun newWindow(url: String, gesture: Boolean = true): Boolean {
        shadowOf(webView).setHitTestResult(ShadowWebView.createHitTestResult(WebView.HitTestResult.SRC_ANCHOR_TYPE, url))
        return WebViewPageChromeClient(page).onCreateWindow(webView, false, gesture, Message.obtain())
    }

    @Test
    fun aLinkThatOpensANewTabGoesToItsAppInstead() = runTest(UnconfinedTestDispatcher()) {
        val windows = mutableListOf<PageEvent>()
        backgroundScope.launch { page.events.collect { if (it is PageEvent.OpenWindow) windows += it } }
        assertFalse(newWindow(VIDEO))
        assertEquals(VIDEO, opened())
        assertTrue(windows.isEmpty())
        assertTrue("without a tap", newWindow(VIDEO, gesture = false))
        inApps = false
        assertTrue("setting on Ardia", newWindow(VIDEO))
        assertNull(opened())
        assertEquals(2, windows.size)
    }

    @Test
    fun aNewTabWithinTheSameSiteStaysInArdia() {
        assertTrue(newWindow("https://video.news.example/1"))
        assertNull(opened())
        assertTrue(tapped("https://video.news.example/1"))
        assertEquals("an ordinary tap is as before", "https://video.news.example/1", opened())
    }

    @Test
    fun aFileStaysInArdiaInEitherKindOfTab() {
        assertFalse(tapped(FILE))
        assertTrue(newWindow(FILE))
        assertNull(opened())
    }

    @Test
    fun aTapGoesToTheAppAndARedirectDoesNot() {
        assertTrue(tapped(VIDEO))
        assertEquals(VIDEO, opened())
        assertFalse(tapped(VIDEO, redirect = true))
        assertNull(opened())
    }

    private fun installed(name: String, host: String?) {
        val component = ComponentName(name, "$name.Main")
        val packages = shadowOf(app.packageManager)
        packages.addOrUpdateActivity(packages.addActivityIfNotPresent(component).apply { exported = true })
        packages.addIntentFilterForActivity(
            component,
            IntentFilter(Intent.ACTION_VIEW).apply {
                addCategory(Intent.CATEGORY_DEFAULT)
                addCategory(Intent.CATEGORY_BROWSABLE)
                addDataScheme("https")
                host?.let { addDataAuthority(it, null) }
            },
        )
    }

    private fun onAndroid10(): Intent? = ExternalLauncher.tappedLinkIntent(app, VIDEO, Build.VERSION_CODES.Q)

    @Test
    fun android10KeepsALinkThatOnlyABrowserOpens() {
        assertNull(onAndroid10())
        installed("other.browser", null)
        assertNull(onAndroid10())
    }

    @Test
    fun android10OpensTheAppItWouldPick() {
        installed("video.app", "www.youtube.com")
        val intent = checkNotNull(onAndroid10())
        assertEquals("video.app", intent.`package`)
        assertEquals(VIDEO, intent.dataString)
        assertEquals(0, intent.flags and Intent.FLAG_ACTIVITY_REQUIRE_NON_BROWSER)
    }

    private companion object {
        const val VIDEO = "https://www.youtube.com/watch?v=1"
        const val FILE = "https://github.com/ardia-browser/ardia/releases/download/android-v1.1.4/Ardia-1.1.4.apk"
    }
}
