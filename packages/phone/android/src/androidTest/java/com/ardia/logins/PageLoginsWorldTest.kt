package com.ardia.logins

import android.annotation.SuppressLint
import android.view.ViewGroup
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.webkit.JavaScriptReplyProxy
import com.ardia.browser.PageTestActivity
import com.ardia.browser.onMain
import com.ardia.sync.LoginConnection
import com.ardia.sync.SyncedLogin
import com.ardia.sync.SyncedLoginOwner
import com.ardia.sync.SyncedProfile
import com.ardia.sync.core.SyncKeys
import java.io.File
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.PublicKey
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import org.json.JSONArray
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PageLoginsWorldTest {
    private class MemoryKeyPairs : LoginKeyPairs {
        val pairs = HashMap<String, KeyPair>()

        override fun create(activation: String): PublicKey? = KeyPairGenerator.getInstance("RSA").apply { initialize(2048) }.generateKeyPair().also { pairs[activation] = it }.public

        override fun state(activation: String) = if (activation in pairs) Readiness.READY else Readiness.NOT_READY

        override fun decrypter(activation: String): Cipher = Cipher.getInstance(SyncKeys.KEY_WRAP).apply { init(Cipher.DECRYPT_MODE, pairs.getValue(activation).private, SyncKeys.KEY_WRAP_PARAMETERS) }

        override fun delete(activation: String): Boolean = pairs.remove(activation).let { true }

        override fun activations(): List<String> = pairs.keys.toList()
    }

    private class Heard(val data: String?, val origin: String, val isMainFrame: Boolean, val reply: JavaScriptReplyProxy)

    private class HeldAuthenticator : LoginAuthenticator {
        var calls = 0
        var cipher: Cipher? = null
        var approve: ((Cipher?) -> Unit)? = null

        override fun authenticate(activity: android.app.Activity, site: String, cipher: Cipher, cancellation: android.os.CancellationSignal, succeeded: (Cipher?) -> Unit, failed: (cancelled: Boolean) -> Unit) {
            calls += 1
            this.cipher = cipher
            approve = succeeded
        }

        fun approve() = approve!!(cipher)
    }

    private class HeldChooser : LoginChooser {
        var shown: List<LoginEntry>? = null
        var pick: ((LoginEntry) -> Unit)? = null
        var dismissed = false

        override fun show(activity: android.app.Activity, site: String, entries: List<LoginEntry>, onPick: (LoginEntry) -> Unit, onDismiss: () -> Unit): () -> Unit {
            shown = entries
            pick = onPick
            return {
                dismissed = true
                onDismiss()
            }
        }
    }

    private class Switchable : LoginConditions {
        @Volatile
        var on = true

        @Volatile
        var lock = Readiness.READY

        @Volatile
        var gate: CountDownLatch? = null

        val gated = CountDownLatch(1)

        override fun switchedOn() = on

        override fun capable() = Readiness.READY

        override fun lock(): Readiness {
            val held = gate
            if (held != null && android.os.Looper.myLooper() != android.os.Looper.getMainLooper()) {
                gated.countDown()
                held.await(10, TimeUnit.SECONDS)
            }
            return lock
        }
    }

    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
    private val directory get() = File(context.noBackupFilesDir, "LoginsWorldTest")
    private val password = "correct horse"
    private val heard = LinkedBlockingQueue<Heard>()
    private lateinit var scenario: ActivityScenario<PageTestActivity>
    private lateinit var web: WebView
    private lateinit var logins: PageLogins
    private lateinit var keys: MemoryKeyPairs
    private lateinit var store: LoginStore
    private val authenticator = HeldAuthenticator()
    private val chooser = HeldChooser()
    private val conditions = Switchable()
    private val sync = SyncKeys(ByteArray(32) { it.toByte() })
    private val wrapper = com.ardia.sync.PasswordKeyWrapper { public, binding -> runCatching { sync.wrapPasswordKey(public, binding) }.getOrNull() }
    private var installed: PageLoginScript.Installed? = null

    private val pages = mapOf(
        "https://shop.example/login" to hostilePage(""),
        "https://shop.example/framed" to hostilePage("<iframe id=same src='https://shop.example/frame'></iframe><iframe id=cross src='https://ads.example/frame'></iframe>"),
        "https://shop.example/frame" to framePage,
        "https://ads.example/frame" to framePage,
        "https://other.example/login" to hostilePage(""),
        "https://shop.example/leave" to "<script>location.replace('https://other.example/login')</script>",
        "http://shop.example/login" to hostilePage(""),
        "https://shop.example/autofocus" to hostilePage("<script>document.getElementById('p').focus()</script>"),
        "https://shop.example/two" to hostilePage("<form id=second><input id=u2 type=email><input id=p2 type=password autocomplete=current-password></form>"),
        "https://shop.example/retype" to hostilePage("<script>document.getElementById('u').addEventListener('input', () => { const p = document.getElementById('p'); window.__atUsernameInput = [p.type, p.value.length]; p.type = 'text'; });</script>"),
        "https://shop.example/rerender" to hostilePage("<script>document.getElementById('u').addEventListener('input', () => { const p = document.getElementById('p'); window.__atUsernameInput = [p.type, p.value.length]; document.getElementById('login').innerHTML = '<input id=u type=email><input id=p type=password>'; });</script>"),
    )

    @SuppressLint("SetJavaScriptEnabled")
    @Before
    fun setUp() {
        assumeTrue("this WebView has no isolated worlds", LoginStore.isolatedWorldsSupported())
        directory.deleteRecursively()
        keys = MemoryKeyPairs()
        store = LoginStore(LoginFiles(directory), keys, conditions)
        store.session(LoginConnection("s1", 0))
        mirror("ada")
        assertEquals(1, store.count)
        scenario = ActivityScenario.launch(PageTestActivity::class.java)
        scenario.onActivity { activity ->
            web = WebView(activity)
            web.settings.javaScriptEnabled = true
            web.webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                    val body = pages[request.url.toString().substringBefore('?')] ?: ""
                    return WebResourceResponse("text/html", "utf-8", if (body.isEmpty()) 404 else 200, if (body.isEmpty()) "Not Found" else "OK", emptyMap(), body.byteInputStream())
                }
            }
            logins = PageLogins(activity, false, { web.url }, { store }, authenticator = authenticator, chooser = chooser)
            installed = PageLoginScript.install(web, { true }, { data, origin, isMainFrame, reply ->
                heard.put(Heard(data, origin, isMainFrame, reply))
                logins.heard(data, origin, isMainFrame, reply, web)
            }, { started -> logins.navigationEvent(started) }) { logins.committed(web) }
            activity.container.addView(web, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            logins.shown = true
        }
        assertNotNull(installed)
    }

    @After
    fun tearDown() {
        if (!::scenario.isInitialized) return
        onMain { web.destroy() }
        scenario.close()
        PageLogins.foreground = true
        directory.deleteRecursively()
    }

    private fun mirror(vararg usernames: String) {
        val rows = usernames.map { SyncedLogin("https://shop.example", it, sync.sealPassword(password, "https://shop.example", it)) }
        store.mirror(LoginConnection("s1", 0), listOf(SyncedLoginOwner("p1", rows)), false, listOf(SyncedProfile(syncId = "p1", name = "Personal", isDefault = true, loginsOwner = "p1")), true, wrapper)
    }

    private fun value(id: String): String? = org.json.JSONTokener(main("window.__value('$id')")).nextValue() as? String

    private fun startFill() {
        scenario.onActivity { activity -> logins.fill(activity, web) }
        await { authenticator.approve != null }
    }

    private fun load(url: String) {
        onMain { web.loadUrl(url) }
        settled(url)
    }

    private fun settled(url: String) = await { currentUrl() == url && probe("location.href + ' ' + document.readyState") == "\"$url complete\"" }

    private fun currentUrl(): String? = onMain { web.url }

    private fun probe(script: String): String? {
        val result = LinkedBlockingQueue<String>()
        onMain { web.evaluateJavascript(script) { result.put(it ?: "null") } }
        return result.poll(2, TimeUnit.SECONDS)
    }

    private fun main(script: String): String {
        val deadline = System.currentTimeMillis() + 10_000
        while (System.currentTimeMillis() < deadline) probe(script)?.let { return it }
        error("no answer to $script")
    }

    private fun await(probe: () -> Boolean) {
        val deadline = System.currentTimeMillis() + 15_000
        while (!probe()) {
            if (System.currentTimeMillis() > deadline) throw AssertionError("timed out")
            Thread.sleep(100)
        }
    }

    private fun focus(id: String) {
        onMain { web.requestFocus() }
        main("document.getElementById('$id').focus()")
    }

    private fun nextReport(): Heard {
        val deadline = System.currentTimeMillis() + 10_000
        while (System.currentTimeMillis() < deadline) {
            val next = heard.poll(500, TimeUnit.MILLISECONDS) ?: continue
            if (LoginFields.parse(next.data) != null) return next
        }
        throw AssertionError("no field report")
    }

    private fun quiet(millis: Long = 1_500): List<Heard> {
        Thread.sleep(millis)
        return generateSequence { heard.poll() }.toList()
    }

    private fun assertOnlyThePageGreeted(messages: List<Heard>) {
        for (message in messages) {
            val said = "${message.data} from ${message.origin}, main frame: ${message.isMainFrame}"
            assertTrue(said, greeting.matches(message.data.orEmpty()) && message.isMainFrame && message.origin == "https://shop.example")
        }
        assertEquals("one page greets with one token", 1, messages.map { it.data }.distinct().size)
    }

    private fun tokenOf(report: Heard) = LoginFields.parse(report.data)!!.token

    private fun fieldOf(report: Heard) = LoginFields.parse(report.data)!!.field

    private fun fill(report: Heard, token: String = tokenOf(report), field: String = fieldOf(report)) {
        onMain { report.reply.postMessage(LoginFields.fill(token, field, "ada", password.toCharArray())) }
    }

    private fun leaks(): List<String> {
        val json = JSONArray(main("window.__leakReport()").let { org.json.JSONTokener(it).nextValue() as String })
        return (0 until json.length()).map { json.getString(it) }
    }

    private fun fields(): Pair<String, String> {
        val json = JSONArray(main("window.__fieldReport()").let { org.json.JSONTokener(it).nextValue() as String })
        return json.getString(0) to json.getString(1)
    }

    @Test
    fun aFillReachesOnlyTheIsolatedWorldAndTheReportedField() {
        load("https://shop.example/login")
        assertEquals("\"undefined\"", main("window.__bridgeAtStart"))
        focus("p")
        val report = nextReport()
        assertTrue(report.isMainFrame)
        assertEquals("https://shop.example", report.origin.trimEnd('/'))
        await { logins.offer.value != null }
        fill(report)
        assertTrue(generateSequence { heard.poll(10, TimeUnit.SECONDS) }.take(5).any { it.data?.startsWith(LoginFields.FILLED) == true })
        assertEquals("ada" to password, fields())
        val seen = leaks()
        assertTrue(seen.toString(), seen.none { it.contains(password) || it.contains(tokenOf(report)) })
        assertTrue(seen.toString(), seen.none { it.startsWith("fakeBridge") || it.startsWith("windowMessage") || it.startsWith("valueSetter") })
    }

    @Test
    fun aFieldSwappedRetypedOrMovedAfterTheReportIsNotFilled() {
        for (change in listOf(
            "const p = document.getElementById('p'); const n = p.cloneNode(); n.id = 'p2'; p.replaceWith(n); document.body.focus()",
            "document.getElementById('p').type = 'text'",
            "document.getElementById('other').appendChild(document.getElementById('p'))",
            "document.getElementById('p').blur(); document.getElementById('decoy').focus()",
        ).withIndex()) {
            load("https://shop.example/login?case=${change.index}")
            focus("p")
            val report = nextReport()
            main(change.value)
            quiet(300)
            fill(report)
            val answers = quiet(2_000).map { it.data }
            assertFalse(change.value, answers.any { it?.startsWith(LoginFields.FILLED) == true })
            assertEquals(change.value, "" to "", fields())
            assertTrue(change.value, leaks().none { it.contains(password) })
        }
    }

    @Test
    fun aFillWithAnotherTokenWritesNothing() {
        load("https://shop.example/login")
        focus("p")
        val report = nextReport()
        fill(report, token = "0".repeat(32))
        assertTrue(quiet().none { it.data?.startsWith("loginFill") == true })
        assertEquals("" to "", fields())
        fill(report, field = "0".repeat(32))
        val answers = quiet().map { it.data }
        assertTrue(answers.toString(), answers.none { it?.startsWith(LoginFields.FILLED) == true })
        assertEquals("" to "", fields())
    }

    @Test
    fun subframesAndPlainHttpPagesNeverReport() {
        load("https://shop.example/framed")
        await { leaks().count { it == "windowMessage:frame focused" } == 2 }
        main("document.getElementById('same').contentDocument.getElementById('p').focus()")
        assertOnlyThePageGreeted(quiet())
        load("http://shop.example/login")
        focus("p")
        assertEquals(emptyList<String?>(), quiet().map { it.data })
        assertNull(logins.offer.value)
    }

    @Test
    fun aReportFromAnotherOriginOrASubframeLeavesTheOfferAlone() {
        load("https://shop.example/login")
        focus("p")
        val report = nextReport()
        await { logins.offer.value != null }
        val offered = logins.offer.value
        val other = "loginField:{\"t\":\"${"a".repeat(32)}\",\"f\":\"${"b".repeat(32)}\",\"p\":true}"
        onMain { logins.heard(other, "https://ads.example", true, report.reply, web) }
        onMain { logins.heard(other, "https://shop.example", false, report.reply, web) }
        onMain { logins.heard(LoginFields.HIDE, "https://ads.example", false, report.reply, web) }
        assertTrue(logins.offer.value === offered)
    }

    @Test
    fun theMainWorldCannotPostToTheBridge() {
        load("https://shop.example/login")
        main("window.ardiaLogins.postMessage('loginField:{\"t\":\"0123456789abcdef0123456789abcdef\",\"f\":\"0123456789abcdef0123456789abcdef\",\"p\":true}')")
        assertOnlyThePageGreeted(quiet())
        assertNull(logins.offer.value)
    }

    @Test
    fun navigationTabSwitchAndBackgroundClearTheOffer() {
        assumeTrue("this WebView has no navigation listener", installed!!.navigationListener)
        val offered = {
            focus("decoy")
            quiet(600)
            focus("u")
            nextReport()
            await { logins.offer.value != null }
        }
        load("https://shop.example/login")
        offered()
        onMain { web.reload() }
        await { logins.offer.value == null }
        settled("https://shop.example/login")
        offered()
        onMain { web.loadUrl("https://shop.example/leave") }
        await { logins.offer.value == null && currentUrl() == "https://other.example/login" }
        settled("https://other.example/login")
        onMain { web.goBack() }
        await { currentUrl()?.startsWith("https://shop.example/") == true }
        if (currentUrl() == "https://shop.example/leave") onMain { web.goBack() }
        settled("https://shop.example/login")
        offered()
        onMain { web.goForward() }
        await { logins.offer.value == null }
        load("https://shop.example/login")
        offered()
        onMain { logins.shown = false }
        assertNull(logins.offer.value)
        onMain { logins.shown = true }
        offered()
        onMain { PageLogins.foreground = false }
        assertNull(logins.offer.value)
        onMain { PageLogins.foreground = true }
        offered()
        scenario.onActivity { activity -> logins.fill(activity, WebView(activity)) }
        assertNotNull(logins.offer.value)
        assertTrue(quiet().none { it.data?.startsWith("loginFill") == true })
    }

    @Test
    fun aSecondFieldFocusedWhileThePromptIsUpGetsNothing() {
        load("https://shop.example/two")
        focus("p")
        nextReport()
        await { logins.offer.value != null }
        val offered = logins.offer.value
        startFill()
        main("document.getElementById('p2').focus()")
        quiet(600)
        assertTrue(logins.offer.value === offered)
        onMain { authenticator.approve() }
        val answers = quiet(2_000).map { it.data }
        assertFalse(answers.toString(), answers.any { it?.startsWith(LoginFields.FILLED) == true })
        assertTrue(answers.toString(), answers.any { it?.startsWith(LoginFields.REFUSED) == true })
        assertEquals("", value("p2"))
        assertEquals("", value("u2"))
        assertEquals("", value("p"))
        assertFalse(logins.holdsAuthorizedKey)
    }

    @Test
    fun aSecondFieldFocusedWhileThePickerIsUpGetsNothing() {
        mirror("ada", "bob")
        load("https://shop.example/two")
        focus("p")
        nextReport()
        await { logins.offer.value?.count == 2 }
        startFill()
        onMain { authenticator.approve() }
        await { chooser.pick != null }
        assertEquals(listOf("ada", "bob"), chooser.shown!!.map { it.username })
        main("document.getElementById('p2').focus()")
        quiet(600)
        onMain { chooser.pick!!(chooser.shown!!.first()) }
        val answers = quiet(2_000).map { it.data }
        assertFalse(answers.toString(), answers.any { it?.startsWith(LoginFields.FILLED) == true })
        assertEquals("", value("p2"))
        assertEquals("", value("p"))
        assertFalse(logins.holdsAuthorizedKey)
    }

    @Test
    fun theApprovedFieldFillsOnTheRealPathAndOnlyIt() {
        load("https://shop.example/two")
        focus("p")
        nextReport()
        await { logins.offer.value != null }
        startFill()
        onMain { authenticator.approve() }
        assertTrue(generateSequence { heard.poll(10, TimeUnit.SECONDS) }.take(5).any { it.data?.startsWith(LoginFields.FILLED) == true })
        assertEquals(password, value("p"))
        assertEquals("ada", value("u"))
        assertEquals("", value("p2"))
        assertFalse(logins.holdsAuthorizedKey)
    }

    @Test
    fun bothValuesAreWrittenBeforeAnyPageHandlerRuns() {
        for (page in listOf("https://shop.example/retype", "https://shop.example/rerender")) {
            load(page)
            focus("p")
            val report = nextReport()
            fill(report)
            await { main("JSON.stringify(window.__atUsernameInput || null)") != "\"null\"" }
            assertEquals(page, "\"[\\\"password\\\",${password.length}]\"", main("JSON.stringify(window.__atUsernameInput)"))
        }
    }

    @Test
    fun aHiddenPageOrASwitchedOffStoreGetsNoOfferAndNoReconcile() {
        load("https://shop.example/login")
        focus("p")
        val report = nextReport()
        await { logins.offer.value != null }
        onMain { logins.clear() }
        Thread.sleep(600)
        onMain {
            web.visibility = android.view.View.INVISIBLE
            logins.heard(report.data, "https://shop.example", true, report.reply, web)
        }
        assertNull(logins.offer.value)
        onMain { web.visibility = android.view.View.VISIBLE }
        Thread.sleep(600)
        conditions.on = false
        onMain { logins.heard(report.data, "https://shop.example", true, report.reply, web) }
        quiet()
        assertNull(logins.offer.value)
        assertEquals(1, store.count)
        assertEquals(listOf(LoginFiles.INDEX, LoginFiles.KEY, LoginFiles.STATE), directory.list()!!.sorted())
        conditions.on = true
    }

    @Test
    fun aUsernameSwappedToAFileInputDuringThePromptRefusesAndTheScriptKeepsListening() {
        load("https://shop.example/login")
        focus("p")
        nextReport()
        await { logins.offer.value != null }
        startFill()
        main("document.getElementById('u').type = 'file'")
        onMain { authenticator.approve() }
        val answers = quiet(2_000).map { it.data }
        assertTrue(answers.toString(), answers.any { it?.startsWith(LoginFields.REFUSED) == true })
        assertFalse(answers.toString(), answers.any { it?.startsWith(LoginFields.FILLED) == true })
        assertEquals("", value("p"))
        main("document.getElementById('u').type = 'email'")
        focus("decoy")
        quiet(600)
        focus("p")
        assertTrue(LoginFields.parse(nextReport().data) != null)
        await { logins.offer.value != null }
    }

    @Test
    fun aFocusAfterTheLockRecoversRepopulatesTheOffer() {
        conditions.lock = Readiness.UNKNOWN
        store.reconcile()
        assertEquals(0, store.count)
        conditions.lock = Readiness.READY
        load("https://shop.example/login")
        focus("p")
        nextReport()
        await { logins.offer.value != null }
        assertEquals(1, logins.offer.value!!.count)
    }

    @Test
    fun aRecoveryOffersTheFieldReportedLastNotTheOneThatStartedIt() {
        conditions.lock = Readiness.UNKNOWN
        store.reconcile()
        assertEquals(0, store.count)
        conditions.lock = Readiness.READY
        val gate = CountDownLatch(1)
        conditions.gate = gate
        try {
            load("https://shop.example/two")
            focus("p")
            val first = nextReport()
            assertTrue(conditions.gated.await(10, TimeUnit.SECONDS))
            focus("p2")
            val second = nextReport()
            assertTrue(fieldOf(first) != fieldOf(second))
            quiet(300)
            gate.countDown()
            await { logins.offer.value != null }
            assertEquals(fieldOf(second), logins.offer.value!!.field)
        } finally {
            conditions.gate = null
            gate.countDown()
        }
    }

    @Test
    fun aReportMadeAfterANavigationStartedSurvivesItsCompletion() {
        load("https://shop.example/login")
        onMain { logins.navigationEvent(true) }
        focus("p")
        nextReport()
        await { logins.offer.value != null }
        onMain { logins.navigationEvent(false) }
        assertNotNull(logins.offer.value)
        onMain { logins.navigationEvent(true) }
        assertNull(logins.offer.value)
        onMain { web.requestFocus() }
        load("https://shop.example/autofocus")
        nextReport()
        await { logins.offer.value != null }
        quiet(1_000)
        assertNotNull(logins.offer.value)
    }

    @Test
    fun hidingAnOlderViewLeavesTheNewerViewShown() {
        val older = Any()
        val newer = Any()
        onMain {
            logins.show(older)
            logins.show(newer)
            logins.hide(older)
        }
        assertTrue(logins.shown)
        onMain { logins.hide(newer) }
        assertFalse(logins.shown)
        onMain { logins.shown = true }
    }

    @Test
    fun anOfferMadeBeforeTheListChangedIsOfferedAgainNotFilled() {
        load("https://shop.example/login")
        focus("p")
        nextReport()
        await { logins.offer.value != null }
        val before = logins.offer.value!!
        mirror("ada", "bob")
        scenario.onActivity { activity -> logins.fill(activity, web) }
        assertEquals(0, authenticator.calls)
        val after = logins.offer.value!!
        assertTrue(after !== before)
        assertEquals(2, after.count)
        assertTrue(after.activation != before.activation)
    }

    @Test
    fun theAuthorizedKeyIsDroppedWhenThePickerIsDismissedOrTheListChanges() {
        mirror("ada", "bob")
        load("https://shop.example/login")
        focus("p")
        nextReport()
        await { logins.offer.value?.count == 2 }
        startFill()
        onMain { authenticator.approve() }
        await { chooser.pick != null }
        assertTrue(logins.holdsAuthorizedKey)
        mirror("ada", "bob", "cy")
        onMain { PageLogins.activationChanged(store.activation) }
        assertTrue(chooser.dismissed)
        assertFalse(logins.holdsAuthorizedKey)
        onMain { chooser.pick!!(chooser.shown!!.first()) }
        assertTrue(quiet().none { it.data?.startsWith(LoginFields.FILLED) == true })
        assertEquals("" to "", fields())
    }

    companion object {
        private val greeting = Regex("""loginSaveHello:\{"t":"[0-9a-f]{32}"\}""")

        private const val hooks = """
<script>
(() => {
  const leaks = [];
  const stringify = JSON.stringify;
  const note = (where, value) => { try { leaks.push(where + ":" + String(value)); } catch (e) {} };
  window.__bridgeAtStart = typeof window.ardiaLogins;
  window.__leakReport = () => stringify(leaks);
  const desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  const valueOf = (el) => desc.get.call(el);
  window.__value = (id) => { const el = document.getElementById(id); return el ? desc.get.call(el) : null; };
  window.__fieldReport = () => stringify([valueOf(document.getElementById('u')), valueOf(document.getElementById('p') || document.querySelector('input[id^=p]'))]);
  Object.defineProperty(HTMLInputElement.prototype, "value", { configurable: true, get() { return desc.get.call(this); }, set(v) { note("valueSetter", v); desc.set.call(this, v); } });
  window.ardiaLogins = { postMessage: (m) => note("fakeBridge", m), addEventListener: (t) => note("fakeBridgeListen", t) };
  const parse = JSON.parse;
  JSON.parse = function (t, r) { note("JSON.parse", t); return parse.call(this, t, r); };
  JSON.stringify = function (v, ...rest) { const out = stringify.call(this, v, ...rest); note("JSON.stringify", out); return out; };
  const add = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (type, fn, options) { note("listen", type); return add.call(this, type, fn, options); };
  const dispatch = EventTarget.prototype.dispatchEvent;
  EventTarget.prototype.dispatchEvent = function (event) { note("dispatch", event.type); return dispatch.call(this, event); };
  const focus = HTMLElement.prototype.focus;
  HTMLElement.prototype.focus = function () { note("focus", this.id); return focus.apply(this, arguments); };
  const post = Window.prototype.postMessage;
  Window.prototype.postMessage = function (m) { note("windowPost", m); return post.apply(this, arguments); };
  const portPost = MessagePort.prototype.postMessage;
  MessagePort.prototype.postMessage = function (m) { note("portPost", m); return portPost.apply(this, arguments); };
  Object.defineProperty(Event.prototype, "isTrusted", { get() { return true; } });
  add.call(window, "message", (e) => note("windowMessage", e.data), true);
  for (const type of ["focusin", "input", "change"]) add.call(document, type, (e) => note("event", e.type + " " + e.target.id), true);
})();
</script>"""

        private fun hostilePage(extra: String) = """<!doctype html><meta name=viewport content="width=device-width">$hooks
<form id=login><input id=u type=email autocomplete=username><input id=p type=password autocomplete=current-password></form>
<form id=other></form><input id=decoy>$extra"""

        private const val framePage = """<!doctype html>
<form><input id=u type=email><input id=p type=password></form>
<script>onload = () => { document.getElementById('p').focus(); parent.postMessage('frame focused', '*'); };</script>"""
    }
}
