package com.ardia.android.browse

import android.app.Application
import android.content.Context
import android.os.Looper
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.RoboCookieManager
import android.webkit.ValueCallback
import android.webkit.WebStorage
import androidx.webkit.WebStorageCompat
import androidx.webkit.WebViewFeature
import com.ardia.android.ArdiaRustApp
import com.ardia.android.Launch
import com.ardia.android.telemetry.Cancellable
import com.ardia.android.telemetry.Counted
import com.ardia.android.telemetry.DailyCounts
import com.ardia.android.telemetry.DeviceFacts
import com.ardia.android.telemetry.Environment
import com.ardia.android.telemetry.NativeTelemetry
import com.ardia.android.telemetry.Poster
import com.ardia.android.telemetry.TelemetryGate
import com.ardia.android.telemetry.TelemetryScheduler
import com.ardia.android.telemetry.TelemetryStore
import com.ardia.mobile.OpenRequest
import com.ardia.mobile.SettingKey
import com.ardia.mobile.TabAction
import com.ardia.mobile.TabOrigin
import com.ardia.mobile.Transition
import com.ardia.mobile.VisitInput
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.util.ReflectionHelpers
import org.robolectric.util.ReflectionHelpers.ClassParameter

internal class HeldCookies : RoboCookieManager() {
    var holds = false
    var held: (() -> Unit)? = null

    override fun removeAllCookies(callback: ValueCallback<Boolean>?) {
        if (holds) held = { super.removeAllCookies(callback) } else super.removeAllCookies(callback)
    }
}

@Implements(CookieManager::class)
class ShadowHeldCookies {
    companion object {
        internal var cookies = HeldCookies()

        @JvmStatic
        @Implementation
        fun getInstance(): CookieManager = cookies
    }
}

@Implements(WebViewFeature::class)
class ShadowDeletion {
    companion object {
        var confirms = true

        @JvmStatic
        @Implementation
        fun isFeatureSupported(feature: String): Boolean = confirms && feature == WebViewFeature.DELETE_BROWSING_DATA
    }
}

@Implements(WebStorageCompat::class)
class ShadowSiteData {
    companion object {
        var deletions = 0

        @JvmStatic
        @Implementation
        fun deleteBrowsingData(storage: WebStorage, done: Runnable) {
            deletions += 1
            done.run()
        }
    }
}

@Implements(GeolocationPermissions::class)
class ShadowLocationGrants {
    companion object {
        @JvmStatic
        @Implementation
        fun getInstance(): GeolocationPermissions = ReflectionHelpers.callConstructor(GeolocationPermissions::class.java)
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(
    sdk = [34],
    application = Application::class,
    shadows = [ShadowHeldCookies::class, ShadowDeletion::class, ShadowSiteData::class, ShadowLocationGrants::class],
    instrumentedPackages = ["androidx.webkit"],
)
class ExitClearReturnTest {
    private class Kept : TelemetryStore {
        val values = HashMap<String, String>()

        override fun read(key: String): String? = values[key]

        override fun write(key: String, value: String?) {
            if (value == null) values.remove(key) else values[key] = value
        }
    }

    private val counts = Kept()
    private val app = ArdiaRustApp().also {
        ReflectionHelpers.callInstanceMethod<Any>(it, "attach", ClassParameter.from(Context::class.java, RuntimeEnvironment.getApplication().baseContext))
    }
    private lateinit var browser: Browser

    @Before
    fun browse() {
        ShadowHeldCookies.cookies = HeldCookies()
        ShadowDeletion.confirms = true
        val gate = TelemetryGate(
            store = counts,
            poster = Poster { error("nothing is sent") },
            scheduler = object : TelemetryScheduler {
                override fun schedule(delayMs: Long, run: () -> Unit) = Cancellable {}

                override fun execute(run: () -> Unit) = Unit
            },
            canPost = { false },
            newId = { "3f1f6c1e-8a53-4c7f-9d0a-5b1a2f6e7c11" },
            device = { DeviceFacts("1.0.0", "14", Environment.Test) },
            now = System::currentTimeMillis,
        )
        gate.load(true)
        ReflectionHelpers.setStaticField(NativeTelemetry::class.java, "gate", gate)
        app.onCreate()
        runMainWhile { app.launch.value is Launch.Opening }
        browser = (app.launch.value as Launch.Ready).browser
        browser.setClearsDataOnExit(true)
        browser.becameActive()
        runBlocking {
            browser.store.history.recordVisit(VisitInput("https://example.com/", "Example", Transition.TYPED, null, System.currentTimeMillis(), false))
        }
        CookieManager.getInstance().setCookie("https://example.com/", "kept=1")
        ShadowSiteData.deletions = 0
        assertEquals(1, visits())
    }

    @After
    fun stop() {
        app.scope.cancel()
        ReflectionHelpers.setStaticField(NativeTelemetry::class.java, "gate", null)
    }

    private fun runMainWhile(isWaiting: () -> Boolean) {
        val deadline = System.nanoTime() + 30_000_000_000L
        while (isWaiting()) {
            assertTrue("timed out", System.nanoTime() < deadline)
            shadowOf(Looper.getMainLooper()).idle()
            Thread.sleep(2)
        }
    }

    private fun leave(): Job = app.scope.launch(start = CoroutineStart.UNDISPATCHED) { browser.clearOnLeaving() }

    private fun leaveAndComeBackBeforeAnythingIsDeleted(): Job {
        browser.showDeck()
        val back = app.scope.launch(Dispatchers.Unconfined) {
            browser.surface.first { it == Surface.Start }
            browser.becameActive()
        }
        assertTrue(back.isActive)
        val leaving = leave()
        assertTrue(back.isCompleted)
        return leaving
    }

    private fun finish(leaving: Job) = runMainWhile { leaving.isActive }

    private fun visits() = runBlocking { browser.store.history.page(null, "", 10u, null).size }

    private fun cookie() = CookieManager.getInstance().getCookie("https://example.com/")

    private fun uncleared() = browser.store.flag(SettingKey.CLEAR_DATA_ON_EXIT_PENDING)

    private fun counted() = DailyCounts.parse(counts.read(TelemetryStore.DAILY))?.counts?.get(Counted.DataClearedOnLeaving)

    @Test
    fun comingBackWhileTheExitClearRunsKeepsHistoryAndSiteData() {
        finish(leaveAndComeBackBeforeAnythingIsDeleted())
        assertEquals("history", 1, visits())
        assertNotNull("cookies", cookie())
        assertEquals("site data deletions", 0, ShadowSiteData.deletions)
        assertTrue(uncleared())
        assertNull(counted())
    }

    @Test
    fun comingBackWhileCookiesAreRemovedKeepsSiteStorage() {
        ShadowHeldCookies.cookies.holds = true
        val leaving = leave()
        runMainWhile { ShadowHeldCookies.cookies.held == null }
        browser.becameActive()
        ShadowHeldCookies.cookies.held!!.invoke()
        finish(leaving)
        assertEquals("site data deletions", 0, ShadowSiteData.deletions)
        assertTrue(uncleared())
    }

    @Test
    fun theNextExitFinishesAClearThatAReturnStopped() {
        finish(leaveAndComeBackBeforeAnythingIsDeleted())
        finish(leave())
        assertEquals(0, visits())
        assertNull(cookie())
        assertEquals(1, ShadowSiteData.deletions)
        assertEquals(false, uncleared())
        assertEquals(1L, counted())
    }

    @Test
    fun anExitClearTheWebViewCannotConfirmIsNotCounted() {
        ShadowDeletion.confirms = false
        finish(leave())
        assertEquals("history", 0, visits())
        assertNull("counted", counted())
    }

    @Test
    fun aTabArchivedWhileItsPageLoadsIsNotOpened() {
        val request = OpenRequest(url = "https://archived.example/", title = null, origin = TabOrigin.TYPED, isPrivate = false, after = null, selecting = true, spaceId = null, received = null, pinnedKey = null)
        val id = browser.store.apply(TabAction.Open(request))!!.opened!!.id
        browser.showTab(id)
        browser.store.apply(TabAction.Archive(listOf(id), false))
        runMainWhile { browser.surface.value != Surface.Deck }
        assertNull(browser.pageOf(id))
    }

    @Test
    fun aTabArchivedRightAfterItOpensLeavesNoPage() {
        val id = browser.openTab("https://archived.example/", TabOrigin.TYPED, isPrivate = false, select = false)!!
        val kept = browser.openTab("https://kept.example/", TabOrigin.TYPED, isPrivate = false, select = false)!!
        assertNotNull(browser.pageOf(id))
        browser.store.apply(TabAction.Archive(listOf(id), false))
        runMainWhile { browser.pageOf(id) != null }
        assertNotNull(browser.pageOf(kept))
    }
}
