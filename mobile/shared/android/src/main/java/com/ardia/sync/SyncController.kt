package com.ardia.sync

import android.content.Context
import java.io.File
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

interface SyncControllerOwner {
    val syncController: SyncController

    val isSyncReady: Boolean get() = true
}

class SyncController(
    private val makeDevice: () -> SyncDevice,
    private val timers: SyncTimers = SystemSyncTimers(),
    private val background: SyncBackgroundScheduler = SyncBackgroundScheduler.none,
    executor: Executor? = null,
    private val idleThreadMs: Long = IDLE_THREAD_MS,
    private val logins: LoginSink = LoginSink.none,
    private val loginsMoved: () -> Unit = {},
) {
    constructor(
        device: SyncDevice,
        timers: SyncTimers = SystemSyncTimers(),
        background: SyncBackgroundScheduler = SyncBackgroundScheduler.none,
        executor: Executor? = null,
    ) : this({ device }, timers, background, executor)

    private val ownedThread: ThreadPoolExecutor? = if (executor == null) {
        ThreadPoolExecutor(1, 1, idleThreadMs, TimeUnit.MILLISECONDS, LinkedBlockingQueue()) { work -> Thread(work, THREAD_NAME).apply { isDaemon = true } }
            .apply { allowCoreThreadTimeOut(true) }
    } else {
        null
    }
    private val executor: Executor = executor ?: Executor { work ->
        ownedThread!!.execute {
            try {
                work.run()
            } finally {
                ownedThread.allowCoreThreadTimeOut(made?.isRunning != true)
            }
        }
    }
    private val lock = Any()
    private val cycleQueued = AtomicBoolean(false)
    private val cycleToken = AtomicLong(0)
    private val cycleCount = CycleCount()

    @Volatile
    private var closed = false

    @Volatile private var inForeground = false
    @Volatile private var backgrounded = false

    @Volatile
    var isCycleRunning: Boolean = false
        private set

    @Volatile
    private var made: SyncDevice? = null
    private val announced = HashSet<String>()
    private var backgroundWanted: Boolean? = null

    private var base = SyncState()
    private var cycling = false
    private var updatingShown = false
    private var loopWanted = false
    private var loopTimer: SyncCancellable? = null
    private var loopGeneration = 0L
    private var debounce: SyncCancellable? = null
    private var debounceGeneration = 0L
    private var retired: CountDownLatch? = null

    private val mutableState = MutableStateFlow(SyncState())
    private val mutableSnapshot = MutableStateFlow(SyncSnapshot.empty)
    private val mutableSelectedProfile = MutableStateFlow<SyncedProfile?>(null)
    private val mutableReceivers = MutableStateFlow<List<SyncedDevice>>(emptyList())
    private val mutableIncoming = MutableStateFlow<List<ReceivedTab>>(emptyList())

    val state: StateFlow<SyncState> = mutableState.asStateFlow()
    val snapshot: StateFlow<SyncSnapshot> = mutableSnapshot.asStateFlow()
    val selectedProfile: StateFlow<SyncedProfile?> = mutableSelectedProfile.asStateFlow()
    val receivers: StateFlow<List<SyncedDevice>> = mutableReceivers.asStateFlow()
    val incoming: StateFlow<List<ReceivedTab>> = mutableIncoming.asStateFlow()

    @Volatile
    var source: LocalBrowsingSource? = null
        set(value) {
            field = value
            submit { device.source = value }
        }

    init {
        active = this
        submit { publish() }
    }

    private val device: SyncDevice
        get() = made ?: makeDevice().also { created ->
            created.source = source
            made = created
        }

    fun start() = submit {
        device.start()
        publish()
        updateBackground()
        requestCycle()
    }

    fun appForegrounded() {
        synchronized(lock) { inForeground = true }
        backgrounded = false
        submit(::resumeInForeground)
    }

    private fun resumeInForeground() {
        val current = device
        current.becameActive()
        publish()
        updateBackground()
        if (synchronized(lock) { inForeground } && !current.isDemo && current.isEnabled && current.isRunning) {
            startLoop()
            requestCycle()
        }
    }

    fun appBackgrounded() {
        synchronized(lock) { inForeground = false; stopLoopLocked() }
        backgrounded = true
        val editWaiting = cancelDebounce()
        submit {
            val current = device
            current.resignedActive()
            publish()
            updateBackground()
            if (editWaiting || current.hasUnsentChanges) flushInBackground(current)
        }
    }

    fun localDidChange() {
        val current = made ?: return
        if (current.isDemo || !current.isEnabled) return
        current.localDidChange()
        if (!backgrounded) return scheduleDebounce()
        cancelDebounce()
        submit { if (backgrounded) flushInBackground(device) }
    }

    private fun flushInBackground(current: SyncDevice) {
        if (current.isDemo || !current.isEnabled || !current.isRunning) return
        runCatching { background.flushSoon() }
        cycle()
        if (current.phase == SyncPhase.Updated && !current.hasUnsentChanges) runCatching { background.flushDone() }
    }

    suspend fun syncNow() = onSyncThread { cycle() }

    suspend fun connect(phrase: String, pick: SyncFolderPick): ConnectResult =
        onSyncThread { current -> connected(current, phrase, pick) }

    private fun connected(current: SyncDevice, phrase: String, pick: SyncFolderPick): ConnectResult {
        val result = current.connect(phrase, pick)
        current.loginSession()?.let { session -> runCatching { logins.session(session) } }
        publish()
        updateBackground()
        if (result == ConnectResult.Connected && !current.isDemo && current.isEnabled && current.isRunning) {
            startLoop()
            requestCycle()
        }
        return result
    }

    suspend fun changeFolder(pick: SyncFolderPick): ConnectResult =
        onSyncThread { current -> folderChanged(current, pick) }

    private fun folderChanged(current: SyncDevice, pick: SyncFolderPick): ConnectResult {
        val result = current.changeFolder(pick)
        current.loginSession()?.let { session -> runCatching { logins.session(session) } }
        publish()
        if (!current.isDemo && current.isEnabled && current.isRunning) {
            if (result == ConnectResult.Connected) startLoop()
            requestCycle()
        }
        return result
    }

    suspend fun stopSyncing(): Unit = withContext(NonCancellable) {
        made?.requestStop()
        withContext(Dispatchers.IO) { runCatching { logins.endConnection() } }
        stopLoop()
        cancelDebounce()
        onSyncThread { current ->
            current.stopSyncing()
            announced.clear()
            mutableIncoming.value = emptyList()
            publish()
            updateBackground()
        }
        Unit
    }

    suspend fun acknowledgeReset() {
        onSyncThread { current -> resetAcknowledged(current) }
    }

    private fun resetAcknowledged(current: SyncDevice) {
        current.acknowledgeReset()
        publish()
        updateBackground()
    }

    suspend fun send(
        url: String,
        title: String,
        to: SyncedDevice,
        profileSyncId: String? = null,
        key: String = UUID.randomUUID().toString(),
        fromPrivateTab: Boolean = false,
    ): Boolean = onSyncThread { current ->
        val sent = current.send(url, title, to, profileSyncId, key, fromPrivateTab)
        if (sent) requestCycle()
        sent
    }

    suspend fun sendState(key: String): String? = onSyncThread { current ->
        current.sendState(key)
    }

    internal fun shareObservation(): Pair<SyncState, SyncSnapshot> = synchronized(lock) {
        state.value to snapshot.value
    }

    suspend fun pinToMac(url: String, title: String, profileSyncId: String? = null, fromPrivateTab: Boolean = false): Boolean = onSyncThread { current ->
        val pinned = current.addBookmark(url, title, profileSyncId, fromPrivateTab)
        if (pinned) requestCycle()
        pinned
    }

    suspend fun backgroundCycle(): Boolean = onSyncThread(onCancel = SyncDevice::cancelCoordination) { current ->
        val updated = running { current.backgroundCycle() }
        announce(current.takeReceived())
        publish()
        updateBackground()
        updated
    }

    fun setDeviceName(name: String) = submit {
        val current = device
        val before = current.deviceName
        current.deviceName = name
        publish()
        if (current.deviceName != before && current.isEnabled && !current.isDemo) scheduleDebounce()
    }

    fun refreshLogins(countEvents: Boolean = true) = submit { device.refreshLogins(countEvents) }

    val savesLogins: Boolean get() = made?.let { !it.isDemo && it.isEnabled && it.isRunning } == true

    fun isCurrent(prepared: PreparedLogin): Boolean = !closed && made?.let { runCatching { it.isCurrent(prepared) }.getOrDefault(false) } == true

    fun prepareLogin(origin: String, username: String, password: CharArray, tab: () -> TabProfile?, done: (PreparedLogin?) -> Unit) =
        SyncLoginWork.prepare(made?.takeIf { !closed && !it.isDemo && it.isEnabled }, origin, username, password, tab, done)

    fun saveLogin(origin: String, username: String, prepared: PreparedLogin, done: (Boolean?) -> Unit) {
        val task = Runnable {
            val queued = if (closed) null else runCatching { device.saveLogin(origin, username, prepared) }.getOrDefault(false)
            if (queued != true) return@Runnable done(queued)
            val before = cycleCount.now()
            requestCycle()
            SyncLoginWork.confirm(cycleCount, before, { closed }, { snapshot.value.holdsLogin(prepared, origin, username) }, done)
        }
        try {
            executor.execute(task)
        } catch (shutDown: RejectedExecutionException) {
            done(null)
        }
    }

    fun selectProfile(profileSyncId: String?, sequence: Int? = null) = submit {
        if (sequence != null && sequence < state.value.selectionSequence) return@submit
        device.selectedProfileId = profileSyncId
        publish(sequence)
    }

    fun check(phrase: String): PhraseCheck = SyncJoin.check(phrase)

    fun receivers(profileSyncId: String?): List<SyncedDevice> =
        snapshot.value.devicesThatReceiveTabs(profileSyncId ?: state.value.selectedProfileId)

    fun clearIncoming() {
        mutableIncoming.value = emptyList()
    }

    fun close() {
        retire()
    }

    fun closeAndWait(timeoutMillis: Long): Boolean = retire().await(timeoutMillis, TimeUnit.MILLISECONDS)

    private fun retire(): CountDownLatch = synchronized(lock) {
        retired?.let { return it }
        val done = CountDownLatch(1)
        retired = done
        stopLoop()
        cancelDebounce()
        try {
            executor.execute {
                try {
                    if (!closed) runCatching { made?.close() }
                } finally {
                    closed = true
                    done.countDown()
                }
            }
        } catch (shutDown: RejectedExecutionException) {
            closed = true
            done.countDown()
        }
        if (active === this) active = null
        ownedThread?.shutdown()
        (timers as? SystemSyncTimers)?.shutdown()
        done
    }

    private fun cycle() = try {
        cycleOnce()
    } finally {
        cycleCount.ended()
    }

    private fun cycleOnce() {
        cancelDebounce()
        val current = device
        if (current.isDemo || !current.isEnabled || !current.isRunning) {
            publish()
            rescheduleLoop()
            return
        }
        val token = cycleToken.incrementAndGet()
        synchronized(lock) {
            cycling = true
            emit()
        }
        val slow = timers.after(SLOW_CYCLE_MS) { showUpdating(token) }
        try {
            running { current.syncNow() }
            announce(current.takeReceived())
        } finally {
            slow.cancel()
            synchronized(lock) {
                cycling = false
                updatingShown = false
            }
            if (current.isEnabled) rescheduleLoop() else stopLoop()
            publish()
            updateBackground()
        }
    }

    private inline fun <T> running(work: () -> T): T {
        isCycleRunning = true
        try {
            return work()
        } finally {
            isCycleRunning = false
        }
    }

    private fun requestCycle() {
        if (closed) return
        if (cycleQueued.compareAndSet(false, true)) {
            submit {
                cycleQueued.set(false)
                cycle()
            }
        }
    }

    private fun showUpdating(token: Long) {
        synchronized(lock) {
            if (!cycling || cycleToken.get() != token || base.phase != SyncPhase.Updated) return
            updatingShown = true
            emit()
        }
    }

    private fun publish(selectionSequence: Int? = null) {
        val current = device
        val fresh = current.snapshot
        val selected = current.selectedProfileId
        val skippedOversized = current.skippedOversized
        synchronized(lock) {
            base = current.toSyncState(selected, skippedOversized, timers, selectionSequence ?: base.selectionSequence)
            mutableSnapshot.value = fresh
            emit()
        }
        mutableSelectedProfile.value = if (fresh.profiles.isEmpty()) null else fresh.profile(selected)
        mutableReceivers.value = fresh.devicesThatReceiveTabs(selected)
        runCatching(loginsMoved)
    }

    private fun emit() {
        mutableState.value = base.forDisplay(updatingShown, cycling, timers)
    }

    private fun announce(tabs: List<ReceivedTab>) {
        val fresh = tabs.filter { announced.add(it.key) }
        if (fresh.isNotEmpty()) mutableIncoming.value = fresh
    }

    private fun updateBackground() {
        val current = device
        val wanted = current.wantsBackgroundRefresh && !current.isDemo
        if (wanted == backgroundWanted) return
        backgroundWanted = wanted
        runCatching { background.update(wanted) }
    }

    private fun startLoop() = synchronized(lock) {
        if (!inForeground) return
        loopWanted = true
        if (loopTimer == null) loopTimer = loopAfterInterval()
    }

    private fun rescheduleLoop() = synchronized(lock) {
        if (!loopWanted) return
        loopTimer?.cancel()
        loopTimer = loopAfterInterval()
    }

    private fun stopLoop() = synchronized(lock) { stopLoopLocked() }

    private fun stopLoopLocked() {
        loopWanted = false
        loopGeneration++
        loopTimer?.cancel()
        loopTimer = null
    }

    private fun loopAfterInterval(): SyncCancellable {
        val generation = ++loopGeneration
        return timers.after(CYCLE_INTERVAL_MS) {
            val mine = synchronized(lock) {
                (loopWanted && loopGeneration == generation).also { if (it) loopTimer = null }
            }
            if (mine) requestCycle()
        }
    }

    private fun scheduleDebounce() {
        synchronized(lock) {
            debounce?.cancel()
            val generation = ++debounceGeneration
            debounce = timers.after(AFTER_EDIT_MS) {
                val mine = synchronized(lock) {
                    (debounceGeneration == generation).also { if (it) debounce = null }
                }
                if (mine) requestCycle()
            }
        }
    }

    private fun cancelDebounce(): Boolean = synchronized(lock) {
        val waiting = debounce != null
        debounceGeneration++
        debounce?.cancel()
        debounce = null
        waiting
    }

    private fun submit(task: () -> Unit) {
        try {
            executor.execute { if (!closed) runCatching(task) }
        } catch (shutDown: RejectedExecutionException) {
        }
    }

    private suspend fun <T> onSyncThread(onCancel: ((SyncDevice) -> Unit)? = null, block: (SyncDevice) -> T): T =
        suspendCancellableCoroutine { continuation ->
            val ownership = Any()
            var runningDevice: SyncDevice? = null
            if (onCancel != null) continuation.invokeOnCancellation {
                synchronized(ownership) { runningDevice?.let(onCancel) }
            }
            val task = Runnable {
                val outcome = runCatching {
                    check(!closed) { "sync is closed" }
                    val current = device
                    if (onCancel != null) synchronized(ownership) {
                        if (!continuation.isActive) return@Runnable
                        runningDevice = current
                    }
                    try {
                        block(current)
                    } finally {
                        if (onCancel != null) synchronized(ownership) { runningDevice = null }
                    }
                }
                continuation.resumeWith(outcome)
            }
            try {
                executor.execute(task)
            } catch (shutDown: RejectedExecutionException) {
                continuation.resumeWith(Result.failure(IllegalStateException("sync is closed")))
            }
        }

    companion object {
        const val CYCLE_INTERVAL_MS = 15_000L
        const val AFTER_EDIT_MS = 3_000L
        const val SLOW_CYCLE_MS = 1_000L
        const val THREAD_NAME = "ardia-sync"
        const val IDLE_THREAD_MS = 10_000L

        @Volatile
        var active: SyncController? = null
            private set

        fun forApp(context: Context, source: LocalBrowsingSource? = null): SyncController {
            val app = context.applicationContext
            val directory = File(app.noBackupFilesDir, "Sync")
            val logins = com.ardia.logins.LoginStore.shared(app)
            val controller = SyncController(
                makeDevice = {
                    SyncService(
                        directory,
                        KeystoreKeyStore(File(directory, "Keys")),
                        app.assets,
                        AndroidSyncFolderAccess(app.contentResolver, app = app),
                        logins = logins,
                        countDriveOversized = { count ->
                            com.ardia.phone.PendingCounts.add(
                                app,
                                com.ardia.phone.PendingCounts.SYNC_DRIVE_OVERSIZED_RECORDS,
                                com.ardia.phone.UsageConsent.window(app),
                                count,
                            )
                        },
                    )
                },
                background = WorkManagerSyncScheduler(app),
                logins = logins,
                loginsMoved = { com.ardia.logins.PageLogins.eligibilityChangedSoon() },
            )
            if (source != null) controller.source = source
            return controller
        }

        fun demo(): SyncController = SyncController({ DemoSyncDevice() })
    }
}
