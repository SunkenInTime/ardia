package com.ardia.android

import android.app.Activity
import android.app.Application
import android.content.Context
import android.graphics.Path
import android.view.animation.PathInterpolator
import com.ardia.browser.BundledTabs
import com.ardia.browser.Page
import com.ardia.browser.PageSetup
import kotlin.concurrent.thread
import org.chromium.ardia.ArdiaTabManager
import org.chromium.base.ApplicationStatus
import org.chromium.base.CommandLine
import org.chromium.base.ContextUtils
import org.chromium.base.PathUtils
import org.chromium.base.library_loader.LibraryLoader
import org.chromium.base.library_loader.LibraryProcessType
import org.chromium.content_public.browser.BrowserStartupController
import org.chromium.content_public.browser.DeviceUtils
import org.chromium.net.NetworkChangeNotifier
import org.chromium.ui.base.ActivityWindowAndroid
import org.chromium.ui.base.IntentRequestTracker

class ChromiumEmphasizedInterpolator : PathInterpolator(Path().apply {
    moveTo(0f, 0f)
    cubicTo(0.05f, 0f, 0.133333f, 0.06f, 0.166666f, 0.4f)
    cubicTo(0.208333f, 0.82f, 0.25f, 1f, 1f, 1f)
})

open class EngineApplication : Application() {
    val engineChild get() = Application.getProcessName().contains(':')
    val bundledTabs: BundledTabs? by lazy { ChromiumTabs() }

    override fun attachBaseContext(base: Context) {
        super.attachBaseContext(base)
        ContextUtils.initApplicationContext(this)
        LibraryLoader.getInstance().setLibraryProcessType(
            if (engineChild) LibraryProcessType.PROCESS_CHILD else LibraryProcessType.PROCESS_BROWSER,
        )
        if (!engineChild) {
            PathUtils.setPrivateDataDirectorySuffix("ardia_chromium")
            ApplicationStatus.initialize(this)
        }
    }

    override fun onCreate() {
        super.onCreate()
        if (!engineChild) {
            NetworkChangeNotifier.init()
            NetworkChangeNotifier.setAutoDetectConnectivityState(true)
            thread(isDaemon = true, name = "ardia-chromium-preload") {
                runCatching { LibraryLoader.getInstance().ensureInitialized() }
            }
        }
    }
}

private class ChromiumTabs : BundledTabs {
    override val version = BuildConfig.CHROMIUM_VERSION
    private val pages = mutableMapOf<String, ChromiumPage>()
    private val recency = ArrayDeque<String>()
    override val liveIds get() = pages.values.filter { it.state.value.isLive }.map { it.id }
    override val hasPrivatePages get() = pages.values.any { it.isPrivate }
    private var selected: String? = null
    private var activity: Activity? = null
    private var window: ActivityWindowAndroid? = null
    private var manager: ArdiaTabManager? = null
    private var pendingPrivateReset = false

    override fun attach(activity: Activity) {
        if (this.activity === activity) return
        detach()
        this.activity = activity
        show(selected)
    }

    private fun start(host: Activity): ArdiaTabManager {
        if (!CommandLine.isInitialized()) CommandLine.init(emptyArray())
        val cmd = CommandLine.getInstance()
        if (!cmd.hasSwitch("enable-gpu-rasterization")) cmd.appendSwitch("enable-gpu-rasterization")
        if (!cmd.hasSwitch("enable-zero-copy")) cmd.appendSwitch("enable-zero-copy")
        val features = cmd.getSwitchValue("enable-features").orEmpty()
        if (features.isEmpty()) {
            cmd.appendSwitchWithValue("enable-features", "WebContentsDiscard")
        } else if (!features.split(',').contains("WebContentsDiscard")) {
            cmd.appendSwitchWithValue("enable-features", "$features,WebContentsDiscard")
        }
        DeviceUtils.updateDeviceSpecificUserAgentSwitch(host)
        LibraryLoader.getInstance().ensureInitialized()
        val surface = ArdiaTabManager(host)
        val attached = ActivityWindowAndroid(host, true, IntentRequestTracker.createFromActivity(host), null, true)
        window = attached
        surface.setWindow(attached)
        BrowserStartupController.getInstance().startBrowserProcessesSync(LibraryProcessType.PROCESS_BROWSER, false, false)
        if (pendingPrivateReset) {
            surface.resetPrivateSession()
            pendingPrivateReset = false
        }
        manager = surface
        return surface
    }

    override fun detach() {
        pages.values.forEach { it.detach() }
        recency.clear()
        manager?.destroy()
        manager = null
        window?.destroy()
        window = null
        activity = null
    }

    override fun existing(id: String): Page? = pages[id]

    override fun open(id: String, setup: PageSetup): Page =
        pages.getOrPut(id) { ChromiumPage(id, setup) { close(id) } }

    override fun prime(id: String) {
        val host = activity ?: return
        val page = pages[id] ?: return
        touch(id)
        page.prime(manager ?: start(host))
        trimLive(keep = id)
    }

    override fun show(id: String?) {
        if (selected != id) pages[selected]?.hide()
        selected = id
        val host = activity ?: return
        val page = pages[id] ?: return
        touch(page.id)
        page.show(manager ?: start(host))
        trimLive(keep = page.id)
    }

    override fun close(id: String) {
        if (selected == id) selected = null
        recency.remove(id)
        val closed = pages.remove(id)
        closed?.release()
        if (closed?.isPrivate == true && !hasPrivatePages) {
            val active = manager
            if (active != null) active.resetPrivateSession() else pendingPrivateReset = true
        }
    }

    override fun discardBackgroundPages() {
        val keep = selected
        for ((id, page) in pages) {
            if (id != keep && page.state.value.isLive && !page.isPlayingAudio) page.discard()
        }
        recency.retainAll { it == keep || pages[it]?.state?.value?.isLive == true }
    }

    private fun touch(id: String) {
        recency.remove(id)
        recency.addLast(id)
    }

    private fun trimLive(keep: String) {
        val excess = liveIds.size - LIVE_LIMIT
        if (excess <= 0) return
        val victims = recency.filter {
            it != keep && it != selected && pages[it]?.let { page -> page.state.value.isLive && !page.isPlayingAudio } == true
        }.take(excess)
        for (victim in victims) {
            pages[victim]?.discard()
        }
        recency.retainAll { it == keep || it == selected || pages[it]?.state?.value?.isLive == true }
    }

    companion object {
        private const val LIVE_LIMIT = 8
    }
}
