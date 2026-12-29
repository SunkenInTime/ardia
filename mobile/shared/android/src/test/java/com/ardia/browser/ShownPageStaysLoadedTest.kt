package com.ardia.browser

import android.content.Context
import android.os.Bundle
import android.os.Looper
import android.webkit.WebBackForwardList
import android.webkit.WebView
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

@Suppress("UNCHECKED_CAST")
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], shadows = [ShadowWebViewFeature::class])
class ShownPageStaysLoadedTest {
    private val engine = DevelopmentWebViewEngine(RuntimeEnvironment.getApplication(), liveLimit = 3)

    private class SavingWebView(context: Context, private val made: MutableList<SavingWebView>) : WebView(context) {
        val restored = mutableListOf<String?>()
        val opened = mutableListOf<String>()

        init {
            made += this
        }

        override fun loadUrl(url: String) {
            opened += url
        }

        override fun saveState(outState: Bundle): WebBackForwardList? {
            outState.putString("history", "made by view ${made.indexOf(this)}")
            return null
        }

        override fun restoreState(inState: Bundle): WebBackForwardList? {
            restored += inState.getString("history")
            return super.restoreState(inState)
        }
    }

    private val made = mutableMapOf<String, MutableList<SavingWebView>>()

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    private fun setup(id: String) = PageSetup.fresh("https://$id.example/", VisitKind.Typed)

    private fun open(id: String, inBackground: Boolean = false): WebViewPage {
        val page = WebViewPage(id, false, engine, setup(id), null)
        page.webViewFactory = { SavingWebView(it, made.getOrPut(id) { mutableListOf() }) }
        engine.roster.register(page, id)
        engine.open(id, setup(id), primed = inBackground)
        if (!inBackground) engine.show(id)
        idle()
        return page
    }

    @Test
    fun anUnloadedBackgroundTabAsksForItsAddressAgainWithoutBeingShown() {
        engine.enterFront()
        open("shown")
        val waiting = open("waiting", inBackground = true)
        engine.discardBackgroundPages()
        idle()
        assertFalse(waiting.isLive)
        assertTrue(engine.loadBehind("waiting", "https://waiting.example/"))
        idle()
        assertTrue(waiting.isLive)
        assertEquals("shown", engine.roster.mostRecent)
        assertEquals(listOf("https://waiting.example/"), made.getValue("waiting").last().opened)
        assertFalse(engine.loadBehind("closed", "https://closed.example/"))
    }

    @Test
    fun goingBackToAnUnloadedTabLoadsItAgain() {
        engine.enterFront()
        val first = open("first")
        for (id in listOf("second", "third", "fourth")) open(id)
        assertFalse(first.isLive)
        engine.show("first")
        idle()
        assertTrue(first.isLive)
        assertEquals("first", engine.roster.mostRecent)
        val (before, after) = made.getValue("first")
        assertEquals(listOf("https://first.example/"), before.opened)
        assertEquals(listOf<String?>("made by view 0"), after.restored)
    }

    @Test
    fun showingALoadedPageAgainNeverStartsASecondOne() {
        engine.enterFront()
        val page = open("call")
        engine.show(null)
        engine.show("call")
        engine.leaveFront()
        engine.enterFront()
        idle()
        assertTrue(page.isLive)
        val only = made.getValue("call").single()
        assertEquals(listOf("https://call.example/"), only.opened)
        assertEquals(emptyList<String?>(), only.restored)
    }

    @Test
    fun anUnloadedPageWaitsUntilArdiaIsInFront() {
        engine.enterFront()
        val first = open("first")
        for (id in listOf("second", "third", "fourth")) open(id)
        engine.leaveFront()
        engine.show("first")
        assertFalse(first.isLive)
        engine.enterFront()
        assertTrue(first.isLive)
    }

    @Test
    fun theTabOnScreenStaysLoadedWhenOthersOpenBehindItAndMemoryRunsLow() {
        engine.enterFront()
        val old = open("old")
        open("newer")
        engine.show("old")
        for (index in 1..5) open("behind$index", inBackground = true)
        assertTrue(old.isLive)
        engine.discardBackgroundPages()
        assertTrue(old.isLive)
        assertEquals(listOf("old"), engine.livePageIds)
    }

    @Test
    fun thePageBehindAPeekStaysLoaded() {
        engine.enterFront()
        val source = open("source")
        engine.shownPage.visible = { setOf("source") }
        val peek = open("peek")
        for (index in 1..5) open("behind$index", inBackground = true)
        engine.discardBackgroundPages()
        assertTrue(source.isLive && peek.isLive)
    }

    @Test
    fun aBackgroundCallStaysLoadedUntilItsDocumentEnds() {
        engine.enterFront()
        val call = open("call")
        engine.inUse.captureGranted("call")
        for (id in listOf("second", "third", "fourth", "fifth")) open(id)
        engine.discardBackgroundPages()
        assertTrue(call.isLive)
        engine.inUse.captureEnded("call")
        engine.discardBackgroundPages()
        assertFalse(call.isLive)
    }

    @Test
    fun aBackgroundPageMakingSoundStaysLoadedHoweverShortTheSoundIs() {
        engine.enterFront()
        val rain = open("rain")
        val sound = WebViewPage::class.java.getDeclaredField("sound").apply { isAccessible = true }.get(rain) as PageSound<Any>
        val frame = Any()
        sound.heard(PageSound.PREFIX + "1", frame)
        for (id in listOf("second", "third", "fourth", "fifth")) open(id)
        engine.discardBackgroundPages()
        assertTrue(rain.isLive)
        sound.forget(frame)
        engine.discardBackgroundPages()
        assertFalse(rain.isLive)
    }

    @Test
    fun anOpenPeekStaysLoadedWhenItsSourceIsSelectedAgain() {
        engine.enterFront()
        val source = open("source")
        val peek = open("peek")
        engine.shownPage.visible = { setOf("source", "peek") }
        engine.show("source")
        assertEquals("source", engine.roster.mostRecent)
        for (index in 1..5) open("behind$index", inBackground = true)
        assertTrue(source.isLive && peek.isLive)
        engine.discardBackgroundPages()
        assertTrue(source.isLive && peek.isLive)
        engine.shownPage.visible = { setOf("source") }
        engine.discardBackgroundPages()
        assertFalse(peek.isLive)
        assertTrue(source.isLive)
    }

    @Test
    fun aPeekThatBecomesATabKeepsItsLoadedPage() {
        engine.enterFront()
        val source = open("source")
        val peek = open("peek")
        val view = peek.view.value
        engine.inUse.captureGranted("peek")
        assertTrue(engine.adopt("peek", "tab") === peek)
        engine.close("peek")
        engine.show("tab")
        idle()
        assertEquals("tab", peek.id)
        assertEquals("tab", peek.media.pageId)
        assertEquals("tab", engine.roster.mostRecent)
        assertTrue(engine.existing("tab") === peek && engine.existing("peek") == null)
        assertTrue(peek.isLive && source.isLive && peek.view.value === view)
        assertEquals(setOf("tab"), engine.inUse.ids)
        val only = made.getValue("peek").single()
        assertEquals(listOf("https://peek.example/"), only.opened)
        assertEquals(emptyList<String?>(), only.restored)
        peek.media.ended()
        assertEquals(emptySet<String>(), engine.inUse.ids)
        engine.close("tab")
        assertFalse(peek.isLive)
    }

    @Test
    fun anUnloadedPeekOrATakenTabIsNeverAdopted() {
        engine.enterFront()
        val peek = open("peek")
        val taken = open("taken")
        assertNull(engine.adopt("peek", "taken"))
        assertTrue(engine.existing("peek") === peek && engine.existing("taken") === taken)
        engine.discardBackgroundPages()
        assertFalse(peek.isLive)
        assertNull(engine.adopt("peek", "tab"))
        assertNull(engine.adopt("missing", "tab"))
        assertTrue(engine.existing("peek") === peek && engine.existing("tab") == null)
        assertEquals("peek", peek.id)
    }
}
