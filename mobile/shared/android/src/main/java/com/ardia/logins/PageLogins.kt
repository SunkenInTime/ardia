package com.ardia.logins

import android.app.Activity
import android.content.Context
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.SystemClock
import android.security.keystore.KeyPermanentlyInvalidatedException
import androidx.webkit.JavaScriptReplyProxy
import com.ardia.browser.R
import com.ardia.phone.PendingCounts
import com.ardia.phone.UsageConsent
import com.ardia.sync.SyncController
import java.util.WeakHashMap
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

interface LoginAuthenticator {
    fun authenticate(activity: Activity, site: String, cipher: Cipher, cancellation: CancellationSignal, succeeded: (Cipher?) -> Unit, failed: (cancelled: Boolean) -> Unit)
}

fun interface LoginChooser {
    fun show(activity: Activity, site: String, entries: List<LoginEntry>, onPick: (LoginEntry) -> Unit, onDismiss: () -> Unit): (() -> Unit)?
}

object SystemLoginAuthenticator : LoginAuthenticator {
    private val cancelledCodes = setOf(BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED, BiometricPrompt.BIOMETRIC_ERROR_CANCELED)

    override fun authenticate(activity: Activity, site: String, cipher: Cipher, cancellation: CancellationSignal, succeeded: (Cipher?) -> Unit, failed: (cancelled: Boolean) -> Unit) {
        val prompt = BiometricPrompt.Builder(activity)
            .setTitle(activity.getString(R.string.ardia_logins_prompt_title))
            .setSubtitle(site)
            .apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setAllowedAuthenticators(KeystoreLoginKeys.AUTHENTICATORS)
                } else {
                    setNegativeButton(activity.getString(android.R.string.cancel), activity.mainExecutor) { _, _ -> failed(true) }
                }
            }
            .build()
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = succeeded(result.cryptoObject?.cipher)

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence?) = failed(errorCode in cancelledCodes)
        }
        try {
            prompt.authenticate(BiometricPrompt.CryptoObject(cipher), cancellation, activity.mainExecutor, callback)
        } catch (error: Exception) {
            failed(false)
        }
    }
}

val DialogLoginChooser = LoginChooser { activity, site, entries, onPick, onDismiss ->
    LoginPicker.show(activity, site, entries, onPick, onDismiss)?.let { dialog -> { dialog.dismiss() } }
}

class PageLogins(
    private val context: Context,
    private val isPrivate: Boolean,
    private val committedUrl: () -> String?,
    private val store: () -> LoginStore = { LoginStore.shared(context) },
    private val clock: () -> Long = SystemClock::uptimeMillis,
    private val authenticator: LoginAuthenticator = SystemLoginAuthenticator,
    private val chooser: LoginChooser = DialogLoginChooser,
    tabId: () -> String? = { null },
    private val worker: (() -> Unit) -> Unit = { Thread(it, "ardia-login-open").start() },
    private val lab: (String) -> Unit = { line -> if (com.ardia.phone.PhoneLab.isOn) android.util.Log.i("PAGELAB", "PAGELAB logins $line") },
) {
    class Offer internal constructor(
        val origin: PageOrigin,
        val count: Int,
        val activation: String,
        internal val token: String,
        internal val field: String,
        internal val reply: JavaScriptReplyProxy,
        internal val page: Long,
        internal val view: Any,
        val usernameOnly: Boolean = false,
    )

    private class Pending(val token: String, val field: String, val via: String, val at: Long)

    private val mutableOffer = MutableStateFlow<Offer?>(null)
    val offer: StateFlow<Offer?> = mutableOffer.asStateFlow()
    private var page = 0L
    private var filling: CancellationSignal? = null
    private var fillingActivation: String? = null
    private var held: Cipher? = null
    internal var opening: LoginOpening? = null
        private set
    private var pending: Pending? = null
    private var lastReport: Pair<String, Long>? = null
    private val reports = ArrayDeque<Long>()
    private var recovering = false
    private var recoveryReport: (() -> Unit)? = null
    private var navigating = false
    private var holder: Any? = null
    private val main by lazy { android.os.Handler(android.os.Looper.getMainLooper()) }
    internal val saves = PageLoginSaves(isPrivate, committedUrl, SystemLoginSaveHost(context, tabId, ::count), ::visible)
    val saveAsk: StateFlow<PageLoginSaves.Ask?> get() = saves.ask

    @Volatile
    var shown: Boolean = false
        set(value) {
            field = value
            if (!value) {
                clear()
                saves.dropAsk()
            }
        }

    init {
        synchronized(live) { live[this] = Unit }
    }

    val holdsAuthorizedKey: Boolean get() = held != null || opening != null

    fun heard(data: String?, frameOrigin: String, isMainFrame: Boolean, reply: JavaScriptReplyProxy, view: Any): Boolean {
        if (saves.heard(data, frameOrigin, isMainFrame, view) { reply.postMessage(it) }) return true
        if (!LoginFields.isReport(data)) return false
        if (!isMainFrame) return true
        LoginFields.ack(data)?.let { ack ->
            acknowledged(ack)
            return true
        }
        if (data == LoginFields.HIDE) {
            if (mutableOffer.value?.reply === reply && filling == null) mutableOffer.value = null
            recoveryReport = null
            return true
        }
        val report = LoginFields.parse(data) ?: return true
        val origin = LoginFields.pageOrigin(committedUrl(), frameOrigin) ?: return true
        if (!visible(view)) return true
        if (filling != null) {
            lab("a field report during a fill was ignored")
            return true
        }
        val logins = store()
        if (!logins.switchedOn()) return true
        if (!accepts(report)) return true
        offerFor(logins, report, origin, reply, view, retry = true)
        return true
    }

    private fun offeredEntries(logins: LoginStore, origin: PageOrigin, usernameOnly: Boolean): List<LoginEntry> {
        val entries = LoginFields.offered(origin, logins.offers(origin))
        return if (usernameOnly) entries.filter { it.username.isNotEmpty() } else entries
    }

    private fun offerFor(logins: LoginStore, report: LoginFieldReport, origin: PageOrigin, reply: JavaScriptReplyProxy, view: Any, retry: Boolean) {
        if (!logins.ready()) return notReady(logins)
        val entries = offeredEntries(logins, origin, report.usernameOnly)
        lab("field focused (password ${report.password}, usernameOnly ${report.usernameOnly}): ${entries.size} login(s) for this exact origin")
        val activation = entries.firstOrNull()?.activation
        if (activation == null) {
            if (mutableOffer.value?.origin == origin) mutableOffer.value = null
            if (retry && logins.count == 0) recover(logins, report, origin, reply, view)
            return
        }
        mutableOffer.value = Offer(origin, entries.size, activation, report.token, report.field, reply, page, view, report.usernameOnly)
    }

    private fun recover(logins: LoginStore, report: LoginFieldReport, origin: PageOrigin, reply: JavaScriptReplyProxy, view: Any) {
        val at = page
        recoveryReport = {
            if (page == at && filling == null && visible(view) && PageOrigin.ofUrl(committedUrl()) == origin) offerFor(logins, report, origin, reply, view, retry = false)
        }
        if (recovering) return
        recovering = true
        Thread {
            logins.reconcile(countEvents = !isPrivate)
            main.post {
                recovering = false
                val latest = recoveryReport
                recoveryReport = null
                latest?.invoke()
            }
        }.start()
    }

    fun show(owner: Any) {
        holder = owner
        shown = true
    }

    fun hide(owner: Any) {
        if (holder !== owner) return
        holder = null
        shown = false
    }

    private fun visible(view: Any?): Boolean = shown && foreground && (view as? android.view.View)?.isShown == true

    private fun accepts(report: LoginFieldReport): Boolean {
        val now = clock()
        val key = report.token + report.field + report.password + report.usernameOnly
        val last = lastReport
        if (last != null && last.first == key && now - last.second < SAME_REPORT_MILLIS) return false
        while (reports.isNotEmpty() && now - reports.first() > WINDOW_MILLIS) reports.removeFirst()
        if (reports.size >= MOST_REPORTS) return false
        reports.addLast(now)
        lastReport = key to now
        return true
    }

    private fun notReady(logins: LoginStore) {
        clear()
        if (logins.switchedOn()) Thread { logins.reconcile(countEvents = !isPrivate) }.start()
    }

    fun navigated() {
        page++
        navigating = false
        clear()
    }

    @Volatile
    var listensForCommits: Boolean = false

    fun committed(view: Any?) {
        saves.dropAsk()
        saves.committed(view)
    }

    fun commitVisible(view: Any?) {
        if (!listensForCommits) committed(view)
    }

    fun documentStarted() {
        saves.documentStarted()
        if (!listensForCommits) saves.dropAsk()
    }

    fun finished(view: Any?) {
        saves.finished(view)
    }

    fun saveShown(ask: PageLoginSaves.Ask) = saves.shown(ask)

    fun answerSave(ask: PageLoginSaves.Ask, answer: SaveAnswer) = saves.answer(ask, answer)

    fun forget() {
        clear()
        saves.forget()
    }

    fun navigationEvent(started: Boolean) {
        if (started) {
            saves.documentStarted()
            saves.dropAsk()
            page++
            navigating = true
            clear()
            return
        }
        if (!navigating) return navigated()
        navigating = false
        val offer = mutableOffer.value
        if (offer != null && offer.page != page) clear()
    }

    fun clear() {
        recoveryReport = null
        filling?.cancel()
        filling = null
        fillingActivation = null
        dropKeys()
        mutableOffer.value = null
    }

    private fun dropKeys() {
        held = null
        opening?.drop()
        opening = null
    }

    private fun activationMoved(activation: String?) {
        if (activation != runCatching { store().activation }.getOrNull()) return
        if (activation == null || (filling != null && fillingActivation != activation)) {
            if (filling != null) lab("the logins changed during a fill; it was cancelled")
            clear()
        }
    }

    private fun current(offer: Offer, view: Any?): Boolean =
        visible(view) && mutableOffer.value === offer && offer.page == page && view === offer.view && PageOrigin.ofUrl(committedUrl()) == offer.origin

    fun fill(activity: Activity, view: Any?) {
        val offer = mutableOffer.value ?: return
        if (filling != null || !current(offer, view)) return
        val logins = store()
        if (!logins.ready()) return notReady(logins)
        val entries = offeredEntries(logins, offer.origin, offer.usernameOnly)
        val activation = entries.firstOrNull()?.activation ?: return clear()
        if (entries.any { it.activation != activation }) return clear()
        if (activation != offer.activation || entries.size != offer.count) {
            mutableOffer.value = Offer(offer.origin, entries.size, activation, offer.token, offer.field, offer.reply, offer.page, offer.view, offer.usernameOnly)
            lab("the logins changed after this offer; offering the current list instead")
            return
        }
        if (offer.usernameOnly) {
            val cancellation = CancellationSignal()
            filling = cancellation
            fillingActivation = activation
            choose(activity, offer, view, entries, cancellation)
            return
        }
        val cipher = try {
            logins.keys.decrypter(activation)
        } catch (invalidated: KeyPermanentlyInvalidatedException) {
            notReady(logins)
            SyncController.active?.refreshLogins(countEvents = !isPrivate)
            return
        } catch (other: Exception) {
            count(PendingCounts.AUTOFILL_AUTH_FAILED)
            return
        }
        val cancellation = CancellationSignal()
        filling = cancellation
        fillingActivation = activation
        authenticator.authenticate(activity, offer.origin.serialized, cipher, cancellation, succeeded = { authorized ->
            if (authorized == null || filling !== cancellation || cancellation.isCanceled || !current(offer, view)) {
                ended(cancellation, null)
            } else {
                held = authorized
                choose(activity, offer, view, entries, cancellation)
            }
        }, failed = { cancelled ->
            ended(cancellation, if (cancelled) PendingCounts.AUTOFILL_AUTH_CANCELLED else PendingCounts.AUTOFILL_AUTH_FAILED)
        })
    }

    private fun choose(activity: Activity, offer: Offer, view: Any?, entries: List<LoginEntry>, cancellation: CancellationSignal) {
        if (entries.size == 1) return put(offer, view, entries[0], cancellation, PendingCounts.AUTOFILL_FILLS_SUGGESTION)
        if (activity.isFinishing || activity.isDestroyed) return ended(cancellation, null)
        val dismiss = chooser.show(activity, offer.origin.serialized, entries, onPick = { entry ->
            put(offer, view, entry, cancellation, PendingCounts.AUTOFILL_FILLS_LIST)
        }, onDismiss = {
            if (filling === cancellation && opening == null) ended(cancellation, if (offer.usernameOnly) null else PendingCounts.AUTOFILL_AUTH_CANCELLED)
        })
        if (dismiss == null) return ended(cancellation, null)
        cancellation.setOnCancelListener { dismiss() }
    }

    private fun put(offer: Offer, view: Any?, entry: LoginEntry, cancellation: CancellationSignal, via: String) {
        if (offer.usernameOnly) {
            val logins = store()
            if (filling !== cancellation || cancellation.isCanceled || !current(offer, view) || !offer.origin.admits(entry.origin) || entry.activation != offer.activation || entry.username.isEmpty() || !logins.ready() || logins.activation != offer.activation) {
                return ended(cancellation, null)
            }
            val sent = runCatching { offer.reply.postMessage(LoginFields.fillUsername(offer.token, offer.field, entry.username)) }.isSuccess
            if (sent) {
                pending = Pending(offer.token, offer.field, via, clock())
                filling = null
                fillingActivation = null
                mutableOffer.value = null
                lab("username fill handed to the page's isolated world (${if (via == PendingCounts.AUTOFILL_FILLS_LIST) "picked" else "one login"})")
            } else {
                ended(cancellation, null)
            }
            return
        }
        if (opening != null) return
        val authorized = held
        if (authorized == null || !wanted(offer, view, entry, cancellation)) return ended(cancellation, null)
        cancellation.setOnCancelListener(null)
        val logins = store()
        val opens = LoginOpening(authorized)
        held = null
        opening = opens
        val told = AtomicBoolean()
        val failed = { if (told.compareAndSet(false, true)) main.post { if (wanted(offer, view, entry, cancellation)) fillFailed() } }
        val started = runCatching {
            worker {
                try {
                    opens.arrived(logins.open(entry, opens::takeKey, authorizedFor = offer.activation, countEvents = !isPrivate, broken = failed))
                } catch (error: Exception) {
                    lab("the store failed after opening: ${error.javaClass.simpleName}")
                    failed()
                    fetchAgain()
                } finally {
                    main.post { handOver(logins, opens, offer, view, entry, cancellation, via) }
                }
            }
        }
        started.exceptionOrNull()?.let { error ->
            lab("the login's worker didn't start: ${error.javaClass.simpleName}")
            fillFailed()
            fetchAgain()
            ended(cancellation, null)
        }
    }

    private fun wanted(offer: Offer, view: Any?, entry: LoginEntry, cancellation: CancellationSignal): Boolean =
        filling === cancellation && !cancellation.isCanceled && current(offer, view) && offer.origin.admits(entry.origin) && entry.activation == offer.activation

    private fun handOver(logins: LoginStore, opens: LoginOpening, offer: Offer, view: Any?, entry: LoginEntry, cancellation: CancellationSignal, via: String) {
        if (opening !== opens) return
        val opened = opens.login()?.takeIf { wanted(offer, view, entry, cancellation) }
        val sent = opened?.let { login ->
            logins.handOver(login) { password ->
                runCatching { offer.reply.postMessage(LoginFields.fill(offer.token, offer.field, entry.username, password)) }.isSuccess.takeIf { it }
            }
        }
        ended(cancellation, null)
        if (sent != true) return
        pending = Pending(offer.token, offer.field, via, clock())
        mutableOffer.value = null
        lab("fill handed to the page's isolated world (${if (via == PendingCounts.AUTOFILL_FILLS_LIST) "picked" else "one login"})")
    }

    private fun fetchAgain() {
        runCatching { SyncController.active?.refreshLogins(countEvents = !isPrivate) }
    }

    private fun fillFailed() {
        lab("the fill didn't work; the passwords are fetched again")
        runCatching { android.widget.Toast.makeText(context.applicationContext ?: context, R.string.ardia_logins_fill_failed, android.widget.Toast.LENGTH_LONG).show() }
    }

    private fun acknowledged(ack: LoginFillAck) {
        val waiting = pending ?: return
        if (clock() - waiting.at > PENDING_MILLIS) {
            pending = null
            return
        }
        if (waiting.token != ack.token || waiting.field != ack.field) return
        pending = null
        lab(if (ack.wrote) "the isolated world wrote the fields" else "the isolated world refused: the field changed")
        if (ack.wrote) count(waiting.via)
    }

    private fun ended(cancellation: CancellationSignal, counted: String?) {
        if (filling !== cancellation) return
        filling = null
        fillingActivation = null
        dropKeys()
        counted?.let(::count)
    }

    private fun count(field: String) {
        if (isPrivate) return
        val app = context.applicationContext ?: context
        val window = UsageConsent.window(app) ?: return
        Thread({ PendingCounts.add(app, field, window) }, "ardia-logins-count").start()
    }

    companion object {
        private const val SAME_REPORT_MILLIS = 500L
        private const val WINDOW_MILLIS = 10_000L
        private const val MOST_REPORTS = 20
        private const val PENDING_MILLIS = 10_000L
        private val live = WeakHashMap<PageLogins, Unit>()

        @Volatile
        var foreground: Boolean = true
            set(value) {
                field = value
                if (!value) clearAll()
            }

        fun clearAll() {
            val all = synchronized(live) { live.keys.toList() }
            all.forEach {
                it.clear()
                it.saves.dropAsk()
            }
        }

        private val mainLooper by lazy { android.os.Handler(android.os.Looper.getMainLooper()) }

        fun eligibilityChanged() {
            val all = synchronized(live) { live.keys.toList() }
            all.forEach { it.saves.recheck() }
        }

        fun eligibilityChangedSoon() {
            mainLooper.post { eligibilityChanged() }
        }

        fun activationChanged(activation: String?) {
            val all = synchronized(live) { live.keys.toList() }
            all.forEach { it.activationMoved(activation) }
        }
    }
}
