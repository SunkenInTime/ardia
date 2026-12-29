package com.ardia.android

import android.content.ComponentCallbacks2
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.provider.Settings
import android.util.Log
import android.view.Choreographer
import com.ardia.android.browse.Browser
import com.ardia.android.browse.DownloadCenter
import com.ardia.android.browse.TabPictures
import com.ardia.android.core.CoreStore
import com.ardia.android.filtering.AndroidBlocking
import com.ardia.android.sync.AndroidSync
import com.ardia.android.sync.SyncOwner
import com.ardia.android.sync.SyncProcessWatch
import com.ardia.android.system.AppLinkPreferences
import com.ardia.android.system.SystemEntryPoints
import com.ardia.android.telemetry.NativeTelemetry
import com.ardia.android.ui.FaviconCache
import com.ardia.android.update.AppUpdates
import com.ardia.browser.DevelopmentWebViewEngine
import com.ardia.browser.WebViewWarmUp
import com.ardia.mobile.SettingKey
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.coroutines.resume

sealed interface Launch {
    data object Opening : Launch
    data class Ready(val browser: Browser) : Launch
    data class Failed(val reason: String) : Launch
}

private const val FIRST_FRAME_WAIT_MS = 500L

class ArdiaRustApp : EngineApplication(), SyncOwner {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val launchState = MutableStateFlow<Launch>(Launch.Opening)
    val launch: StateFlow<Launch> = launchState.asStateFlow()
    private val syncState = MutableStateFlow<AndroidSync?>(null)
    val sync: StateFlow<AndroidSync?> = syncState.asStateFlow()
    private val settledState = MutableStateFlow(false)
    val settled: StateFlow<Boolean> = settledState.asStateFlow()
    private val webViewWarmUp = WebViewWarmUp()
    internal val pendingIntent = MutableStateFlow<Intent?>(null)
    internal var launchSearchDecided = false

    internal suspend fun opensSearchOnLaunch(browser: Browser, drawn: Flow<Boolean>): Boolean {
        if (wouldOpenSearch(browser)) {
            combine(drawn, pendingIntent) { isDrawn, _ -> isDrawn || !wouldOpenSearch(browser) }.first { it }
        }
        return wouldOpenSearch(browser).also { launchSearchDecided = true }
    }

    private fun wouldOpenSearch(browser: Browser): Boolean {
        val action = pendingIntent.value?.action
        return !launchSearchDecided && (action == null || action == Intent.ACTION_MAIN) && !browser.hasSomethingOpen &&
            browser.store.flag(SettingKey.AUTO_OPEN_KEYBOARD) && browser.store.flag(SettingKey.FINISHED_ONBOARDING)
    }

    override suspend fun awaitSync(): AndroidSync? {
        settled.first { it }
        return syncState.value
    }

    override fun onCreate() {
        super.onCreate()
        if (engineChild) return
        com.ardia.logins.NativeLogins.install(this)
        FaviconCache.install(this)
        com.ardia.browser.SystemTrust.watch(this)
        if (bundledTabs == null) webViewWarmUp.request(this)
        open()
    }

    fun open() {
        settledState.value = false
        launchState.value = Launch.Opening
        scope.launch {
            val browser = try {
                val (store, pictures, blocking) = withContext(Dispatchers.IO) {
                    this.launch { SettingsFiles.load(this@ArdiaRustApp) }
                    val picturesDeferred = async { TabPictures(this@ArdiaRustApp) }
                    val opened = CoreStore.open(this@ArdiaRustApp, scope)
                    opened.start()
                    Triple(opened, picturesDeferred.await(), AndroidBlocking(this@ArdiaRustApp, opened, scope))
                }
                val engine = DevelopmentWebViewEngine(
                    this@ArdiaRustApp, AppLinkPreferences(store), bundled = bundledTabs, providerWarmUp = webViewWarmUp,
                )
                val downloads = DownloadCenter(this@ArdiaRustApp, store, { engine }, scope)
                val browser = Browser(this@ArdiaRustApp, store, engine, downloads, pictures, blocking, scope)
                browser.blocking.startPreparing()
                if (bundledTabs == null) engine.warmUp()
                browser.clearLeftFromLastSession()
                browser.start()
                browser
            } catch (error: Throwable) {
                Log.e("ArdiaRust", "core failed to open", error)
                launchState.value = Launch.Failed(error.message ?: error.javaClass.simpleName)
                settledState.value = true
                return@launch
            }
            launchState.value = Launch.Ready(browser)
            try {
                awaitFirstFrames()
                settle(browser)
            } catch (error: Throwable) {
                Log.e("ArdiaRust", "post-launch setup failed", error)
            } finally {
                settledState.value = true
            }
        }
    }

    private suspend fun awaitFirstFrames() {
        withTimeoutOrNull(FIRST_FRAME_WAIT_MS) {
            val choreographer = Choreographer.getInstance()
            repeat(2) {
                suspendCancellableCoroutine { cont ->
                    val callback = Choreographer.FrameCallback { if (cont.isActive) cont.resume(Unit) }
                    choreographer.postFrameCallback(callback)
                    cont.invokeOnCancellation { choreographer.removeFrameCallback(callback) }
                }
            }
        }
    }

    private suspend fun settle(browser: Browser) {
        val store = browser.store
        NativeTelemetry.start(this, store, scope)
        browser.blocking.startBackgroundWork()
        browser.reading.warmUp(this, store)
        if (store.expoUpgrade.expoDataLeftBehind) {
            browser.notice("Ardia couldn’t import your previous browser data. The original files are still on this phone.")
        }
        val deviceName = withContext(Dispatchers.IO) {
            Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
        } ?: Build.MODEL
        val sync = AndroidSync(this, store, scope, deviceName)
        syncState.value = sync
        SyncProcessWatch(sync).attach()
        SystemEntryPoints.watch(this, store, sync, scope)
        scope.launch(Dispatchers.Default) { dropUnlistedIcons(browser, sync) }
        scope.launch {
            sync.received.collect { notices -> browser.notice(if (notices.size == 1) "Tab from ${notices[0].device}" else "${notices.size} tabs from your devices") }
        }
        scope.launch {
            store.maintain()
            browser.pictures.deleteUnowned(store.tabs)
        }
        browser.runAutoArchive()
        if (bundledTabs == null) browser.engine.prepareNewWebView()
        AppUpdates.start(this, scope, browser::openSettings)
    }

    private suspend fun dropUnlistedIcons(browser: Browser, sync: AndroidSync) {
        combine(sync.loaded, sync.state) { loaded, state -> loaded || state.view != null }.first { it }
        FaviconCache.followDeletes(browser.store) {
            val profiles = sync.state.value.view?.profiles.orEmpty()
            val shownHere = profiles.flatMap { it.history }.map { it.url } + browser.sitePermissions.grants.value.map { it.origin }
            browser.store.history.listedIcons(profiles, shownHere)
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (engineChild) return
        SystemEntryPoints.configurationChanged(this, newConfig.uiMode, scope)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        trimMemory(level)
    }

    @Deprecated("Deprecated in Android")
    override fun onLowMemory() {
        super.onLowMemory()
        trimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
    }

    private fun trimMemory(level: Int) {
        if (engineChild) return
        FaviconCache.trimImages(level)
        val ready = launchState.value as? Launch.Ready ?: return
        ready.browser.pictures.trimImages(level)
        ready.browser.pictures.trimPrivate(level)
        scope.launch(Dispatchers.IO) { ready.browser.store.core.trimMemory() }
        if (level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND) ready.browser.engine.discardBackgroundPages()
    }
}
