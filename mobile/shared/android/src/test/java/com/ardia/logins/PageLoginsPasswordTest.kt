package com.ardia.logins

import android.app.Activity
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.FrameLayout
import androidx.webkit.JavaScriptExecutionException
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewOutcomeReceiver
import com.ardia.phone.PendingCounts
import com.ardia.sync.LoginSyncLink
import com.ardia.sync.SyncController
import com.ardia.sync.SyncedLoginOwner
import java.io.File
import java.security.KeyPairGenerator
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import javax.crypto.Cipher
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import org.robolectric.shadows.ShadowToast

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PageLoginsPasswordTest {
    private val origin = "https://shop.example"
    private val username = "ada@shop.example"
    private val password = "correct horse"

    private val activity: Activity by lazy { Robolectric.buildActivity(Activity::class.java).setup().get() }

    private class Page : JavaScriptReplyProxy() {
        val messages = ArrayList<String>()

        override fun postMessage(message: String) {
            messages.add(message)
        }

        override fun postMessage(message: ByteArray) {}

        override fun executeJavaScript(javaScript: String, receiver: WebViewOutcomeReceiver<String, JavaScriptExecutionException>?) {}
    }

    private class Prompt : LoginAuthenticator {
        var calls = 0
        var approve: () -> Unit = {}

        override fun authenticate(activity: Activity, site: String, cipher: Cipher, cancellation: CancellationSignal, succeeded: (Cipher?) -> Unit, failed: (cancelled: Boolean) -> Unit) {
            calls += 1
            approve = { succeeded(cipher) }
        }
    }

    private class Picker : LoginChooser {
        var pick: (LoginEntry) -> Unit = {}
        var dismiss: () -> Unit = {}
        var shown: List<LoginEntry> = emptyList()

        override fun show(activity: Activity, site: String, entries: List<LoginEntry>, onPick: (LoginEntry) -> Unit, onDismiss: () -> Unit): () -> Unit {
            shown = entries
            pick = onPick
            dismiss = onDismiss
            return { onDismiss() }
        }
    }

    private inner class Fill(vararg usernames: String = arrayOf(username), val rig: Rig = Rig(), threads: ((() -> Unit) -> Unit)? = null, isPrivate: Boolean = false) {
        val page = Page()
        val prompt = Prompt()
        val picker = Picker()
        val work = ArrayList<() -> Unit>()
        val view = View(activity)
        var url = "$origin/login"
        val said = CopyOnWriteArrayList<String>()
        val logins = PageLogins(activity, isPrivate, { url }, { rig.store }, clock = { 0L }, authenticator = prompt, chooser = picker, worker = threads ?: { work += it }, lab = { said += it })

        init {
            rig.view(owner("p1", *usernames.map { rig.replica.login(origin, it, password) }.toTypedArray()), session = rig.connect())
            activity.setContentView(FrameLayout(activity).apply { addView(view) })
            logins.shown = true
            val report = "loginField:{\"t\":\"0123456789abcdef0123456789abcdef\",\"f\":\"fedcba9876543210fedcba9876543210\",\"p\":true}"
            assertTrue(logins.heard(report, origin, true, page, view))
            assertEquals(usernames.size, logins.offer.value?.count)
            tap()
            assertEquals(1, prompt.calls)
        }

        fun tap() = logins.fill(activity, view)

        fun approve() = prompt.approve()

        fun open() {
            work.toList().also { work.clear() }.forEach { it() }
        }

        fun filledOnce(name: String = username) {
            assertEquals(1, page.messages.size)
            val sent = JSONObject(page.messages.single().removePrefix(LoginFields.FILL))
            assertEquals(name, sent.getString("u"))
            assertEquals(password, sent.getString("p"))
            assertNull(logins.offer.value)
            assertFalse(logins.holdsAuthorizedKey)
        }
    }

    private fun mainRuns() = shadowOf(Looper.getMainLooper()).idle()

    private inner class Sync : LoginSyncLink {
        private val asked = AtomicInteger()
        private val owners = object : AbstractList<SyncedLoginOwner>() {
            override val size get() = 0.also { asked.incrementAndGet() }

            override fun get(index: Int): SyncedLoginOwner = throw IndexOutOfBoundsException()
        }
        private val controller = SyncController.connected(activity, "s1", this).also { it.viewed(owners, false, emptyList(), true) }

        override fun keys() = null

        override fun tabProfile(tabId: String) = null

        override suspend fun saveLogin(owner: String, origin: String, username: String, sealed: String, profileSyncId: String) = false

        override suspend fun cycle() {}

        fun refreshes(): Boolean {
            val caughtUp = CountDownLatch(1)
            controller.prepareLogin(origin, username, CharArray(0), { null }) { caughtUp.countDown() }
            assertTrue(caughtUp.await(20, TimeUnit.SECONDS))
            return asked.getAndSet(0) > 0
        }
    }

    @After
    fun cleanUp() {
        SyncController.active?.let { SyncController.suspended(it) }
        PageLogins.foreground = true
        Rig.removeAll()
    }

    @Test
    fun theAppKeepsGoingWhileTheStoreIsHeldAndTheFillFollows() {
        var opener: Thread? = null
        val fill = Fill(threads = { work -> opener = Thread(work).also { it.start() } })
        holdingTheStore(fill.rig) { letGo ->
            fill.approve()
            assertTrue(fill.rig.store.lockHeld)
            assertTrue(fill.logins.holdsAuthorizedKey)
            mainRuns()
            assertEquals(emptyList<String>(), fill.page.messages)
            letGo()
            opener!!.join()
        }
        assertEquals(emptyList<String>(), fill.page.messages)
        mainRuns()
        fill.filledOnce()
    }

    @Test
    fun anOpenedPasswordReachesThePageWhileTheStoreIsHeld() {
        val fill = Fill()
        fill.approve()
        fill.open()
        holdingTheStore(fill.rig) {
            mainRuns()
            assertTrue(fill.rig.store.lockHeld)
            fill.filledOnce()
        }
    }

    @Test
    fun aPageThatChangedWhileThePasswordOpenedGetsNothing() {
        data class Change(val name: String, val act: (Fill) -> Unit)
        val changes = listOf(
            Change("navigated") { it.logins.navigated() },
            Change("a navigation began") { it.logins.navigationEvent(true) },
            Change("another tab") { it.logins.shown = false },
            Change("the tab closed") { it.logins.forget() },
            Change("the app left the screen") { PageLogins.foreground = false },
            Change("the page is hidden") { it.view.visibility = View.INVISIBLE },
            Change("another site's address") { it.url = "https://other.example/login" },
            Change("revoked") { it.rig.store.revoke() },
            Change("switched off") { it.rig.conditions.on = false },
        )
        for ((name, change) in changes) {
            for (opensFirst in listOf(true, false)) {
                val fill = Fill()
                fill.approve()
                val opening = fill.logins.opening!!
                var login: OpenedLogin? = null
                if (opensFirst) {
                    fill.open()
                    login = opening.login()
                    assertNotNull(name, login)
                }
                change(fill)
                if (!opensFirst) fill.open()
                PageLogins.foreground = true
                mainRuns()
                assertEquals(name, emptyList<String>(), fill.page.messages)
                assertFalse(name, fill.logins.holdsAuthorizedKey)
                assertNull(name, opening.login())
                assertNull(name, opening.takeKey())
                assertNull(name, login?.take())
            }
        }
    }

    @Test
    fun aFillGivenUpBeforeItsTurnNeverTouchesTheStore() {
        val fill = Fill()
        fill.approve()
        var reads = 0
        fill.rig.files.beforeRead = { reads += 1 }
        fill.logins.navigated()
        fill.open()
        mainRuns()
        assertEquals(0, reads)
        assertEquals(1, fill.rig.store.count)
    }

    @Test
    fun aSecondTapPickOrDismissalNeitherStopsNorRepeatsTheFill() {
        val fill = Fill("ada", "bob")
        fill.approve()
        fill.picker.pick(fill.picker.shown[1])
        fill.tap()
        fill.picker.pick(fill.picker.shown[0])
        fill.picker.dismiss()
        assertEquals(1, fill.work.size)
        fill.open()
        fill.tap()
        mainRuns()
        fill.tap()
        mainRuns()
        assertEquals(1, fill.prompt.calls)
        fill.filledOnce("bob")
    }

    @Test
    fun aBrokenStoreIsSaidOnThePageThatAskedAndNowhereElse() {
        for (leaves in listOf(false, true)) {
            val before = ShadowToast.shownToastCount()
            val fill = Fill()
            fill.rig.onActivation = { activation -> Handler(Looper.getMainLooper()).post { PageLogins.activationChanged(activation) } }
            File(fill.rig.directory, LoginFiles.KEY).delete()
            fill.approve()
            fill.open()
            assertEquals(before, ShadowToast.shownToastCount())
            if (leaves) fill.logins.navigated()
            mainRuns()
            assertEquals(if (leaves) before else before + 1, ShadowToast.shownToastCount())
            assertEquals(emptyList<String>(), fill.page.messages)
            assertEquals(1, fill.rig.rebuilds)
            assertNull(fill.logins.offer.value)
            assertFalse(fill.logins.holdsAuthorizedKey)
        }
    }

    @Test
    fun aStoreThatThrowsEndsTheFillSaysItOnceAndTheNextFillWorks() {
        for (leaves in listOf(false, true)) {
            val before = ShadowToast.shownToastCount()
            val fill = Fill()
            val activation = fill.rig.store.activation
            fill.rig.files.beforeRead = { error("reading failed") }
            fill.approve()
            val opening = fill.logins.opening!!
            fill.open()
            if (leaves) fill.logins.navigated()
            mainRuns()
            assertEquals(if (leaves) before else before + 1, ShadowToast.shownToastCount())
            assertEquals(emptyList<String>(), fill.page.messages)
            assertNull(fill.logins.opening)
            assertFalse(fill.logins.holdsAuthorizedKey)
            assertNull(opening.takeKey())
            assertEquals(listOf(PendingCounts.PASSWORDS_OPEN_FAILED), fill.rig.counted.map { it.first })
            assertEquals(listOf(true), fill.rig.rebuildCounts)
            assertEquals(activation, fill.rig.store.activation)
            if (leaves) continue
            fill.rig.files.beforeRead = {}
            fill.tap()
            assertEquals(2, fill.prompt.calls)
            fill.approve()
            fill.open()
            mainRuns()
            fill.filledOnce()
            assertEquals(before + 1, ShadowToast.shownToastCount())
        }
    }

    @Test
    fun aStoreThatThrowsInAPrivateTabCountsNothing() {
        val fill = Fill(isPrivate = true)
        fill.rig.files.beforeRead = { error("reading failed") }
        fill.approve()
        fill.open()
        mainRuns()
        assertEquals(emptyList<Pair<String, Int>>(), fill.rig.counted)
        assertEquals(listOf(false), fill.rig.rebuildCounts)
    }

    @Test
    fun aStoreThatIsBrokenAndThenThrowsIsSaidOnceAndTheLoginsAreFetchedAgain() {
        val sync = Sync()
        assertTrue(sync.refreshes())
        assertFalse(sync.refreshes())
        val before = ShadowToast.shownToastCount()
        val fill = Fill()
        fill.rig.onActivation = { error("nobody listens") }
        File(fill.rig.directory, LoginFiles.KEY).delete()
        fill.approve()
        fill.open()
        mainRuns()
        assertEquals(before + 1, ShadowToast.shownToastCount())
        assertEquals(emptyList<String>(), fill.page.messages)
        assertNull(fill.logins.opening)
        assertEquals(0, fill.rig.rebuilds)
        assertTrue(sync.refreshes())
    }

    @Test
    fun anErrorInTheStoreStillGoesUpAndEndsTheFill() {
        val fill = Fill()
        fill.rig.files.beforeRead = { throw Crash("reading") }
        fill.approve()
        assertThrows(Crash::class.java) { fill.open() }
        mainRuns()
        assertEquals(emptyList<String>(), fill.page.messages)
        assertNull(fill.logins.opening)
        assertFalse(fill.logins.holdsAuthorizedKey)
    }

    @Test
    fun aWorkerThatCannotStartEndsTheFillAndTheNextOneWorks() {
        val sync = Sync()
        assertTrue(sync.refreshes())
        val before = ShadowToast.shownToastCount()
        var starts = false
        val fill = Fill(threads = { work -> if (starts) work() else throw OutOfMemoryError("no thread left") })
        fill.approve()
        assertEquals(before + 1, ShadowToast.shownToastCount())
        assertNull(fill.logins.opening)
        assertFalse(fill.logins.holdsAuthorizedKey)
        assertTrue(sync.refreshes())
        starts = true
        fill.tap()
        fill.approve()
        mainRuns()
        fill.filledOnce()
    }

    @Test
    fun nothingAboutTheLoginIsLogged() {
        val fill = Fill()
        fill.approve()
        fill.open()
        mainRuns()
        fill.filledOnce()
        val broken = Fill()
        File(broken.rig.directory, LoginFiles.KEY).delete()
        broken.approve()
        broken.open()
        mainRuns()
        val throwing = Fill()
        throwing.rig.files.beforeRead = { error("$username $password $origin") }
        throwing.approve()
        throwing.open()
        val late = Fill()
        late.rig.onActivation = { error("$username $password $origin") }
        File(late.rig.directory, LoginFiles.KEY).delete()
        late.approve()
        late.open()
        mainRuns()
        val lines = listOf(fill, broken, throwing, late).flatMap { it.rig.lab + it.said } + ShadowLog.getLogs().map { "${it.msg} ${it.throwable}" }
        for (secret in listOf(password, username, "shop.example")) assertEquals(emptyList<String>(), lines.filter { secret in it })
        assertTrue("the login didn't open: IllegalStateException" in throwing.rig.lab)
        assertTrue("the store failed after opening: IllegalStateException" in late.said)
    }

    private enum class Step { OPEN, HAND_OVER, REVOKE, LEAVE, TAP }

    private fun orders(steps: List<Step>): List<List<Step>> =
        if (steps.isEmpty()) listOf(emptyList()) else steps.flatMap { first -> orders(steps - first).map { listOf(first) + it } }

    @Test
    fun everyOrderFillsAtMostOnceAndNeverAfterARevokeOrAfterLeaving() {
        val pair = KeyPairGenerator.getInstance("RSA").apply { initialize(2048) }.generateKeyPair()
        val leaving = listOf<(Fill) -> Unit>({ it.logins.navigated() }, { PageLogins.foreground = false })
        for (leave in leaving) {
            for (order in orders(Step.entries)) {
                val fill = Fill(rig = Rig(keys = SoftwareKeyPairs { pair }))
                fill.approve()
                for (step in order) {
                    when (step) {
                        Step.OPEN -> fill.open()
                        Step.HAND_OVER -> mainRuns()
                        Step.REVOKE -> fill.rig.store.revoke()
                        Step.LEAVE -> leave(fill)
                        Step.TAP -> fill.tap()
                    }
                }
                PageLogins.foreground = true
                mainRuns()
                val opened = order.indexOf(Step.OPEN)
                val handedOver = order.indexOf(Step.HAND_OVER).takeIf { it > opened } ?: order.size
                val fills = order.indexOf(Step.REVOKE) > handedOver && order.indexOf(Step.LEAVE) > handedOver
                assertEquals(order.toString(), if (fills) 1 else 0, fill.page.messages.size)
                assertEquals(order.toString(), 1, fill.prompt.calls)
                assertFalse(order.toString(), fill.logins.holdsAuthorizedKey)
            }
        }
    }
}
