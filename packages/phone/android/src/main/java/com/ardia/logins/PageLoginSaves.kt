package com.ardia.logins

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import com.ardia.browser.R
import com.ardia.phone.PendingCounts
import com.ardia.sync.PreparedLogin
import com.ardia.sync.SyncController
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

interface LoginSaveHost {
    fun eligible(origin: String): Boolean

    fun hasLoginForm(view: Any?, done: (Boolean) -> Unit)

    fun prepare(origin: String, username: String, password: CharArray, done: (PreparedLogin?) -> Unit)

    fun stored(origin: PageOrigin, owner: String): List<StoredSeal>?

    fun current(prepared: PreparedLogin): Boolean

    fun save(origin: String, username: String, prepared: PreparedLogin, done: (Boolean?) -> Unit)

    fun never(origin: String, done: (Boolean) -> Unit)

    fun count(field: String)

    fun failed()
}

class SystemLoginSaveHost(context: Context, private val tabId: () -> String?, private val counter: (String) -> Unit) : LoginSaveHost {
    private val app = context.applicationContext ?: context
    private val main by lazy { Handler(Looper.getMainLooper()) }

    private val settings: LoginSaveSettings get() = LoginSaveSettings.shared(app)

    override fun eligible(origin: String): Boolean = runCatching {
        SyncController.active?.savesLogins == true && LoginStore.supported(app) && LoginStore.switchedOn(app) && settings.offers() && !settings.isNever(origin)
    }.getOrDefault(false)

    override fun hasLoginForm(view: Any?, done: (Boolean) -> Unit) {
        val web = view as? android.webkit.WebView ?: return done(true)
        runCatching {
            web.evaluateJavascript(PageLoginScript.hasLoginFormScript) { raw -> done(raw != "false") }
        }.onFailure { done(true) }
    }

    override fun prepare(origin: String, username: String, password: CharArray, done: (PreparedLogin?) -> Unit) {
        val sync = SyncController.active?.takeIf { it.savesLogins }
        val tab = tabId()
        if (sync == null || tab == null) {
            password.fill('\u0000')
            return done(null)
        }
        sync.prepareLogin(origin, username, password, { com.ardia.phone.PhoneSync.source(app).profileOf(tab) }) { prepared -> main.post { done(prepared) } }
    }

    override fun current(prepared: PreparedLogin): Boolean = SyncController.active?.isCurrent(prepared) == true

    override fun stored(origin: PageOrigin, owner: String): List<StoredSeal>? = runCatching { LoginStore.shared(app).seals(origin, owner) }.getOrNull()

    override fun save(origin: String, username: String, prepared: PreparedLogin, done: (Boolean?) -> Unit) {
        val sync = SyncController.active ?: return done(null)
        sync.saveLogin(origin, username, prepared) { saved -> main.post { done(saved) } }
    }

    override fun never(origin: String, done: (Boolean) -> Unit) {
        LoginSaveSettings.later {
            val saved = settings.addNever(origin)
            LoginStore.changed()
            main.post {
                done(saved)
                PageLogins.eligibilityChanged()
            }
        }
    }

    override fun count(field: String) = counter(field)

    override fun failed() {
        runCatching { android.widget.Toast.makeText(app, R.string.ardia_logins_save_failed, android.widget.Toast.LENGTH_LONG).show() }
    }
}

class PageLoginSaves(
    private val isPrivate: Boolean,
    private val committedUrl: () -> String?,
    private val host: LoginSaveHost,
    private val visible: (Any?) -> Boolean,
    private val clock: () -> Long = SystemClock::elapsedRealtime,
    private val later: (Long, () -> Unit) -> Unit = { delay, work -> Handler(Looper.getMainLooper()).postDelayed(work, delay) },
) {
    class Ask internal constructor(val kind: SaveKind, val origin: String, val username: String, internal val prepared: PreparedLogin) {
        internal var counted = false
    }

    private class Pending(val token: String, val id: String, val origin: PageOrigin, val username: String, val password: CharArray, val at: Long, var committed: Boolean = false)

    private val mutableAsk = MutableStateFlow<Ask?>(null)
    val ask: StateFlow<Ask?> = mutableAsk.asStateFlow()
    private var pending: Pending? = null
    private var inFlight: Pending? = null
    private var documentFinished = false
    private val submits = ArrayDeque<Long>()
    private var budgetToken: String? = null
    private var armedToken: String? = null
    private var armedOrigin: String? = null
    private var armedPost: ((String) -> Unit)? = null
    private var deciding = 0L

    val holdsPassword: Boolean get() = pending != null || inFlight != null
    internal val inFlightPassword: CharArray? get() = inFlight?.password

    fun heard(data: String?, frameOrigin: String, isMainFrame: Boolean, view: Any?, post: (String) -> Unit): Boolean {
        if (!LoginSubmits.isSubmit(data)) return false
        if (isPrivate || !isMainFrame) return true
        LoginSubmits.gone(data)?.let { gone ->
            fieldGone(gone, frameOrigin, view)
            return true
        }
        val origin = LoginFields.pageOrigin(committedUrl(), frameOrigin) ?: return true
        LoginSubmits.hello(data)?.let { token ->
            if (armedToken != token && host.eligible(origin.serialized) && runCatching { post(LoginSubmits.arm(token)) }.isSuccess) {
                armedToken = token
                armedOrigin = origin.serialized
                armedPost = post
            }
            return true
        }
        if (!visible(view) || !host.eligible(origin.serialized)) return true
        val token = LoginSubmits.token(data) ?: return true
        if (token != armedToken) return true
        if (!accepts(token)) {
            wipe()
            return true
        }
        val submission = LoginSubmits.parse(data) ?: return true
        wipe()
        documentFinished = false
        val held = Pending(submission.token, submission.id, origin, submission.username, submission.password, clock())
        pending = held
        later(WINDOW_MILLIS) {
            if (pending === held) wipe() else if (inFlight === held) wipeInFlight()
        }
        return true
    }

    private fun fieldGone(gone: LoginSubmitGone, frameOrigin: String, view: Any?) {
        val waiting = pending ?: return
        if (waiting.token != gone.token || waiting.id != gone.id) return
        if (LoginFields.pageOrigin(committedUrl(), frameOrigin) != waiting.origin) return
        decide(waiting, view)
    }

    fun documentStarted() {
        documentFinished = false
    }

    fun committed(view: Any?) {
        val waiting = pending ?: return
        waiting.committed = true
        if (documentFinished) decide(waiting, view)
    }

    fun finished(view: Any?) {
        documentFinished = true
        val waiting = pending ?: return
        if (waiting.committed) decide(waiting, view)
    }

    private fun decide(waiting: Pending, view: Any?) {
        pending = null
        val origin = waiting.origin.serialized
        if (isPrivate || clock() - waiting.at > WINDOW_MILLIS || !visible(view) || !host.eligible(origin)) {
            waiting.password.fill('\u0000')
            return
        }
        wipeInFlight()
        val decision = ++deciding
        inFlight = waiting
        var completed = false
        fun finishFormCheck(hasForm: Boolean) {
            if (completed) return
            completed = true
            if (inFlight === waiting) inFlight = null
            if (hasForm || decision != deciding || isPrivate || clock() - waiting.at > WINDOW_MILLIS || !visible(view) || !host.eligible(origin)) {
                waiting.password.fill('\u0000')
                return
            }
            runCatching {
                host.prepare(origin, waiting.username, waiting.password) { prepared ->
                    waiting.password.fill('\u0000')
                    if (prepared == null || decision != deciding || isPrivate || !visible(view) || !host.eligible(origin) || !host.current(prepared)) return@prepare
                    val kind = LoginSaving.decide(waiting.username, prepared.sealed, host.stored(waiting.origin, prepared.owner)) ?: return@prepare
                    mutableAsk.value = Ask(kind, origin, waiting.username, prepared)
                }
            }.onFailure { waiting.password.fill('\u0000') }
        }
        runCatching {
            host.hasLoginForm(view) { hasForm -> finishFormCheck(hasForm) }
        }.onFailure { finishFormCheck(true) }
        if (!completed) later(FORM_CHECK_TIMEOUT_MILLIS) { finishFormCheck(true) }
    }

    fun recheck() {
        deciding++
        val token = armedToken
        val origin = armedOrigin
        if (token != null && (origin == null || !host.eligible(origin))) {
            armedPost?.let { post -> runCatching { post(LoginSubmits.disarm(token)) } }
            armedToken = null
            armedOrigin = null
            armedPost = null
            wipe()
        }
        pending?.let { waiting -> if (!host.eligible(waiting.origin.serialized)) wipe() }
        inFlight?.let { waiting -> if (!host.eligible(waiting.origin.serialized)) wipeInFlight() }
        mutableAsk.value?.let { shown -> if (isPrivate || !host.eligible(shown.origin) || !host.current(shown.prepared)) dropAsk() }
    }

    fun shown(ask: Ask) {
        if (mutableAsk.value !== ask || ask.counted) return
        ask.counted = true
        host.count(PendingCounts.PASSWORDS_SAVE_OFFERED)
    }

    fun answer(ask: Ask, answer: SaveAnswer) {
        if (mutableAsk.value !== ask) return
        mutableAsk.value = null
        if (answer == SaveAnswer.NOT_NOW) return
        if (isPrivate || !host.eligible(ask.origin) || !host.current(ask.prepared)) return
        when (answer) {
            SaveAnswer.NOT_NOW -> Unit
            SaveAnswer.NEVER -> {
                if (ask.kind != SaveKind.SAVE) return
                host.never(ask.origin) { saved -> if (saved) host.count(PendingCounts.PASSWORDS_SAVE_NEVER) }
            }
            SaveAnswer.SAVE -> host.save(ask.origin, ask.username, ask.prepared) { saved ->
                when (saved) {
                    null -> Unit
                    true -> host.count(if (ask.kind == SaveKind.UPDATE) PendingCounts.PASSWORDS_UPDATED else PendingCounts.PASSWORDS_SAVED)
                    false -> {
                        host.count(PendingCounts.PASSWORDS_SAVE_FAILED)
                        host.failed()
                    }
                }
            }
        }
    }

    fun dropAsk() {
        deciding++
        wipeInFlight()
        mutableAsk.value = null
    }

    fun forget() {
        dropAsk()
        wipe()
        documentFinished = false
        armedToken = null
        armedOrigin = null
        armedPost = null
    }

    private fun wipe() {
        deciding++
        pending?.password?.fill('\u0000')
        pending = null
        wipeInFlight()
    }

    private fun wipeInFlight() {
        val active = inFlight ?: return
        deciding++
        active.password.fill('\u0000')
        inFlight = null
    }

    private fun accepts(token: String): Boolean {
        if (token != budgetToken) {
            budgetToken = token
            submits.clear()
        }
        val now = clock()
        while (submits.isNotEmpty() && now - submits.first() > RATE_WINDOW_MILLIS) submits.removeFirst()
        if (submits.size >= MOST_SUBMITS) return false
        submits.addLast(now)
        return true
    }

    companion object {
        const val WINDOW_MILLIS = 60_000L
        const val FORM_CHECK_TIMEOUT_MILLIS = 5_000L
        private const val RATE_WINDOW_MILLIS = 10_000L
        private const val MOST_SUBMITS = 5
    }
}
