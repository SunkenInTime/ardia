package com.ardia.phone

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.view.View
import android.webkit.WebChromeClient
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.ardia.browser.DevelopmentWebViewEngine
import com.ardia.browser.FullscreenScrollPlan
import com.ardia.browser.FullscreenVideo
import com.ardia.browser.PageMediaWebView
import com.ardia.browser.PageSetup
import com.ardia.browser.PageState
import com.ardia.browser.VisitKind
import com.ardia.browser.WebViewPage
import com.ardia.browser.WebViewPageChromeClient
import com.ardia.browser.floatChanged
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

    private class ClampedWebView(context: Context) : WebView(context) {
        var maxScrollY: Int = Int.MAX_VALUE
        val scrollEvents = ArrayList<Pair<Int, Int>>()

        override fun scrollTo(x: Int, y: Int) {
            val clamped = y.coerceAtMost(maxScrollY)
            scrollEvents += x to clamped
            super.scrollTo(x, clamped)
        }
    }

    private fun pageWith(
        activity: Activity,
        web: WebView,
        engine: DevelopmentWebViewEngine = DevelopmentWebViewEngine(activity.applicationContext),
        id: String = "tab-1",
    ): WebViewPage {
        val page = WebViewPage(
            id = id,
            isPrivate = false,
            engine = engine,
            setup = PageSetup.fresh("https://example.com/", VisitKind.Typed),
            popup = null,
        )
        engine.roster.register(page, id)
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
        val delays = FullscreenScrollPlan.RESTORE_DELAYS_MILLIS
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
                        val wasRestoring = !inFullscreen && pendingElapsed >= 0L
                        if (inFullscreen || wasRestoring) {
                            inFullscreen = false
                            if (restoreAllowed && expectedY > 1 && state.value.navigationGeneration == savedGen) {
                                pendingElapsed = 0L
                                if (web.scrollY <= 1) {
                                    assertEquals("trace=$trace hide x", expectedX, web.scrollX)
                                    assertEquals("trace=$trace hide y", expectedY, web.scrollY)
                                }
                            } else {
                                pendingElapsed = -1L
                            }
                        }
                    }
                    "exitCb" -> {
                        val current = page.mutableFullscreen.value
                        current?.exit()
                        if (inFullscreen) {
                            inFullscreen = false
                            if (restoreAllowed && expectedY > 1 && state.value.navigationGeneration == savedGen) {
                                pendingElapsed = 0L
                            } else {
                                pendingElapsed = -1L
                            }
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
            shadowOf(Looper.getMainLooper()).idleFor(1_100, TimeUnit.MILLISECONDS)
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

    @Test
    fun exitCallbackRunsCustomViewHiddenBeforeRestoringScrollAndDelayedHideStillRestores() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val web = ClampedWebView(activity)
        val page = pageWith(activity, web)
        val chrome = WebViewPageChromeClient(page)
        val order = ArrayList<String>()
        web.scrollTo(18, 1600)
        web.scrollEvents.clear()
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback {
            order += if (web.scrollEvents.isEmpty()) "hidden-before-restore" else "hidden-after-restore"
            web.scrollTo(0, 0)
        })
        page.mutableFullscreen.value!!.exit()
        assertEquals(listOf("hidden-before-restore"), order)
        assertEquals(18, web.scrollX)
        assertEquals(1600, web.scrollY)

        shadowOf(Looper.getMainLooper()).idleFor(500, TimeUnit.MILLISECONDS)
        web.scrollTo(0, 0)
        chrome.onHideCustomView()
        assertEquals(18, web.scrollX)
        assertEquals(1600, web.scrollY)

        shadowOf(Looper.getMainLooper()).idleFor(800, TimeUnit.MILLISECONDS)
        web.scrollTo(0, 0)
        shadowOf(Looper.getMainLooper()).idleFor(250, TimeUnit.MILLISECONDS)
        assertEquals(18, web.scrollX)
        assertEquals(1600, web.scrollY)
    }

    private fun resize(web: WebView, width: Int, height: Int) {
        web.requestLayout()
        web.measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY),
        )
        web.layout(0, 0, width, height)
    }

    @Test
    fun leavingPictureInPictureRestoresScrollAcrossDelayedLayoutResize() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val engine = DevelopmentWebViewEngine(activity.applicationContext)
        val web = PageMediaWebView(activity)
        val page = pageWith(activity, web, engine = engine, id = "pip-tab")
        val chrome = WebViewPageChromeClient(page)

        resize(web, 1080, 2340)
        web.scrollTo(24, 2200)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        engine.floatChanged("pip-tab")
        resize(web, 400, 225)
        web.scrollTo(0, 0)

        page.mutableFullscreen.value!!.exit()
        shadowOf(Looper.getMainLooper()).idleFor(1_500, TimeUnit.MILLISECONDS)
        assertEquals(0, web.scrollY)

        engine.floatChanged(null)
        assertEquals(24, web.scrollX)
        assertEquals(2200, web.scrollY)

        shadowOf(Looper.getMainLooper()).idleFor(800, TimeUnit.MILLISECONDS)
        web.scrollTo(0, 0)
        resize(web, 1080, 2340)
        assertEquals(24, web.scrollX)
        assertEquals(2200, web.scrollY)

        shadowOf(Looper.getMainLooper()).idleFor(2_600, TimeUnit.MILLISECONDS)
        web.scrollTo(0, 0)
        resize(web, 1080, 2200)
        assertEquals(0, web.scrollY)
    }

    @Test
    fun exitingFullscreenWhileHostStoppedRestoresScrollWhenHostStartsAgain() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val engine = DevelopmentWebViewEngine(activity.applicationContext)
        val web = PageMediaWebView(activity)
        val page = pageWith(activity, web, engine = engine, id = "bg-pip-tab")
        val chrome = WebViewPageChromeClient(page)

        web.scrollTo(10, 2500)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        engine.floatChanged("bg-pip-tab")
        engine.hostStopped()
        web.scrollTo(0, 0)
        chrome.onHideCustomView()

        shadowOf(Looper.getMainLooper()).idleFor(5_000, TimeUnit.MILLISECONDS)
        assertEquals(0, web.scrollY)

        engine.hostStarted()
        assertEquals(10, web.scrollX)
        assertEquals(2500, web.scrollY)
    }

    @Test
    fun clampedScrollDuringResizeCompletesWhenLayoutExpandsAndRapidReenterKeepsSavedScroll() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val engine = DevelopmentWebViewEngine(activity.applicationContext)
        val web = ClampedWebView(activity)
        val page = pageWith(activity, web, engine = engine, id = "clamp-tab")
        val chrome = WebViewPageChromeClient(page)

        resize(web, 1080, 2340)
        web.scrollTo(15, 1900)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        web.maxScrollY = 300
        web.scrollTo(0, 0)
        chrome.onHideCustomView()
        assertEquals(300, web.scrollY)

        web.maxScrollY = 4000
        resize(web, 1080, 2280)
        assertEquals(15, web.scrollX)
        assertEquals(1900, web.scrollY)

        web.scrollTo(0, 0)
        chrome.onShowCustomView(Seen(activity), WebChromeClient.CustomViewCallback { })
        chrome.onHideCustomView()
        assertEquals(15, web.scrollX)
        assertEquals(1900, web.scrollY)
    }
}
