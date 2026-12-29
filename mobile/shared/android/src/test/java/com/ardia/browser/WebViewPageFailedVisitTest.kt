package com.ardia.browser

import android.content.Context
import android.webkit.WebView
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class WebViewPageFailedVisitTest {
    private lateinit var page: WebViewPage
    private lateinit var webView: FailedWebView

    private class FailedWebView(context: Context) : WebView(context) {
        var shownUrl: String? = null

        override fun getUrl(): String? = shownUrl

        override fun reload() = Unit
    }

    @Before
    fun setUp() {
        val context: Context = RuntimeEnvironment.getApplication()
        page = WebViewPage(
            id = "tab-1",
            isPrivate = false,
            engine = DevelopmentWebViewEngine(context),
            setup = PageSetup.fresh("https://example.com/", VisitKind.Typed),
            popup = null,
        )
        webView = FailedWebView(context)
        val field = WebViewPage::class.java.getDeclaredField("webView")
        field.isAccessible = true
        field.set(page, webView)
    }

    @After
    fun tearDown() {
        page.discard()
    }

    private fun failToLoad(
        url: String,
        targetPage: WebViewPage = page,
        targetWebView: FailedWebView = webView,
    ) {
        targetPage.pageStarted(targetWebView, url)
        targetPage.failed(targetWebView, url, NetworkFailure.HostNotFound)
        targetWebView.shownUrl = url
        targetPage.pageStarted(targetWebView, url)
        targetPage.historyUpdated(targetWebView, url, false)
        targetPage.pageFinished(targetWebView, url)
    }

    private fun visits(
        scope: kotlinx.coroutines.CoroutineScope,
        targetPage: WebViewPage = page,
    ): List<Pair<String, VisitKind>> {
        val visited = mutableListOf<Pair<String, VisitKind>>()
        scope.launch { targetPage.events.collect { if (it is PageEvent.Visited) visited += it.url to it.kind } }
        return visited
    }

    private fun restoredPage(url: String, savedState: ByteArray): Pair<WebViewPage, FailedWebView> {
        val context: Context = RuntimeEnvironment.getApplication()
        val restored = WebViewPage(
            id = "tab-1",
            isPrivate = false,
            engine = DevelopmentWebViewEngine(context),
            setup = PageSetup(url = url, savedState = savedState, firstVisit = VisitKind.Restored),
            popup = null,
        )
        val restoredWebView = FailedWebView(context)
        val webViewField = WebViewPage::class.java.getDeclaredField("webView")
        webViewField.isAccessible = true
        webViewField.set(restored, restoredWebView)
        val pendingVisitField = WebViewPage::class.java.getDeclaredField("pendingVisit")
        pendingVisitField.isAccessible = true
        pendingVisitField.set(restored, VisitKind.Restored)
        return restored to restoredWebView
    }

    @Test
    fun theErrorPageOfAFailedLoadIsNotAVisitAndThePageLoadedAfterItIs() = runTest(UnconfinedTestDispatcher()) {
        val visited = visits(backgroundScope)
        page.load("https://examfoople.com/")
        failToLoad("https://examfoople.com/")
        assertEquals(emptyList<Pair<String, VisitKind>>(), visited)

        page.load("https://example.com/")
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", false)
        page.pageFinished(webView, "https://example.com/")
        assertEquals(listOf("https://example.com/" to VisitKind.Typed), visited)
    }

    @Test
    fun aFailedLoadThatLoadsOnTryAgainIsVisitedOnceAsItWasFirstReached() = runTest(UnconfinedTestDispatcher()) {
        val visited = visits(backgroundScope)
        page.load("https://example.com/")
        failToLoad("https://example.com/")
        page.reload()
        failToLoad("https://example.com/")
        assertEquals(emptyList<Pair<String, VisitKind>>(), visited)

        page.reload()
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", true)
        page.pageFinished(webView, "https://example.com/")
        assertEquals(listOf("https://example.com/" to VisitKind.Typed), visited)

        page.reload()
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", true)
        assertEquals(1, visited.size)
    }

    @Test
    fun aFailedLoadWhoseTryAgainIsSentToAnotherAddressIsVisitedThere() = runTest(UnconfinedTestDispatcher()) {
        val visited = visits(backgroundScope)
        page.load("https://example.com/")
        failToLoad("https://example.com/")
        assertEquals(emptyList<Pair<String, VisitKind>>(), visited)

        page.reload()
        page.pageStarted(webView, "https://www.example.com/")
        page.historyUpdated(webView, "https://www.example.com/", true)
        page.pageFinished(webView, "https://www.example.com/")
        assertEquals(listOf("https://www.example.com/" to VisitKind.Typed), visited)
    }

    @Test
    fun aTryAgainSentToAnotherAddressThatAlsoFailsKeepsHowThePageWasFirstReached() = runTest(UnconfinedTestDispatcher()) {
        val visited = visits(backgroundScope)
        page.load("https://example.com/")
        failToLoad("https://example.com/")

        page.reload()
        page.pageStarted(webView, "https://www.example.com/")
        page.failed(webView, "https://www.example.com/", NetworkFailure.HostNotFound)
        webView.shownUrl = "https://www.example.com/"
        page.pageStarted(webView, "https://www.example.com/")
        page.historyUpdated(webView, "https://www.example.com/", true)
        page.pageFinished(webView, "https://www.example.com/")
        assertEquals(emptyList<Pair<String, VisitKind>>(), visited)

        page.reload()
        page.pageStarted(webView, "https://www.example.com/")
        page.historyUpdated(webView, "https://www.example.com/", true)
        page.pageFinished(webView, "https://www.example.com/")
        assertEquals(listOf("https://www.example.com/" to VisitKind.Typed), visited)
    }

    @Test
    fun aReloadThatFailsOnAPageAlreadyVisitedAddsNoVisitWhenItLoadsAgain() = runTest(UnconfinedTestDispatcher()) {
        val visited = visits(backgroundScope)
        page.load("https://example.com/")
        webView.shownUrl = "https://example.com/"
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", false)
        page.pageFinished(webView, "https://example.com/")
        assertEquals(1, visited.size)

        page.reload()
        failToLoad("https://example.com/")
        page.reload()
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", true)
        page.pageFinished(webView, "https://example.com/")
        assertEquals(1, visited.size)
    }

    @Test
    fun aFailedLoadSavedAndRestoredIsVisitedAsItWasFirstReached() = runTest(UnconfinedTestDispatcher()) {
        page.load("https://example.com/")
        failToLoad("https://example.com/")
        val saved = requireNotNull(page.saveState())

        val (restored, restoredWebView) = restoredPage("https://example.com/", saved)
        try {
            val visited = visits(backgroundScope, restored)
            restoredWebView.shownUrl = "https://example.com/"
            restored.pageStarted(restoredWebView, "https://example.com/")
            restored.historyUpdated(restoredWebView, "https://example.com/", false)
            restored.pageFinished(restoredWebView, "https://example.com/")
            assertEquals(listOf("https://example.com/" to VisitKind.Typed), visited)

            restored.reload()
            restored.pageStarted(restoredWebView, "https://example.com/")
            restored.historyUpdated(restoredWebView, "https://example.com/", true)
            assertEquals(1, visited.size)
        } finally {
            restored.discard()
        }
    }

    @Test
    fun aFailedLoadThatFailsAgainAfterRestoreKeepsItsFirstVisitKindOnRetry() = runTest(UnconfinedTestDispatcher()) {
        page.load("https://example.com/")
        failToLoad("https://example.com/")
        val saved = requireNotNull(page.saveState())

        val (restored, restoredWebView) = restoredPage("https://example.com/", saved)
        try {
            val visited = visits(backgroundScope, restored)
            failToLoad("https://example.com/", restored, restoredWebView)
            assertEquals(emptyList<Pair<String, VisitKind>>(), visited)

            restored.reload()
            restored.pageStarted(restoredWebView, "https://example.com/")
            restored.historyUpdated(restoredWebView, "https://example.com/", true)
            restored.pageFinished(restoredWebView, "https://example.com/")
            assertEquals(listOf("https://example.com/" to VisitKind.Typed), visited)
        } finally {
            restored.discard()
        }
    }

    @Test
    fun aPreviouslyVisitedPageRestoredFromSavedStateIsNotDuplicated() = runTest(UnconfinedTestDispatcher()) {
        val initialVisited = visits(backgroundScope)
        page.load("https://example.com/")
        webView.shownUrl = "https://example.com/"
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", false)
        page.pageFinished(webView, "https://example.com/")
        assertEquals(listOf("https://example.com/" to VisitKind.Typed), initialVisited)
        val saved = requireNotNull(page.saveState())

        val (restored, restoredWebView) = restoredPage("https://example.com/", saved)
        try {
            val visited = visits(backgroundScope, restored)
            restoredWebView.shownUrl = "https://example.com/"
            restored.pageStarted(restoredWebView, "https://example.com/")
            restored.historyUpdated(restoredWebView, "https://example.com/", false)
            restored.pageFinished(restoredWebView, "https://example.com/")
            assertEquals(listOf("https://example.com/" to VisitKind.Restored), visited)
        } finally {
            restored.discard()
        }

        val (retriedAfterRestore, retriedWebView) = restoredPage("https://example.com/", saved)
        try {
            val visited = visits(backgroundScope, retriedAfterRestore)
            failToLoad("https://example.com/", retriedAfterRestore, retriedWebView)
            retriedAfterRestore.reload()
            retriedAfterRestore.pageStarted(retriedWebView, "https://example.com/")
            retriedAfterRestore.historyUpdated(retriedWebView, "https://example.com/", true)
            retriedAfterRestore.pageFinished(retriedWebView, "https://example.com/")
            assertEquals(emptyList<Pair<String, VisitKind>>(), visited)
        } finally {
            retriedAfterRestore.discard()
        }
    }

    @Test
    fun aFreshNavigationToTheSameAddressAfterAFailedLinkReportsItsOwnVisitKind() = runTest(UnconfinedTestDispatcher()) {
        val visited = visits(backgroundScope)
        page.startRendererNavigation(webView, "https://example.com/", isRedirect = false, hasGesture = true)
        failToLoad("https://example.com/")
        assertEquals(emptyList<Pair<String, VisitKind>>(), visited)

        page.load("https://example.com/")
        page.pageStarted(webView, "https://example.com/")
        page.historyUpdated(webView, "https://example.com/", false)
        page.pageFinished(webView, "https://example.com/")
        assertEquals(listOf("https://example.com/" to VisitKind.Typed), visited)
    }
}
