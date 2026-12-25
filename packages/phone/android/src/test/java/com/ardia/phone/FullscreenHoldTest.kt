package com.ardia.phone

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.view.View
import android.webkit.WebChromeClient
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.ardia.browser.DevelopmentWebViewEngine
import com.ardia.browser.FullscreenVideo
import com.ardia.browser.PageMediaWebView
import com.ardia.browser.PageSetup
import com.ardia.browser.PageState
import com.ardia.browser.VisitKind
import com.ardia.browser.WebViewPage
import com.ardia.browser.WebViewPageChromeClient
import com.ardia.browser.holdWindow
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class FullscreenHoldTest {
    private class Seen(context: Context) : View(context) {
        val visibilities = ArrayList<Int>()

        override fun onWindowVisibilityChanged(visibility: Int) {
            super.onWindowVisibilityChanged(visibility)
            visibilities += visibility
        }
    }

    @Test
    fun aHeldFullscreenVideoIsToldItsWindowIsVisibleWhileTheActivityHidesAndTheRealStateOnceReleased() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = Seen(activity)
        val video = FullscreenVideo(view) {}
        val host = FullscreenHost()
        host.show(activity, video)
        video.held = true
        activity.window.decorView.dispatchWindowVisibilityChanged(View.GONE)
        assertEquals(View.VISIBLE, view.visibilities.last())
        video.held = false
        assertEquals(View.GONE, view.visibilities.last())
        video.held = true
        assertEquals(View.VISIBLE, view.visibilities.last())
        host.hide("exited")
        val seen = view.visibilities.size
        video.held = false
        assertEquals(seen, view.visibilities.size)
    }

    private fun pageWith(activity: Activity, web: PageMediaWebView): WebViewPage {
        val page = WebViewPage(
            id = "tab-1",
            isPrivate = false,
            engine = DevelopmentWebViewEngine(activity.applicationContext),
            setup = PageSetup.fresh("https://example.com/", VisitKind.Typed),
            popup = null,
        )
        WebViewPage::class.java.getDeclaredField("webView").apply { isAccessible = true }.set(page, web)
        return page
    }

    private fun shownFullscreen(page: WebViewPage, view: View): FullscreenVideo {
        WebViewPageChromeClient(page).onShowCustomView(view, WebChromeClient.CustomViewCallback { })
        return page.mutableFullscreen.value!!
    }

    @Test
    fun aFullscreenViewTheChromeClientShowsWhileItsPageIsHeldIsHeldAtOnceAndFollowsThePagesHold() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val page = pageWith(activity, PageMediaWebView(activity))
        page.holdWindow(true)
        val view = Seen(activity)
        val host = FullscreenHost()
        activity.window.decorView.dispatchWindowVisibilityChanged(View.GONE)
        host.show(activity, shownFullscreen(page, view))
        assertEquals(View.VISIBLE, view.visibilities.last())
        activity.window.decorView.dispatchWindowVisibilityChanged(View.GONE)
        assertEquals(View.VISIBLE, view.visibilities.last())
        page.holdWindow(false)
        assertEquals(View.GONE, view.visibilities.last())
        page.holdWindow(true)
        assertEquals(View.VISIBLE, view.visibilities.last())
        val unheldPage = pageWith(activity, PageMediaWebView(activity))
        val unheld = Seen(activity)
        host.show(activity, shownFullscreen(unheldPage, unheld))
        activity.window.decorView.dispatchWindowVisibilityChanged(View.GONE)
        assertEquals(View.GONE, unheld.visibilities.last())
    }

    @Test
    fun anUnheldFullscreenVideoSeesItsWindowHideAsUsual() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = Seen(activity)
        val host = FullscreenHost()
        host.show(activity, FullscreenVideo(view) {})
        activity.window.decorView.dispatchWindowVisibilityChanged(View.GONE)
        assertEquals(View.GONE, view.visibilities.last())
    }

    @Test
    fun openingTheKeyboardEndsFullscreenOnlyInAnIncognitoPage() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        for (incognito in listOf(false, true)) {
            val web = PageMediaWebView(activity).apply { noPersonalizedLearning = incognito }
            val page = pageWith(activity, web)
            val view = View(activity)
            val host = FullscreenHost()
            host.show(activity, shownFullscreen(page, view))
            fun keyboard(isOpen: Boolean) {
                val insets = WindowInsetsCompat.Builder().setVisible(WindowInsetsCompat.Type.ime(), isOpen).build()
                ViewCompat.dispatchApplyWindowInsets(view.parent as View, insets)
                shadowOf(Looper.getMainLooper()).idle()
            }
            keyboard(isOpen = false)
            assertNotNull(page.mutableFullscreen.value)
            keyboard(isOpen = true)
            assertEquals(incognito, page.mutableFullscreen.value == null)
            host.hide("test over")
        }
    }

    @Test
    fun exitingFullscreenRestoresThePagesScrollWhenWebViewResetsItToZero() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val web = PageMediaWebView(activity)
        val page = pageWith(activity, web)
        val chrome = WebViewPageChromeClient(page)
        web.scrollTo(40, 1250)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        web.scrollTo(0, 0)
        chrome.onHideCustomView()
        assertEquals(40, web.scrollX)
        assertEquals(1250, web.scrollY)
        web.scrollTo(0, 0)
        shadowOf(Looper.getMainLooper()).idleFor(200, TimeUnit.MILLISECONDS)
        assertEquals(40, web.scrollX)
        assertEquals(1250, web.scrollY)
    }

    @Test
    fun exitingViaCallbackRestoresScrollAndTouchOrNavigationCancelsLaterRestores() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val web = PageMediaWebView(activity)
        val page = pageWith(activity, web)
        val chrome = WebViewPageChromeClient(page)
        web.scrollTo(12, 900)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        web.scrollTo(0, 0)
        page.mutableFullscreen.value!!.exit()
        assertEquals(12, web.scrollX)
        assertEquals(900, web.scrollY)
        web.scrollTo(0, 0)
        page.cancelFullscreenScrollRestore()
        shadowOf(Looper.getMainLooper()).idleFor(700, TimeUnit.MILLISECONDS)
        assertEquals(0, web.scrollY)
        web.scrollTo(0, 800)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        val stateField = WebViewPage::class.java.getDeclaredField("mutableState").apply { isAccessible = true }
        @Suppress("UNCHECKED_CAST")
        val state = stateField.get(page) as kotlinx.coroutines.flow.MutableStateFlow<PageState>
        state.value = state.value.copy(navigationGeneration = state.value.navigationGeneration + 1)
        web.scrollTo(0, 0)
        chrome.onHideCustomView()
        shadowOf(Looper.getMainLooper()).idleFor(700, TimeUnit.MILLISECONDS)
        assertEquals(0, web.scrollY)
    }

    @Test
    fun exhaustiveFullscreenScrollLifecycleNeverRestoresStaleOrCancelledOffsets() {
        val actions = listOf("enter", "hide", "exitCb", "reset0", "nav", "cancel", "tick")
        val delays = longArrayOf(0L, 150L, 350L, 600L)
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val engine = DevelopmentWebViewEngine(activity.applicationContext)
        val stateField = WebViewPage::class.java.getDeclaredField("mutableState").apply { isAccessible = true }
        val webField = WebViewPage::class.java.getDeclaredField("webView").apply { isAccessible = true }
        var tested = 0
        fun runSequence(trace: List<String>) {
            tested += 1
            val web = PageMediaWebView(activity)
            val page = WebViewPage(
                id = "tab-$tested",
                isPrivate = false,
                engine = engine,
                setup = PageSetup.fresh("https://example.com/", VisitKind.Typed),
                popup = null,
            )
            webField.set(page, web)
            val chrome = WebViewPageChromeClient(page)
            @Suppress("UNCHECKED_CAST")
            val state = stateField.get(page) as kotlinx.coroutines.flow.MutableStateFlow<PageState>
            var nextSavedY = 600
            val expectedX = 25
            var expectedY = 0
            var inFullscreen = false
            var restoreAllowed = false
            var pendingElapsed = -1L
            var savedGen = state.value.navigationGeneration
            for (action in trace) {
                when (action) {
                    "enter" -> {
                        if (!inFullscreen) {
                            nextSavedY += 150
                            web.scrollTo(expectedX, nextSavedY)
                            savedGen = state.value.navigationGeneration
                            chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
                            inFullscreen = true
                            restoreAllowed = true
                            expectedY = nextSavedY
                            pendingElapsed = -1L
                        }
                    }
                    "hide" -> {
                        chrome.onHideCustomView()
                        if (inFullscreen) {
                            inFullscreen = false
                            if (restoreAllowed && expectedY > 1) {
                                pendingElapsed = 0L
                                if (web.scrollY <= 1) {
                                    assertEquals("trace=$trace hide x", expectedX, web.scrollX)
                                    assertEquals("trace=$trace hide y", expectedY, web.scrollY)
                                }
                            }
                        }
                    }
                    "exitCb" -> {
                        val current = page.mutableFullscreen.value
                        current?.exit()
                        if (inFullscreen) {
                            inFullscreen = false
                            if (restoreAllowed && expectedY > 1) pendingElapsed = 0L
                        }
                    }
                    "reset0" -> web.scrollTo(0, 0)
                    "nav" -> {
                        state.value = state.value.copy(navigationGeneration = state.value.navigationGeneration + 1)
                        restoreAllowed = false
                        pendingElapsed = -1L
                        web.scrollTo(0, 0)
                    }
                    "cancel" -> {
                        page.cancelFullscreenScrollRestore()
                        restoreAllowed = false
                        pendingElapsed = -1L
                    }
                    "tick" -> {
                        val beforeY = web.scrollY
                        val beforeX = web.scrollX
                        val beforeElapsed = pendingElapsed
                        val afterElapsed = if (beforeElapsed >= 0L) beforeElapsed + 180L else -1L
                        shadowOf(Looper.getMainLooper()).idleFor(180, TimeUnit.MILLISECONDS)
                        val fired = beforeElapsed >= 0L && delays.any { it in (beforeElapsed + 1)..afterElapsed }
                        if (!inFullscreen && state.value.navigationGeneration == savedGen && restoreAllowed && fired && beforeY <= 1) {
                            assertEquals("trace=$trace tick restore x", expectedX, web.scrollX)
                            assertEquals("trace=$trace tick restore y", expectedY, web.scrollY)
                        } else if (!restoreAllowed || state.value.navigationGeneration != savedGen) {
                            assertEquals("trace=$trace stale restore x", beforeX, web.scrollX)
                            assertEquals("trace=$trace stale restore y", beforeY, web.scrollY)
                        }
                        if (pendingElapsed >= 0L) pendingElapsed = afterElapsed
                    }
                }
            }
            page.cancelFullscreenScrollRestore()
            shadowOf(Looper.getMainLooper()).idleFor(700, TimeUnit.MILLISECONDS)
        }
        fun explore(depth: Int, trace: List<String>) {
            if (depth == 4) {
                runSequence(trace)
                return
            }
            for (action in actions) explore(depth + 1, trace + action)
        }
        explore(0, emptyList())
        assertEquals(2401, tested)
    }
}
