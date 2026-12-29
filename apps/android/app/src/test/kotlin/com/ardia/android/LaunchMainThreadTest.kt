package com.ardia.android

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.Looper
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewOutcomeReceiver
import androidx.webkit.WebViewStartUpConfig
import androidx.webkit.WebViewStartUpResult
import androidx.webkit.WebViewStartupException
import com.ardia.android.browse.AirTrafficStore
import com.ardia.android.browse.Browser
import com.ardia.android.browse.LibrarySection
import com.ardia.android.browse.SitePermissions
import com.ardia.android.filtering.AndroidBlocking
import com.ardia.android.telemetry.PreferencesTelemetryStore
import com.ardia.android.testing.MainThreadWatch
import com.ardia.android.testing.WatchedContext
import com.ardia.browser.SitePermission
import com.ardia.mobile.SettingKey
import com.ardia.phone.SitePermissionStore
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class LaunchMainThreadTest {
    @Implements(WebViewCompat::class)
    class WarmUpRequests {
        companion object {
            var attempts = 0
            var rejectFirst = false
            lateinit var receiver: WebViewOutcomeReceiver<WebViewStartUpResult, WebViewStartupException>

            fun reset(reject: Boolean) {
                attempts = 0
                rejectFirst = reject
            }

            @JvmStatic
            @Implementation
            fun startUpWebView(
                context: Context,
                config: WebViewStartUpConfig,
                callback: WebViewOutcomeReceiver<WebViewStartUpResult, WebViewStartupException>,
            ) {
                attempts++
                if (rejectFirst && attempts == 1) error("First request rejected")
                receiver = callback
            }
        }
    }

    @Test
    @Config(shadows = [WarmUpRequests::class])
    fun startupDoesNotRepeatAnAcceptedWebViewWarmUp() {
        WarmUpRequests.reset(reject = false)
        app.onCreate()
        assertEquals(1, WarmUpRequests.attempts)
        val engine = launched().engine
        assertEquals(1, WarmUpRequests.attempts)
        WarmUpRequests.receiver.onError(WebViewStartupException("Provider failed"))
        engine.warmUp()
        engine.warmUp()
        assertEquals(2, WarmUpRequests.attempts)
    }

    @Test
    @Config(shadows = [WarmUpRequests::class])
    fun engineRetriesARejectedEarlyWebViewWarmUp() {
        WarmUpRequests.reset(reject = true)
        app.onCreate()
        assertEquals(1, WarmUpRequests.attempts)
        launched()
        assertEquals(2, WarmUpRequests.attempts)
    }

    private val host = RuntimeEnvironment.getApplication()
    private val context = WatchedContext(host.baseContext, Thread.currentThread())
    private val app = ArdiaRustApp().also {
        context.app = it
        ReflectionHelpers.callInstanceMethod<Any>(it, "attach", ClassParameter.from(Context::class.java, context))
    }

    @After
    fun stop() {
        context.release()
        app.scope.cancel()
    }

    private fun runMainWhile(isWaiting: () -> Boolean) {
        while (isWaiting()) {
            shadowOf(Looper.getMainLooper()).idle()
            Thread.sleep(2)
        }
    }

    private fun launched(): Browser {
        runMainWhile { app.launch.value is Launch.Opening }
        return (app.launch.value as? Launch.Ready ?: throw AssertionError("${app.launch.value}")).browser
    }

    @Test
    fun theLaunchTouchesNoFilesOnTheMainThread() {
        val waitedFor = mutableSetOf<String>()
        val found = MainThreadWatch.during(listOf(host.dataDir)) { watch ->
            CoroutineScope(Dispatchers.Unconfined).launch {
                app.launch.first { it !is Launch.Opening }
                watch.end()
                waitedFor += context.waitedForOnMain
            }
            app.onCreate()
            launched()
        }
        found.forEach { println("FOUND $it") }
        assertEquals("the main thread waits for these settings files", emptySet<String>(), waitedFor)
        assertEquals(emptySet<String>(), found)
        assertTrue("${context.readAway}", PreferencesTelemetryStore.FILE in context.readAway)
    }

    private fun waitsFor(file: String, reader: Class<*>? = null): Browser {
        context.held = file
        context.heldFor = reader
        app.onCreate()
        runMainWhile { !context.isHolding && app.launch.value is Launch.Opening }
        assertTrue("$file isn't read on a worker", context.isHolding)
        repeat(250) { turn ->
            shadowOf(Looper.getMainLooper()).idle()
            Thread.sleep(2)
            assertEquals("turn $turn", Launch.Opening, app.launch.value)
        }
        context.release()
        val browser = launched()
        assertTrue("the main thread waited for $file", file !in context.waitedForOnMain)
        return browser
    }

    @Test
    fun noPageCanOpenBeforeSitePermissionsAreKnown() {
        SitePermissionStore(host.getSharedPreferences(SitePermissions.PREFERENCES, Context.MODE_PRIVATE)).remember("https://example.com", "example.com", SitePermission.Camera)
        assertEquals(listOf("example.com"), waitsFor(SitePermissions.PREFERENCES).sitePermissions.grants.value.map { it.host })
    }

    @Test
    fun noPageCanOpenBeforeBlockingIsKnown() {
        val stored = host.getSharedPreferences("ardia-blocking", Context.MODE_PRIVATE)
        stored.edit().putString("filters.custom", """[{"id":"mine","url":"https://example.com/list.txt","title":"Mine"}]""").commit()
        assertEquals(1, waitsFor("ardia-blocking", AndroidBlocking::class.java).blocking.lists.state.value.customListCount)
    }

    @Test
    fun damagedFilesNeverStopTheLaunch() {
        File(host.cacheDir, "Blocking/Filters").apply { mkdirs() }.resolve("filters.json").writeText("{ not json")
        File(host.dataDir, "shared_prefs").apply { mkdirs() }.resolve("${AirTrafficStore.PREFERENCES}.xml").writeText("not xml")
        context.unreadable = PreferencesTelemetryStore.FILE
        app.onCreate()
        val browser = launched()
        assertEquals(null, browser.blocking.lists.state.value.lastUpdated)
        assertTrue(browser.airTraffic.rules.value.isEmpty())
        assertTrue(browser.blocking.lists.state.value.lists.isNotEmpty())
    }

    @Test
    fun launchSearchLeavesWhateverIsAlreadyOpenAlone() {
        app.onCreate()
        val browser = launched()
        browser.store.setFlag(SettingKey.FINISHED_ONBOARDING, true)
        browser.store.setFlag(SettingKey.AUTO_OPEN_KEYBOARD, true)
        fun opensSearch(): Boolean {
            app.launchSearchDecided = false
            return runBlocking { app.opensSearchOnLaunch(browser, MutableStateFlow(true)) }
        }
        assertTrue("nothing open", opensSearch())
        val openers = mapOf<String, () -> Unit>(
            "Settings" to browser::openSettings,
            "Library" to { browser.openLibrary(LibrarySection.entries.first()) },
            "Archive" to browser::openArchive,
            "the page menu" to browser::openPageMenu,
            "Find" to browser::startFind,
            "search" to browser::newTab,
        )
        for ((name, open) in openers) {
            open()
            assertFalse(name, opensSearch())
            assertTrue(name, browser.back())
            assertTrue("after closing $name", opensSearch())
        }
        browser.startShowsOwnScreen = true
        assertFalse("a Start page screen", opensSearch())
        browser.startShowsOwnScreen = false
        fun opensSearchAfter(change: (drawn: MutableStateFlow<Boolean>) -> Unit): Boolean {
            app.launchSearchDecided = false
            val drawn = MutableStateFlow(false)
            val opens = CoroutineScope(Dispatchers.Unconfined).async { app.opensSearchOnLaunch(browser, drawn) }
            assertFalse("decided before drawing", opens.isCompleted || app.launchSearchDecided)
            change(drawn)
            assertTrue("still waiting", opens.isCompleted)
            return runBlocking { opens.await() }
        }
        assertTrue("drawn with nothing open", opensSearchAfter { it.value = true })
        assertFalse("a Start page screen restored before drawing", opensSearchAfter { browser.startShowsOwnScreen = true; it.value = true })
        browser.startShowsOwnScreen = false
        assertFalse("a link before drawing", opensSearchAfter { app.pendingIntent.value = Intent(Intent.ACTION_VIEW) })
    }

    @Test
    fun theWatchSeesReadsWritesAndPreferences() {
        val handedOver = host.getSharedPreferences("handed-over", Context.MODE_PRIVATE).also { it.all }
        val found = MainThreadWatch.during(listOf(host.dataDir)) {
            File(host.filesDir, "a").writeText("a")
            File(host.filesDir, "a").readText()
            host.getSharedPreferences("probe", Context.MODE_PRIVATE).edit().putString("k", "v").commit()
            handedOver.edit().putString("k", "v").apply()
            val worker = Thread { File(host.filesDir, "from-a-worker").writeText("b") }
            worker.start()
            worker.join()
        }
        assertTrue(found.any { it.endsWith("writes files/a") })
        assertTrue(found.any { it.endsWith("reads files/a") })
        assertTrue(found.any { "shared_prefs/probe.xml" in it })
        assertTrue(found.none { "from-a-worker" in it || "handed-over" in it })
    }
}
