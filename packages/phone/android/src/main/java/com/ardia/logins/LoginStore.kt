package com.ardia.logins

import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import com.ardia.phone.PendingCounts
import com.ardia.phone.SyncOffer
import com.ardia.phone.UsageConsent
import com.ardia.sync.LoginConnection
import com.ardia.sync.LoginSink
import com.ardia.sync.PasswordKeyWrapper
import com.ardia.sync.SyncedLoginOwner
import com.ardia.sync.SyncedProfile
import com.ardia.sync.core.SyncKeys
import java.io.File
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.Executors
import java.util.concurrent.locks.ReentrantLock
import javax.crypto.Cipher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

class LoginStore(
    val files: LoginFiles,
    val keys: LoginKeyPairs,
    private val conditions: LoginConditions,
    private val counter: (field: String, window: Long?) -> Unit = { _, _ -> },
    private val window: () -> Long? = { null },
    private val lab: (String) -> Unit = {},
    private val random: SecureRandom = SecureRandom(),
    private val activationChanged: (String?) -> Unit = {},
    private val rebuild: (countEvents: Boolean) -> Unit = {},
    private val now: () -> Long = System::currentTimeMillis,
) : LoginSink {
    private class Published(val activation: String, val connection: String, val rows: Map<String, IndexRow>, val byOrigin: Map<PageOrigin, List<LoginEntry>>)

    private class Stored(val binding: StoredBinding, val state: StateFile?, val rows: List<IndexRow>? = null)

    private class View(val eligible: EligibleLogins, val wrapper: PasswordKeyWrapper)

    private val lock = ReentrantLock()
    private val gate = ReentrantLock()
    private var generation = 0L
    private val queuedCounts = ArrayList<Pair<String, Long?>>()
    private var announce = false
    private var announced: String? = null
    private var committed: Pair<StateFile, List<IndexRow>>? = null
    private var lastRebuild: Long? = null
    private var rebuildAsked: Boolean? = null
    private var rebuildPending = false
    private var unproven: String? = null

    val lockWaiters: Boolean get() = lock.hasQueuedThreads() || gate.hasQueuedThreads()

    @Volatile
    private var session: LoginConnection? = null

    @Volatile
    private var confirmed = false

    @Volatile
    private var transitions = 0L

    @Volatile
    private var published: Published? = null

    @Volatile
    var revokeFailed: Boolean = false
        private set

    val count: Int get() = published?.rows?.size ?: 0

    val lockHeld: Boolean get() = lock.isLocked

    val activation: String? get() = published?.activation

    val connection: LoginConnection? get() = session

    fun offers(page: PageOrigin): List<LoginEntry> = published?.byOrigin?.get(page).orEmpty()

    fun seals(page: PageOrigin, owner: String): List<StoredSeal>? = published?.let { now -> now.byOrigin[page].orEmpty().filter { it.owner == owner }.mapNotNull { entry -> now.rows[entry.id]?.let { StoredSeal(it.username, it.sealed) } } }

    fun switchedOn(): Boolean = runCatching { conditions.switchedOn() }.getOrDefault(false)

    fun ready(): Boolean = runCatching { conditions.switchedOn() && conditions.capable() == Readiness.READY && conditions.lock() == Readiness.READY }.getOrDefault(false)

    override fun transition(): Long = transitions

    override fun endConnection(after: Long?): Long? = locked {
        if (after != null && after != transitions) {
            lab("a transition begun before a newer one was refused")
            return@locked null
        }
        gated {
            transitions += 1
            session = null
        }
        confirmed = true
        revokeLocked("connection none")
        transitions
    }

    override fun session(connection: LoginConnection): Boolean = locked {
        if (connection.transition != transitions) {
            lab("session refused: a newer transition began")
            return@locked false
        }
        gated { session = connection }
        confirmed = true
        settleLocked(null)
    }

    override fun revoke(): Boolean = locked { revokeLocked("asked") }

    fun reconcile(countEvents: Boolean = true): Boolean = locked { settleLocked(null, countEvents) }

    override fun mirror(connection: LoginConnection, owners: List<SyncedLoginOwner>?, truncated: Boolean, profiles: List<SyncedProfile>, current: Boolean, wrapper: PasswordKeyWrapper, countEvents: Boolean) {
        val captured = locked { generation }
        val view = if (current && owners != null) View(LoginRows.eligible(owners, profiles, truncated), wrapper) else null
        locked {
            if (session != connection) return@locked
            if (generation != captured) {
                lab("pass dropped: a revoke ran while it read the view")
                return@locked
            }
            settleLocked(view, countEvents)
            Unit
        }
    }

    private inline fun <T> gated(body: () -> T): T {
        gate.lock()
        try {
            return body()
        } finally {
            gate.unlock()
        }
    }

    private inline fun <T> locked(body: () -> T): T {
        check(!gate.isHeldByCurrentThread) { "the store's lock is taken before the gate, never after it" }
        lock.lock()
        val result = try {
            body()
        } finally {
            release()
        }
        return result
    }

    private fun release() {
        if (lock.holdCount > 1) {
            lock.unlock()
            return
        }
        val counts = ArrayList(queuedCounts)
        queuedCounts.clear()
        val now = published?.activation
        val moved = now != announced
        announced = now
        val tell = announce || moved
        announce = false
        val rebuilding = rebuildAsked
        rebuildAsked = null
        lock.unlock()
        for ((field, at) in counts) counter(field, at)
        if (tell) changed()
        if (moved) activationChanged(now)
        rebuilding?.let(rebuild)
    }

    private fun count(field: String) {
        queuedCounts += field to runCatching(window).getOrNull()
    }

    fun <T> handOver(opened: OpenedLogin, deliver: (CharArray) -> T?): T? {
        val password = opened.take() ?: return null
        try {
            return gated {
                val now = published
                if (now == null || now.activation != opened.activation || now.connection != opened.connection || session?.id != opened.connection) return@gated null
                if (now.rows[opened.row.id] != opened.row || !switchedOn()) return@gated null
                deliver(password).also { if (it != null && unproven == opened.activation) unproven = null }
            }
        } finally {
            password.fill('\u0000')
        }
    }

    fun open(entry: LoginEntry, authorizedKey: () -> Cipher?, authorizedFor: String = entry.activation, countEvents: Boolean = true, broken: () -> Unit = {}): OpenedLogin? = locked {
        try {
            openHeld(entry, authorizedKey, authorizedFor, countEvents, broken)
        } catch (error: Exception) {
            if (countEvents && queuedCounts.none { it.first == PendingCounts.PASSWORDS_OPEN_FAILED }) count(PendingCounts.PASSWORDS_OPEN_FAILED)
            rebuildAsked = countEvents
            lab("the login didn't open: ${error.javaClass.simpleName}")
            broken()
            null
        }
    }

    private fun openHeld(entry: LoginEntry, authorizedKey: () -> Cipher?, authorizedFor: String, countEvents: Boolean, broken: () -> Unit): OpenedLogin? = locked {
        val authorized = authorizedKey() ?: return@locked null
        val now = published ?: return@locked null
        val connection = session ?: return@locked null
        if (authorizedFor != entry.activation) return@locked null
        if (now.activation != entry.activation || now.connection != connection.id || !ready()) return@locked null
        val row = now.rows[entry.id] ?: return@locked null
        if (row.origin != entry.origin.serialized || row.username != entry.username) return@locked null
        val fail = { why: String ->
            if (countEvents) count(PendingCounts.PASSWORDS_OPEN_FAILED)
            brokenLocked(entry.activation, why, countEvents)
            broken()
            null
        }
        val state = when (val read = files.readState()) {
            is Read.Present -> read.value
            Read.Unreadable -> return@locked null
            Read.Absent, Read.Malformed -> return@locked fail("the state file is gone or malformed")
        }
        if (state.activation != entry.activation || state.connection != connection.id) return@locked fail("the state file names another activation")
        val key = (files.readKey() as? Read.Present)?.value ?: return@locked fail("the key file is gone or unreadable")
        if (key.activation != entry.activation || key.connection != connection.id) return@locked fail("the key file belongs to another activation")
        val wrapped = runCatching { Base64.getDecoder().decode(key.wrapped) }.getOrNull() ?: return@locked fail("the wrapped key isn't Base64")
        val unwrapped = try {
            authorized.doFinal(wrapped)
        } catch (error: Exception) {
            if (needsTheUserAgain(error)) {
                lab("the authorized key needs the user again; nothing changes")
                return@locked null
            }
            return@locked fail("the authorized key didn't unwrap this activation's password key")
        }
        try {
            if (unwrapped.size != SyncKeys.PASSWORD_KEY_BYTES + SyncKeys.BINDING_BYTES) return@locked fail("the unwrapped key has the wrong size")
            val bound = unwrapped.copyOfRange(SyncKeys.PASSWORD_KEY_BYTES, unwrapped.size)
            if (!MessageDigest.isEqual(bound, LoginRows.binding(entry.activation, connection.id))) return@locked fail("the unwrapped key is bound elsewhere")
            val passwordKey = unwrapped.copyOfRange(0, SyncKeys.PASSWORD_KEY_BYTES)
            try {
                val password = try {
                    SyncKeys.openPasswordWith(passwordKey, row.sealed, row.origin, row.username)
                } catch (error: SyncKeys.Failure) {
                    return@locked fail("the selected login didn't open")
                }
                if (password.isEmpty()) null else OpenedLogin(entry.activation, connection.id, row, password)
            } finally {
                passwordKey.fill(0)
            }
        } finally {
            unwrapped.fill(0)
        }
    }

    private fun brokenLocked(activation: String, why: String, countEvents: Boolean) {
        val at = now()
        val last = lastRebuild
        if (activation == gated { unproven } && last != null && at - last < REBUILD_BACKOFF_MILLIS) {
            lab("$why; this activation came from a rebuild that never filled, so not again until the backoff ends")
            return
        }
        lastRebuild = at
        rebuildPending = true
        lab("$why; revoking so the same view activates again")
        revokeLocked("the activation didn't open", countEvents)
        rebuildAsked = countEvents
    }

    private fun settleLocked(view: View?, countEvents: Boolean = true): Boolean {
        var revoked = false
        repeat(3) {
            val stored = storedLocked()
            val capable = runCatching { conditions.capable() }.getOrDefault(Readiness.UNKNOWN)
            val lockReadiness = runCatching { conditions.lock() }.getOrDefault(Readiness.UNKNOWN)
            val decision = LoginRules.decide(
                LoginInputs(
                    confirmed = confirmed,
                    connected = session != null,
                    stored = stored.binding,
                    leftovers = if (stored.binding == StoredBinding.NONE) leftoversLocked() else false,
                    switchOn = runCatching { conditions.switchedOn() }.getOrDefault(false),
                    capable = capable,
                    lock = lockReadiness,
                    key = stored.state?.let { keys.state(it.activation) } ?: Readiness.UNKNOWN,
                    view = when {
                        view == null -> ViewState.UNREAD
                        stored.binding == StoredBinding.BOUND_HERE && stored.state?.digest == view.eligible.digest -> ViewState.SAME
                        else -> ViewState.CHANGED
                    },
                ),
            )
            when (decision) {
                Decision.REVOKE -> {
                    if (revoked || !revokeLocked(why(stored, capable, lockReadiness), countEvents)) return false
                    revoked = true
                }
                Decision.HOLD -> {
                    val rows = stored.rows
                    if (stored.binding == StoredBinding.BOUND_HERE && rows != null && capable == Readiness.READY && lockReadiness == Readiness.READY) {
                        publishFromDiskLocked(stored.state!!, rows)
                    } else {
                        gated { published = null }
                    }
                    return published != null
                }
                Decision.ACTIVATE -> return view != null && activateLocked(view, countEvents)
            }
        }
        return false
    }

    private fun why(stored: Stored, capable: Readiness, lock: Readiness): String = when {
        session == null -> "connection none"
        stored.binding == StoredBinding.BOUND_ELSEWHERE -> "another connection"
        stored.binding == StoredBinding.DAMAGED -> "the stored set is damaged"
        !runCatching { conditions.switchedOn() }.getOrDefault(false) -> "switch off"
        capable == Readiness.NOT_READY -> "not supported"
        lock == Readiness.NOT_READY -> "no screen lock"
        stored.binding == StoredBinding.BOUND_HERE -> "key gone"
        else -> "leftovers"
    }

    private fun leftoversLocked(): Boolean? {
        val onDisk = files.leftovers() ?: return null
        val aliases = keys.activations() ?: return null
        return onDisk || aliases.isNotEmpty()
    }

    private fun storedLocked(): Stored {
        val connection = session ?: return Stored(StoredBinding.NONE, null)
        return when (val read = files.readState()) {
            Read.Absent, Read.Malformed -> Stored(StoredBinding.NONE, null)
            Read.Unreadable -> Stored(StoredBinding.UNREADABLE, null)
            is Read.Present -> {
                val state = read.value
                when {
                    state.format != FORMAT || !LoginRows.isActivation(state.activation) -> Stored(StoredBinding.NONE, null)
                    state.connection != connection.id -> Stored(StoredBinding.BOUND_ELSEWHERE, state)
                    else -> committedLocked(state)
                }
            }
        }
    }

    private fun committedLocked(state: StateFile): Stored {
        committed?.let { (known, rows) -> if (known == state) return Stored(StoredBinding.BOUND_HERE, state, rows) }
        val index = when (val read = files.readIndex()) {
            is Read.Present -> read.value
            Read.Unreadable -> return Stored(StoredBinding.UNREADABLE, state)
            else -> null
        }
        val key = when (val read = files.readKey()) {
            is Read.Present -> read.value
            Read.Unreadable -> return Stored(StoredBinding.UNREADABLE, state)
            else -> null
        }
        val problem = when {
            index == null -> "the index is missing or malformed"
            key == null -> "the key file is missing or malformed"
            index.activation != state.activation || index.connection != state.connection -> "the index belongs to another activation"
            key.activation != state.activation || key.connection != state.connection -> "the key file belongs to another activation"
            !wellFormedWrap(key.wrapped) -> "the wrapped key is malformed"
            !LoginRows.within(index.rows) || LoginRows.digest(index.rows) != state.digest -> "the index doesn't match its state"
            else -> null
        }
        if (problem != null) {
            lab("$problem; revoking so the next view activates again")
            return Stored(StoredBinding.DAMAGED, state)
        }
        committed = state to index!!.rows
        return Stored(StoredBinding.BOUND_HERE, state, index.rows)
    }

    private fun wellFormedWrap(wrapped: String): Boolean = runCatching { Base64.getDecoder().decode(wrapped).size == WRAPPED_BYTES }.getOrDefault(false)

    private fun publishFromDiskLocked(state: StateFile, rows: List<IndexRow>) {
        val now = published
        if (now != null && now.activation == state.activation && now.connection == state.connection) return
        publishLocked(state.activation, state.connection, rows)
    }

    private fun publishLocked(activation: String, connection: String, indexed: List<IndexRow>) {
        val rows = indexed.filter { SyncKeys.isPasswordEnvelope(it.sealed) }
        if (rows.size < indexed.size) lab("${indexed.size - rows.size} row(s) with a malformed seal are indexed but not offered")
        val byOrigin = HashMap<PageOrigin, MutableList<LoginEntry>>()
        for (row in rows) {
            val origin = LoginOrigin.parse(row.origin) ?: continue
            byOrigin.getOrPut(PageOrigin(origin.host, origin.port)) { ArrayList() } += LoginEntry(row.id, row.owner, origin, row.username, row.profile, activation)
        }
        val next = Published(activation, connection, rows.associateBy { it.id }, byOrigin)
        gated { published = next }
    }

    private fun activateLocked(view: View, countEvents: Boolean): Boolean {
        val connection = session ?: return false
        if (!revokeLocked("new activation", countEvents)) return false
        val activation = newActivation()
        val failed = { step: String ->
            if (countEvents) count(PendingCounts.PASSWORDS_STORE_FAILED)
            lab("activation failed at $step; nothing is fillable until the next pass")
            revokeLocked("activation failed", countEvents)
            false
        }
        val public = keys.create(activation) ?: return failed("key pair")
        val wrapped = view.wrapper.wrap(public, LoginRows.binding(activation, connection.id)) ?: return failed("wrap")
        if (!files.writeKey(KeyFile(activation = activation, connection = connection.id, wrapped = Base64.getEncoder().encodeToString(wrapped)))) return failed("key file")
        val rows = view.eligible.rows
        if (!files.writeIndex(IndexFile(activation = activation, connection = connection.id, rows = rows))) return failed("index file")
        val state = StateFile(activation = activation, connection = connection.id, serial = connection.transition, digest = view.eligible.digest)
        if (!files.writeState(state)) return failed("state file")
        committed = state to rows
        if (rebuildPending) {
            gated { unproven = activation }
            rebuildPending = false
        }
        publishLocked(activation, connection.id, rows)
        lab("activated ${rows.size} login(s)${if (view.eligible.truncated) " (the view was truncated)" else ""}")
        return true
    }

    private fun revokeLocked(why: String, countEvents: Boolean = true): Boolean {
        generation += 1
        committed = null
        gated { published = null }
        val activations = keys.activations()
        if (activations != null && activations.isEmpty() && files.leftovers() == false) {
            if (revokeFailed) announce = true
            revokeFailed = false
            return true
        }
        val wasFailed = revokeFailed
        var ok = activations != null
        for (activation in activations.orEmpty()) ok = keys.delete(activation) && ok
        ok = files.deleteAll() && ok
        revokeFailed = !ok
        if (ok || !wasFailed) {
            announce = true
            if (!ok && countEvents) count(PendingCounts.PASSWORDS_STORE_FAILED)
            lab("revoked ($why): ${if (ok) "key pair and files gone" else "FAILED, something is still on this phone"}")
        }
        return ok
    }

    private fun newActivation(): String = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(16).also(random::nextBytes))

    companion object {
        private const val WRAPPED_BYTES = 256
        private const val KEY_USER_NOT_AUTHENTICATED = -26

        fun needsTheUserAgain(error: Throwable): Boolean = generateSequence(error) { it.cause }.take(8).any { cause ->
            when (cause.javaClass.name) {
                "android.security.keystore.UserNotAuthenticatedException", "android.security.keystore.KeyPermanentlyInvalidatedException" -> true
                "android.security.KeyStoreException" -> keystoreWantsTheUser(cause)
                else -> false
            }
        }

        private fun keystoreWantsTheUser(error: Throwable): Boolean {
            if (android.os.Build.VERSION.SDK_INT >= 33 && error is android.security.KeyStoreException) return error.requiresUserAuthentication()
            val code = runCatching { error.javaClass.getMethod("getErrorCode").invoke(error) as? Int }.getOrNull()
            return code == KEY_USER_NOT_AUTHENTICATED || error.message?.contains("not authenticated", ignoreCase = true) == true
        }
        const val REBUILD_BACKOFF_MILLIS = 10L * 60 * 1000
        private val version = MutableStateFlow(0L)

        val changes: StateFlow<Long> = version.asStateFlow()

        fun changed() {
            version.value = version.value + 1
        }

        fun directory(context: Context): File = File((context.applicationContext ?: context).noBackupFilesDir, "Logins")

        private const val PREFERENCES = "ardia-logins"
        private const val SWITCH = "fill"
        const val CLEANUP_FAILS_MARKER = "logins-cleanup-fails"

        @Volatile
        private var switch: LoginSwitch? = null

        private fun switch(context: Context): LoginSwitch = switch ?: synchronized(this) {
            switch ?: run {
                val preferences = (context.applicationContext ?: context).getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)
                LoginSwitch({ preferences.getBoolean(SWITCH, false) }, { on -> preferences.edit().putBoolean(SWITCH, on).commit() }).also { switch = it }
            }
        }

        fun switchedOn(context: Context): Boolean = switch(context).on()

        fun switchOn(context: Context, on: Boolean): Boolean = switch(context).set(on)

        fun offUnsaved(context: Context): Boolean = switch(context).offUnsaved

        fun retryUnsavedOff(context: Context): Boolean = switch(context).retry()

        fun deviceSecure(context: Context): Boolean =
            (context.applicationContext ?: context).getSystemService(KeyguardManager::class.java)?.isDeviceSecure == true

        fun readinessOf(secure: Boolean, answer: Int?): Readiness = when {
            !secure -> Readiness.NOT_READY
            answer == BiometricManager.BIOMETRIC_SUCCESS -> Readiness.READY
            answer == null || answer == BiometricManager.BIOMETRIC_ERROR_HW_UNAVAILABLE -> Readiness.UNKNOWN
            else -> Readiness.NOT_READY
        }

        private fun biometricAnswer(context: Context): Int? {
            val biometrics = (context.applicationContext ?: context).getSystemService(BiometricManager::class.java) ?: return null
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) biometrics.canAuthenticate(KeystoreLoginKeys.AUTHENTICATORS) else @Suppress("DEPRECATION") biometrics.canAuthenticate()
        }

        fun lock(context: Context): Readiness = try {
            readinessOf(deviceSecure(context), biometricAnswer(context))
        } catch (error: Exception) {
            Readiness.UNKNOWN
        }

        fun canProve(context: Context): Boolean = lock(context) == Readiness.READY

        fun isolatedWorldsProbe(): Boolean? =
            runCatching { androidx.webkit.WebViewFeature.isFeatureSupported(androidx.webkit.WebViewFeature.JS_INJECTION_IN_FRAME_AND_WORLD) }.getOrNull()

        fun isolatedWorldsSupported(): Boolean = isolatedWorldsProbe() == true

        fun supported(context: Context): Boolean = SyncOffer.isOffered && isolatedWorldsSupported()

        fun lockReady(context: Context): Boolean = canProve(context)

        @Volatile
        private var shared: LoginStore? = null

        private val background = Executors.newSingleThreadExecutor { runnable -> Thread(runnable, "ardia-logins-counts").apply { isDaemon = true } }

        fun shared(context: Context): LoginStore = shared ?: synchronized(this) {
            shared ?: run {
                val app = context.applicationContext ?: context
                val main = Handler(Looper.getMainLooper())
                val conditions = DeviceConditions(
                    switch = { switchedOn(app) },
                    offered = { SyncOffer.isOffered },
                    worlds = ::isolatedWorldsProbe,
                    secure = { deviceSecure(app) },
                    answer = { biometricAnswer(app) },
                )
                val files = if (com.ardia.phone.PhoneLab.isOn) {
                    val marker = File(app.getExternalFilesDir(null), CLEANUP_FAILS_MARKER)
                    object : LoginFiles(directory(app)) {
                        override fun delete(file: File): Boolean = if (marker.exists()) false else super.delete(file)
                    }
                } else {
                    LoginFiles(directory(app))
                }
                LoginStore(
                    files,
                    KeystoreLoginKeys(),
                    conditions,
                    counter = { field, window -> background.execute { PendingCounts.add(app, field, window) } },
                    window = { UsageConsent.window(app) },
                    lab = { line -> if (com.ardia.phone.PhoneLab.isOn) android.util.Log.i("PAGELAB", "PAGELAB logins $line") },
                    activationChanged = { activation -> main.post { PageLogins.activationChanged(activation) } },
                    rebuild = { countEvents -> com.ardia.sync.SyncController.active?.refreshLogins(countEvents) },
                ).also { shared = it }
            }
        }
    }
}
