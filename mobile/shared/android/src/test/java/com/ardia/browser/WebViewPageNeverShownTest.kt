package com.ardia.browser

import android.app.Application
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.os.Looper
import android.webkit.ValueCallback
import android.webkit.WebBackForwardList
import android.webkit.WebHistoryItem
import android.webkit.WebResourceRequest
import android.webkit.WebView
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class WebViewPageNeverShownTest {
    private val app: Application = RuntimeEnvironment.getApplication()

    private class Item(private val address: String) : WebHistoryItem() {
        override fun getUrl() = address
        override fun getOriginalUrl() = address
        override fun getTitle() = address
        override fun getFavicon(): Bitmap? = null
        override fun clone() = Item(address)
    }

    private class History(private val urls: List<String>) : WebBackForwardList() {
        override fun getCurrentItem(): WebHistoryItem? = urls.lastOrNull()?.let(::Item)
        override fun getCurrentIndex() = urls.lastIndex
        override fun getItemAtIndex(index: Int): WebHistoryItem? = urls.getOrNull(index)?.let(::Item)
        override fun getSize() = urls.size
        override fun clone() = History(urls)
    }

    private class Shown(context: Context, private val urls: List<String>, private val children: String) : WebView(context) {
        var whileAsked: () -> Unit = {}

        override fun evaluateJavascript(script: String, callback: ValueCallback<String>?) {
            whileAsked()
            callback?.onReceiveValue(children)
        }

        override fun copyBackForwardList(): WebBackForwardList = History(urls)
    }

    private object Tap : WebResourceRequest {
        override fun getUrl(): Uri = Uri.parse("https://www.youtube.com/watch?v=1")
        override fun isForMainFrame() = true
        override fun isRedirect() = false
        override fun hasGesture() = true
        override fun getMethod() = "GET"
        override fun getRequestHeaders() = emptyMap<String, String>()
    }

    private fun events(vararg history: String, isPrivate: Boolean = false, children: String = "0", act: (WebViewPage, Shown) -> Unit): List<String> {
        val seen = mutableListOf<String>()
        runTest(UnconfinedTestDispatcher()) {
            val sites = object : SitePreferences by SitePreferences.Defaults {
                override fun opensLinksInApps(host: String?, isPrivate: Boolean) = true
            }
            val page = WebViewPage("tab-1", isPrivate, DevelopmentWebViewEngine(app, sitePreferences = sites), PageSetup(isPrivate = isPrivate), null)
            val web = Shown(app, history.toList(), children)
            WebViewPage::class.java.getDeclaredField("webView").apply { isAccessible = true }.set(page, web)
            backgroundScope.launch { page.events.collect { seen += it::class.simpleName.orEmpty() } }
            act(page, web)
            assertTrue("a page never closes inside its own callback", "CloseRequested" !in seen)
            shadowOf(Looper.getMainLooper()).idle()
            page.discard()
        }
        return seen
    }

    private fun download(url: String): (WebViewPage, Shown) -> Unit = { page, web -> page.downloadStarted(web, url, null, null, "application/zip", 1) }

    @Test
    fun aTabThatOnlyDownloadedClosesAfterItAsked() {
        assertEquals(listOf("Download", "CloseRequested"), events(act = download(FILE)))
        assertEquals(listOf("Download", "CloseRequested"), events("about:blank", act = download(FILE)))
    }

    @Test
    fun aTabWithAPageStaysOpen() {
        assertEquals(listOf("Download"), events("https://news.example/", act = download(FILE)))
        assertEquals(listOf("Download"), events("about:blank", "https://news.example/", act = download(FILE)))
    }

    @Test
    fun aTabThatStartsAPageBeforeItClosesStaysOpen() {
        val next = "https://files.example/thanks"
        assertEquals(listOf("Download"), events { page, web -> download(FILE)(page, web); page.load(next) })
        assertEquals(listOf("Download"), events { page, web ->
            download(FILE)(page, web)
            web.whileAsked = { page.startRendererNavigation(web, next, isRedirect = false, hasGesture = false) }
        })
    }

    @Test
    fun aTabTheSiteWroteInStaysOpen() {
        assertEquals(listOf("Download"), events("about:blank", children = "1", act = download(FILE)))
    }

    @Test
    fun aFileThePageMadeAndAnIncognitoDownloadKeepTheirTab() {
        assertEquals(listOf("Download"), events(act = download("blob:https://news.example/1")))
        assertEquals(listOf("Download"), events(isPrivate = true, act = download(FILE)))
    }

    @Test
    fun aTabThatOnlyOpenedAnAppCloses() {
        val tap: (WebViewPage, Shown) -> Unit = { page, web -> assertTrue(WebViewPageClient(page).shouldOverrideUrlLoading(web, Tap)) }
        assertEquals(listOf("CloseRequested"), events(act = tap))
        assertEquals(emptyList<String>(), events("https://news.example/", act = tap))
    }

    private companion object {
        const val FILE = "https://files.example/a.zip"
    }
}
