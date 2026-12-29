package com.ardia.phone

import android.content.Context
import android.graphics.Color
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.webkit.WebView
import android.widget.FrameLayout
import com.ardia.browser.BrowserUrl
import com.ardia.browser.PageCapture
import com.ardia.browser.Page
import com.ardia.browser.PageColors
import com.ardia.browser.PageState
import com.ardia.browser.ErrorPages
import com.ardia.browser.PageTone
import com.ardia.browser.WebViewPage
import com.ardia.browsing.PageDocument
import com.ardia.browsing.PagePinch
import com.ardia.browsing.SwipeDirection
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.viewevent.EventDispatcher
import expo.modules.kotlin.views.ExpoView
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

class PageView(context: Context, appContext: AppContext) : ExpoView(context, appContext) {
    private val onPageEvent by EventDispatcher()
    private val host = FrameLayout(context)
    private var scope: CoroutineScope? = null
    private var sampled: PageTone? = null
    private var sampledDocument = -1L
    private var sentTone: PageTone? = null
    internal val glassTone: PageTone? get() = sentTone
    private var toneSampledSinceBind = false
    private var failedId: String? = null
    private var restoreRequestedId: String? = null
    private var document = PageDocument()
    private val summaryPresenter = PageSummaryPresenter().also { it.onClose = { dismissSummary(animated = true) } }
    private var summaryLayer: View? = null
    private var summaryWatch: Job? = null
    private var touchesSummary = false
    private val hideSummary = Runnable { if (!summaryPresenter.shown) hideSummaryNow() }
    private var loginChip: android.widget.TextView? = null
    private var touchesLoginChip = false
    private val savePrompt = com.ardia.logins.LoginSavePrompt()

    var pageId: String? = null
    var initialUrl: String? = null
    var title: String? = null
    var isPrivate: Boolean = false
    var savedState: String? = null
    var waitForSavedState: Boolean = false
    var primed = false
        set(value) {
            if (field == value) return
            field = value
            if (value) return
            val opened = page ?: return
            PhonePages.activate(opened.id)
            if (!isAttachedToWindow) return
            (opened as? WebViewPage)?.logins?.let { logins ->
                logins.show(this)
                savePrompt.update(appContext.currentActivity, logins, logins.saveAsk.value)
            }
        }
    private val toneResamples = MutableStateFlow(0L)
    private var toneSampleRevision = 0L
    private val countDiscardedTone = PendingCounts.counter(context, "page_tone_samples_discarded")
    var toneSamplingPaused = false
        set(value) {
            if (field == value) return
            field = value
            toneSampleRevision += 1
            toneResamples.value = toneSampleRevision
        }
    var toneInsets: Pair<Double, Double> = 0.0 to 0.0
        set(value) {
            if (field == value) return
            field = value
            toneSampleRevision += 1
            toneResamples.value = toneSampleRevision
        }
    var obscuredInsets: Pair<Double, Double> = 0.0 to 0.0
    var fittedBottomInset: Double = 0.0
    private val pageFit = PageFit()
    private var reflowRequest = 0L
    private var reflowPending = false
    private var reflowWeb: WebView? = null
    var bottomInsetTransitionMs = 0
    var summaryBottomInset: Double = 0.0
        set(value) {
            if (field == value) return
            field = value
            if (summaryLayer?.visibility == View.VISIBLE || loginChip?.visibility == View.VISIBLE) layOutChildren()
        }
    var floatingBottomRoom: Double = 0.0
        set(value) {
            if (field == value) return
            field = value
            if (loginChip?.visibility == View.VISIBLE) layOutChildren()
        }
    private var appliedObscuredInsets: Pair<Double, Double> = 0.0 to 0.0
    private val insetSettlement = PageInsetSettlement()
    private var insetPage: Page? = null
    private var insetWeb: WebView? = null
    private var observedWeb: WebView? = null
    private var observedScrollX = 0
    private var observedScrollY = 0
    private val settleInsets = object : Runnable {
        override fun run() {
            if (!isAttachedToWindow || insetPage !== page || insetWeb !== PageDrawnWatch.webViewIn(host)) return
            val remaining = insetSettlement.remaining(SystemClock.uptimeMillis(), bottomInsetTransitionMs.toLong())
            if (remaining > 0) postDelayed(this, remaining) else applyObscuredInsets()
        }
    }
    private val pageScrolled = ViewTreeObserver.OnScrollChangedListener {
        val web = PageDrawnWatch.webViewIn(host)
        val x = web?.scrollX ?: 0
        val y = web?.scrollY ?: 0
        if (web != null && web === observedWeb && (x != observedScrollX || y != observedScrollY)) {
            insetSettlement.scrolled(SystemClock.uptimeMillis())
            page?.let { PhonePages.pageScrolled(it.id) }
        }
        observedWeb = web
        observedScrollX = x
        observedScrollY = y
    }
    var obscuredColours: Pair<Int?, Int?> = null to null
        set(value) {
            if (field == value) return
            field = value
            invalidate()
        }
    private val bandPaint = Paint()
    var page: Page? = null
        private set

    private val gestures = PageGestures(this, host).apply {
        onSystemBackStripYielded = { if (page?.isPrivate == false) onPageEvent(mapOf("name" to "systemBackStripYielded")) }
        onSwipedPastHistory = { direction -> onPageEvent(mapOf("name" to "swipedPastHistory", "direction" to if (direction == SwipeDirection.Back) "back" else "forward")) }
    }

    private val pinches = PagePinchWatcher(
        density = context.resources.displayMetrics.density,
        isOn = { PageSummaryChoice.isEnabled(context) },
        moment = ::pinchMoment,
        measureRest = ::measureRest,
        later = { millis, run -> postDelayed({ run() }, millis) },
    ) {
        if (summarize(PageSummarySession.Trigger.Pinch)) performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
    }

    var swipeMode: SwipeMode
        get() = gestures.mode
        set(value) {
            gestures.mode = value
        }

    var closesOnSwipeBack: Boolean
        get() = gestures.closesPastBack
        set(value) {
            gestures.closesPastBack = value
        }

    var reopensOnSwipeForward: Boolean
        get() = gestures.reopensPastForward
        set(value) {
            gestures.reopensPastForward = value
        }

    var pullToRefresh: Boolean
        get() = gestures.pullToRefresh
        set(value) {
            gestures.pullToRefresh = value
        }

    var surfaceColor: Int?
        get() = gestures.surfaceColor
        set(value) {
            gestures.surfaceColor = value
        }

    private var drawnAskedAt = 0L

    private val drawn: PageDrawnWatch = PageDrawnWatch(
        object : DrawnSurface {
            override fun visible() = isShown && width > 0 && height > 0 && PageDrawnWatch.shownAlpha(this@PageView) > 0f

            override fun postVisualState(done: () -> Unit): Boolean {
                val web = PageDrawnWatch.webViewIn(host) ?: return false
                drawnAskedAt = SystemClock.uptimeMillis()
                web.postVisualStateCallback(
                    drawnAskedAt,
                    object : WebView.VisualStateCallback() {
                        override fun onComplete(requestId: Long) = done()
                    },
                )
                return true
            }

            override fun afterNextFrameCommits(done: () -> Unit) {
                viewTreeObserver.registerFrameCommitCallback { done() }
                (PageDrawnWatch.webViewIn(host) ?: this@PageView).invalidate()
            }
        },
        document = { document.generation },
    ) { drawnDocument ->
        if (blankSwipeDestination()) {
            if (!countedBlankCover && cover.nativeId?.let(::findCover) != null) {
                countedBlankCover = true
                page?.takeUnless { it.isPrivate || isPrivate }?.let { PhonePages.report(it.id, "page.blankHeld") }
            }
            lab { "page view ${page?.id ?: pageId} drew document $drawnDocument blank while it loads: its cover stays" }
            removeCallbacks(lookAgainForContent)
            postDelayed(lookAgainForContent, BLANK_LOOK_AGAIN_MILLIS)
            return@PageDrawnWatch
        }
        removeCallbacks(lookAgainForContent)
        cover.pageDrawn(drawnDocument)
        lab { "page view ${page?.id ?: pageId} drawn ${SystemClock.uptimeMillis() - drawnAskedAt} ms after it became visible, document $drawnDocument" }
        onPageEvent(mapOf("name" to "drawn", "document" to drawnDocument.toDouble()))
    }

    private var countedBlankCover = false

    private val lookAgainForContent = Runnable {
        drawn.reset()
        (PageDrawnWatch.webViewIn(host) ?: this).invalidate()
    }

    private fun blankSwipeDestination(): Boolean {
        val opened = page as? WebViewPage ?: return false
        if (cover.nativeId?.startsWith(SWIPE_COVER_PREFIX) != true || cover.handedOver) return false
        val web = PageDrawnWatch.webViewIn(host) ?: return false
        if (!opened.hasPendingCoverNavigation(web)) return false
        if (!PageCapture.isDrawable(web)) return false
        val probeHeight = (BLANK_PROBE_WIDTH * web.height / web.width.toFloat()).roundToInt().coerceIn(1, BLANK_PROBE_MAX_HEIGHT)
        val probe = PageCapture.drawView(web, Rect(0, 0, web.width, web.height), BLANK_PROBE_WIDTH, probeHeight)
        return try {
            PageCapture.pixels(probe).all { it ushr 24 == 0 || it == Color.WHITE }
        } finally {
            probe.recycle()
        }
    }

    private fun findCover(nativeId: String): View? = com.facebook.react.uimanager.util.ReactFindViewUtil.findView(rootView, nativeId)

    private val cover: CoverHandOver = CoverHandOver(
        object : CoverSurface {
            override fun find(nativeId: String): View? = findCover(nativeId)
        },
    ) { found, hiddenCover, hiddenDocument ->
        if (!found) post { drawn.reset() }
        lab { "page view ${page?.id ?: pageId} hid its cover on document $hiddenDocument's first drawn frame${if (found) "" else ", but no view had that nativeID"}" }
        onPageEvent(mapOf("name" to "coverHidden", "reason" to "drawn", "found" to found, "cover" to hiddenCover, "document" to hiddenDocument.toDouble()))
    }

    internal var swipeCoverGeneration = 0L
        private set

    private var coverFreeWindowGeneration = 0L

    internal val swipeCoverBlocksWindowCopy: Boolean
        get() = coverFreeWindowGeneration != swipeCoverGeneration

    private fun waitForCoverFreeWindow() {
        if (!isAttachedToWindow || cover.nativeId?.startsWith(SWIPE_COVER_PREFIX) == true || !swipeCoverBlocksWindowCopy) return
        val generation = swipeCoverGeneration
        viewTreeObserver.registerFrameCommitCallback {
            if (swipeCoverGeneration == generation) coverFreeWindowGeneration = generation
        }
        invalidate()
    }

    var coverNativeId: String?
        get() = cover.nativeId
        set(value) {
            if (value == cover.nativeId) return
            val changesSwipeCover = value?.startsWith(SWIPE_COVER_PREFIX) == true || cover.nativeId?.startsWith(SWIPE_COVER_PREFIX) == true
            if (changesSwipeCover) swipeCoverGeneration++
            countedBlankCover = false
            removeCallbacks(lookAgainForContent)
            cover.cover(value)
            if (changesSwipeCover) waitForCoverFreeWindow()
            drawn.reset()
            releaseAbortedSwipeCover()
        }

    private fun releaseAbortedSwipeCover() {
        val id = cover.nativeId?.takeIf { it.startsWith(SWIPE_COVER_PREFIX) } ?: return
        val opened = page as? WebViewPage ?: return
        if (cover.handedOver || !opened.coverNavigationAborted.value) return
        onPageEvent(mapOf("name" to "coverHidden", "reason" to "cap", "found" to true, "cover" to id, "document" to document.generation.toDouble()))
    }

    internal fun webHost(): View = host

    internal fun bands(): PageBands.Frame {
        val density = resources.displayMetrics.density
        return PageBands.frame(height, (appliedObscuredInsets.first * density).roundToInt(), (appliedObscuredInsets.second * density).roundToInt())
    }

    internal fun bandColours(): Pair<Int?, Int?> = PageBands.colour(obscuredColours.first, surfaceColor) to PageBands.colour(obscuredColours.second, surfaceColor)

    internal fun croppedToneInsets(): Pair<Double, Double> {
        val density = resources.displayMetrics.density
        val bands = bands()
        val (top, bottom) = PageBands.toneOffsets((toneInsets.first * density).roundToInt() to (toneInsets.second * density).roundToInt(), bands)
        return top / density.toDouble() to bottom / density.toDouble()
    }

    override fun dispatchDraw(canvas: Canvas) {
        val bands = bands()
        if (!bands.isEmpty) {
            val (top, bottom) = bandColours()
            if (bands.top > 0 && top != null) {
                bandPaint.color = top
                canvas.drawRect(0f, 0f, width.toFloat(), bands.top.toFloat(), bandPaint)
            }
            if (bands.bottom > 0 && bottom != null) {
                bandPaint.color = bottom
                canvas.drawRect(0f, (height - bands.bottom).toFloat(), width.toFloat(), height.toFloat(), bandPaint)
            }
        }
        super.dispatchDraw(canvas)
    }

    private val scrollCaptureHost = object : PageScrollCapture.Host {
        override fun capturablePage(): CapturePage? = capturableWebView()?.let(::WebViewCapturePage)

        override fun scrollBounds(): Rect = captureBounds()
    }

    init {
        setWillNotDraw(false)
        addView(host, LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        gestures.install()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            scrollCaptureHint = View.SCROLL_CAPTURE_HINT_INCLUDE or View.SCROLL_CAPTURE_HINT_EXCLUDE_DESCENDANTS
            setScrollCaptureCallback(PageScrollCallback(PageScrollCapture(scrollCaptureHost)))
        }
    }

    private fun capturableWebView(): WebView? {
        val opened = page ?: return null
        if (opened.isPrivate || isPrivate || summaryPresenter.shown) return null
        if (!PagePrinting.printable(opened.state.value.url)) return null
        val web = PageDrawnWatch.webViewIn(host) ?: return null
        if (!PageCapture.isVisible(web) || PageDrawnWatch.shownAlpha(this) < PageFront.OPAQUE) return null
        return web.takeIf { PageFront.isFrontmost(this, host) }
    }

    private fun captureBounds(): Rect {
        val visible = Rect()
        if (!getLocalVisibleRect(visible)) return Rect()
        val bounds = Rect(host.left, host.top, host.right, host.bottom)
        return if (bounds.intersect(visible)) bounds else Rect()
    }

    override fun requestDisallowInterceptTouchEvent(disallow: Boolean) {
        super.requestDisallowInterceptTouchEvent(disallow)
        if (disallow) gestures.contentTookTheDrag()
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            touchesSummary = isOnSummary(event.x, event.y)
            touchesLoginChip = loginChip?.let { it.visibility == View.VISIBLE && event.x >= it.left && event.x < it.right && event.y >= it.top && event.y < it.bottom } == true
        }
        if (touchesLoginChip) return super.dispatchTouchEvent(event)
        if (!touchesSummary) pinches.observe(event)
        val handled = super.dispatchTouchEvent(event)
        when (action) {
            MotionEvent.ACTION_DOWN -> insetSettlement.touching = handled && !touchesSummary
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> insetSettlement.touching = false
        }
        return handled
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        if (touchesSummary || touchesLoginChip) return super.onInterceptTouchEvent(event)
        return gestures.intercepts(event) || super.onInterceptTouchEvent(event)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean = gestures.touch(event) || super.onTouchEvent(event)

    fun bind() {
        val id = pageId ?: return
        if (page?.id == id || failedId == id) return
        if (waitForSavedState && restoreRequestedId == id) return
        unbind()
        val opened = try {
            PhonePages.open(context, id, initialUrl, title, isPrivate, savedState, waitForSavedState, primed)
        } catch (error: CodedException) {
            failedId = id
            onPageEvent(mapOf("name" to "error", "code" to error.code, "message" to (error.message ?: error.code)))
            return
        }
        if (opened == null) {
            restoreRequestedId = id
            onPageEvent(mapOf("name" to "savedStateNeeded", "pageId" to id))
            return
        }
        page = opened
        sentState = null
        document = PageDocument()
        toneSampledSinceBind = false
        gestures.page = opened
        PhonePages.viewShows(id, this)
        val running = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
        scope = running
        running.launch { opened.view.collect(::show) }
        (opened as? com.ardia.browser.WebViewPage)?.logins?.let { logins ->
            if (isAttachedToWindow && !primed) logins.show(this) else logins.hide(this)
            running.launch { logins.offer.collect { showLoginChip(logins, it) } }
            running.launch {
                logins.saveAsk.collect { if (!primed) savePrompt.update(appContext.currentActivity, logins, it) }
            }
        }
        running.launch { opened.state.collect(::sendState) }
        if (opened is WebViewPage) running.launch { opened.coverNavigationAborted.collect { releaseAbortedSwipeCover() } }
        running.launch { sampleTone(opened) }
    }

    fun unbind() {
        removeCallbacks(lookAgainForContent)
        countedBlankCover = false
        cancelInsetSettlement()
        observedWeb = null
        insetSettlement.touching = false
        pageFit.forget()
        reflowPending = false
        reflowWeb = null
        appliedObscuredInsets = wantedInsets()
        dismissSummary(animated = false)
        (page as? com.ardia.browser.WebViewPage)?.logins?.hide(this)
        showLoginChip(null, null)
        savePrompt.update(null, null, null)
        drawn.reset()
        page?.id?.let { PhonePages.viewLeaves(it, this) }
        scope?.cancel()
        scope = null
        page = null
        gestures.page = null
        gestures.detach()
        failedId = null
        restoreRequestedId = null
        sampled = null
        sentTone = null
        toneSampledSinceBind = false
        host.removeAllViews()
    }

    private val asksWhenShown = android.view.ViewTreeObserver.OnPreDrawListener {
        if (PhonePages.permissionAsks.pending > 0) PhonePages.permissionAsks.pump()
        drawn.frame()
        checkPageFits()
        true
    }

    private fun wantedInsets(): Pair<Double, Double> = obscuredInsets.first to PageFit.bottom(obscuredInsets.second, fittedBottomInset, pageFit.isFitted)

    private fun checkPageFits() {
        val wasFitted = pageFit.isFitted
        val opened = page as? WebViewPage
        pageFit.enter(PageFit.Viewport(opened?.startedDocuments ?: document.generation, width))
        val web = PageDrawnWatch.webViewIn(host)
        val visible = opened == null || opened.visibleDocument == opened.startedDocuments
        val density = resources.displayMetrics.density
        val laidOut = web != null && !(reflowPending && reflowWeb === web) && web.height == PageFit.pageHeight(height, (appliedObscuredInsets.first * density).roundToInt(), (appliedObscuredInsets.second * density).roundToInt())
        if (web != null && fittedBottomInset > 0.0 && visible && laidOut) {
            val topPx = (obscuredInsets.first * density).roundToInt()
            @Suppress("DEPRECATION")
            val contentPx = (web.contentHeight * web.scale).roundToInt()
            val fullPx = PageFit.pageHeight(height, topPx, (obscuredInsets.second * density).roundToInt())
            val fittedPx = PageFit.pageHeight(height, topPx, (maxOf(obscuredInsets.second, fittedBottomInset) * density).roundToInt())
            pageFit.measure(contentPx, fullPx, fittedPx)
        }
        if (pageFit.isFitted == wasFitted) return
        lab { "page view ${page?.id ?: pageId} ${if (pageFit.isFitted) "fits the screen, clears the bar" else "scrolls under the bar"}" }
        updateObscuredInsets()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        waitForCoverFreeWindow()
        if (!primed) {
            page?.id?.let(PhonePages::activate)
            (page as? WebViewPage)?.logins?.show(this)
        }
        page?.view?.value?.let { web -> if (web.parent !== host && (web.parent == null || PhonePages.parksMedia(web))) show(web) }
        viewTreeObserver.addOnPreDrawListener(asksWhenShown)
        viewTreeObserver.addOnScrollChangedListener(pageScrolled)
        applyObscuredInsets()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(lookAgainForContent)
        dismissSummary(animated = false)
        (page as? com.ardia.browser.WebViewPage)?.logins?.hide(this)
        viewTreeObserver.removeOnPreDrawListener(asksWhenShown)
        viewTreeObserver.removeOnScrollChangedListener(pageScrolled)
        cancelInsetSettlement()
        insetSettlement.touching = false
        drawn.reset()
        gestures.detach()
        super.onDetachedFromWindow()
    }

    private fun show(view: View?) {
        if (view != null && view.parent === host && host.childCount == 1) return
        applyObscuredInsets()
        observedWeb = null
        observedScrollX = 0
        observedScrollY = 0
        documentChanged(document.replaced())
        val hadView = host.childCount > 0
        host.removeAllViews()
        drawn.reset()
        if (view == null) {
            if (hadView) lab { "page view ${page?.id ?: pageId} lost its WebView (the page released it), ${width}x$height" }
            return
        }
        val owner = view.parent as? ViewGroup
        owner?.removeView(view)
        android.os.Trace.beginSection("ardia:webview transfer")
        host.addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        android.os.Trace.endSection()
        val web = PageDrawnWatch.webViewIn(host)
        observedWeb = web
        observedScrollX = web?.scrollX ?: 0
        observedScrollY = web?.scrollY ?: 0
        layOutChildren()
        lab {
            val from = if (owner != null) ", taken from another view (${owner.javaClass.simpleName}${(owner.parent as? PageView)?.let { " of page view ${it.pageId}" } ?: ""})" else ""
            "page view ${page?.id ?: pageId} shows its WebView at ${width}x$height, ${if (isShown) "shown" else "not shown"}$from"
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        applyObscuredInsets()
        lab { "page view ${page?.id ?: pageId} size ${oldw}x$oldh -> ${w}x$h" }
    }

    private inline fun lab(line: () -> String) {
        if (PhoneLab.isOn) android.util.Log.i("PAGELAB", "PAGELAB ${line()}")
    }

    private val layOutAgain = Runnable {
        if (summaryLayer?.visibility == View.VISIBLE && isAttachedToWindow && isLaidOut && isLayoutRequested) {
            measureAndLayout()
        } else {
            layOutChildren()
        }
    }

    fun updateObscuredInsets() {
        val wanted = wantedInsets()
        if (appliedObscuredInsets == wanted) {
            cancelInsetSettlement()
            return
        }
        val web = PageDrawnWatch.webViewIn(host)
        val defers = bottomInsetTransitionMs > 0 && appliedObscuredInsets.first == wanted.first &&
            appliedObscuredInsets.second > 0 && wanted.second > 0 && page?.id == pageId && web != null && isAttachedToWindow
        if (!defers) {
            applyObscuredInsets()
            return
        }
        if (insetPage === page && insetWeb === web && insetSettlement.target == wanted.second) return
        removeCallbacks(settleInsets)
        insetPage = page
        insetWeb = web
        insetSettlement.changed(wanted.second, SystemClock.uptimeMillis())
        postDelayed(settleInsets, bottomInsetTransitionMs.toLong())
    }

    private fun cancelInsetSettlement() {
        removeCallbacks(settleInsets)
        insetPage = null
        insetWeb = null
        insetSettlement.reset()
    }

    private fun applyObscuredInsets() {
        cancelInsetSettlement()
        val wanted = wantedInsets()
        if (appliedObscuredInsets == wanted) return
        lab { "page view ${page?.id ?: pageId} bottom inset ${appliedObscuredInsets.second} -> ${wanted.second}" }
        appliedObscuredInsets = wanted
        layOutChildren()
        awaitReflow()
        invalidate()
    }

    private fun awaitReflow() {
        val web = PageDrawnWatch.webViewIn(host) ?: return
        reflowRequest += 1
        val request = reflowRequest
        reflowWeb = web
        reflowPending = true
        web.postVisualStateCallback(
            request,
            object : WebView.VisualStateCallback() {
                override fun onComplete(requestId: Long) {
                    if (requestId != reflowRequest) return
                    reflowPending = false
                    invalidate()
                }
            },
        )
    }

    private fun layOutChildren() {
        if (width == 0 || height == 0) return
        placeHost(width, height)
    }

    private fun placeHost(width: Int, height: Int) {
        val bands = PageBands.frame(height, (appliedObscuredInsets.first * resources.displayMetrics.density).roundToInt(), (appliedObscuredInsets.second * resources.displayMetrics.density).roundToInt())
        val pageHeight = height - bands.top - bands.bottom
        if (host.isLayoutRequested || host.measuredWidth != width || host.measuredHeight != pageHeight || host.width != width || host.height != pageHeight || host.top != bands.top || host.bottom != bands.top + pageHeight) {
            host.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(pageHeight, MeasureSpec.EXACTLY))
            host.layout(0, bands.top, width, bands.top + pageHeight)
            toneSampleRevision += 1
            toneResamples.value = toneSampleRevision
        }
        gestures.layout(width, height, bands.top)
        layOutSummary(width, height, bands)
        layOutLoginChip(width, height, bands)
    }

    override fun requestLayout() {
        super.requestLayout()
        @Suppress("SENSELESS_COMPARISON")
        if (layOutAgain != null) {
            removeCallbacks(layOutAgain)
            post(layOutAgain)
        }
    }

    private var sentState: Map<String, Any>? = null

    private fun sendState(state: PageState) {
        documentChanged(document.saw(state.url, state.isLoading))
        val payload = present(mapOf("name" to "state") + PagePayloads.state(context, state, page?.isPrivate ?: isPrivate) + ("document" to document.generation.toDouble()))
        if (payload != sentState) {
            sentState = payload
            onPageEvent(payload)
        }
        sendTone(state)
    }

    private fun present(fields: Map<String, Any?>): Map<String, Any> = buildMap { fields.forEach { (key, value) -> if (value != null) put(key, value) } }

    private fun sendTone(state: PageState) {
        if (state.failure != null) sampled = null
        if (!PageToneGate.reports(state.themeColor, state.failure != null, toneSampledSinceBind)) return
        val tone = ErrorPages.tone(state.failure, PageTone.resolve(state.themeColor, state.backgroundColor, sampled, stored = null))
        if (tone == sentTone || (tone.top == null && tone.bottom == null && sentTone == null)) return
        sentTone = tone
        onPageEvent(
            buildMap {
                put("name", "tone")
                tone.top?.let { put("top", PageColors.hex(it)) }
                tone.bottom?.let { put("bottom", PageColors.hex(it)) }
            },
        )
    }

    private suspend fun sampleTone(page: Page) {
        PageToneSampling.observe(
            states = page.state,
            resamples = toneResamples,
            scrolls = page.scrollRevision,
            isPaused = { toneSamplingPaused },
        ) {
            var counted = false
            fun discard() {
                if (counted || isPrivate || page.isPrivate) return
                counted = true
                countDiscardedTone()
            }
            val startedAt = SystemClock.uptimeMillis()
            val sampledView = page.view.value
            val generation = document.generation
            PageToneSampling.run(
                budgetMillis = TONE_SAMPLE_BUDGET_MILLIS,
                settleMillis = TONE_SETTLE_MILLIS,
                isPaused = { toneSamplingPaused },
                isCurrent = { page.view.value === sampledView && document.generation == generation },
                awaitSettled = { page.awaitToneSettled() },
                capture = {
                    val revision = toneSampleRevision
                    val frame = bands()
                    val density = resources.displayMetrics.density
                    val (top, bottom) = PageBands.toneOffsets((toneInsets.first * density).roundToInt() to (toneInsets.second * density).roundToInt(), frame)
                    val taken = page.sampleTone(top, bottom)
                    val paused = toneSamplingPaused
                    val stale = revision != toneSampleRevision || frame != bands()
                    PageToneSampling.Attempt(taken, stale, paused)
                },
                awaitRetryAfterTouch = { page.awaitToneRetryAfterTouch(startedAt) },
                discard = ::discard,
                apply = { taken ->
                    toneSampledSinceBind = true
                    if (taken != null) {
                        sampled = taken.over(sampled.takeIf { sampledDocument == document.generation })
                        sampledDocument = document.generation
                    }
                    sendTone(page.state.value)
                },
            )
        }
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        placeHost(r - l, b - t)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        val bands = PageBands.frame(measuredHeight, (appliedObscuredInsets.first * resources.displayMetrics.density).roundToInt(), (appliedObscuredInsets.second * resources.displayMetrics.density).roundToInt())
        host.measure(
            MeasureSpec.makeMeasureSpec(measuredWidth, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(measuredHeight - bands.top - bands.bottom, MeasureSpec.EXACTLY),
        )
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (!isShown) dismissSummary(animated = false)
    }

    private var watchedDocument = Long.MIN_VALUE

    private fun documentChanged(generation: Long) {
        if (generation != watchedDocument) {
            watchedDocument = generation
            drawn.reset()
        }
        val session = summaryPresenter.session ?: return
        if (session.document == generation) return
        dismissSummary(animated = false)
    }

    private fun pinchMoment(): PagePinch.Moment? {
        val opened = page ?: return null
        val web = PageDrawnWatch.webViewIn(host) ?: return null
        if (opened.view.value !== web) return null
        val state = opened.state.value
        val visible = isAttachedToWindow && isShown && width > 0 && height > 0 && web.isShown && PageDrawnWatch.shownAlpha(this) > 0f &&
            state.failure == null && state.url?.let(BrowserUrl::isWeb) == true
        @Suppress("DEPRECATION")
        val scale = web.scale
        return PagePinch.Moment(opened.id, document.generation, scale, visible, state.isLoading, gestures.isDragging)
    }

    private fun measureRest(done: (Boolean, Float) -> Unit) {
        val web = PageDrawnWatch.webViewIn(host) ?: return done(false, Float.NaN)
        web.evaluateJavascript(PagePinch.VIEWPORT_SCRIPT) { result ->
            @Suppress("DEPRECATION")
            val scale = web.scale
            done(PagePinch.restsAtMinimum(result) && PageDrawnWatch.webViewIn(host) === web, scale)
        }
    }

    internal fun summarize(trigger: PageSummarySession.Trigger): Boolean {
        if (!PageSummaryChoice.isEnabled(context)) return false
        val opened = page ?: return false
        val moment = pinchMoment() ?: return false
        if (!moment.isVisible || moment.isLoading) return false
        val generation = document.generation
        summaryPresenter.session?.let { current ->
            if (current.pageId == opened.id && current.document == generation && summaryPresenter.shown && current.phase !is PageSummarySession.Phase.Failed && current.phase !is PageSummarySession.Phase.Interrupted) return true
        }
        dismissSummary(animated = false)
        val web = opened.view.value
        val account = BrowseForMeHost.get(context).account
        val provider = PageSummaryChoice.stored(context)
        val revision = PageSummaryChoice.revision
        val made = PageSummarySession(
            trigger = trigger,
            pageId = opened.id,
            document = generation,
            isPrivate = opened.isPrivate,
            title = opened.state.value.title,
            url = opened.state.value.url.orEmpty(),
            provider = provider,
            writing = PageSummaryWriting.live(account),
            read = { opened.readableContent() },
            isCurrent = { PageSummaryChoice.revision == revision && page === opened && document.generation == generation && web != null && opened.view.value === web },
        )
        made.onSettled = { settled ->
            PhonePages.report(settled.pageId, "page.summarySettled", "trigger" to settled.trigger.raw, "outcome" to settled.outcome, "chatGPTFellBack" to settled.chatGPTFellBack, "geminiNanoMissing" to settled.geminiNanoMissing, "isPrivate" to settled.isPrivate)
        }
        val layer = ensureSummaryLayer()
        removeCallbacks(hideSummary)
        summaryPresenter.session = made
        summaryPresenter.shown = true
        layer.visibility = View.VISIBLE
        layOutChildren()
        if (made.usesChatGPT || made.isPrivate) summaryWatch = scope?.launch { account.state.collect { made.cloudConnectivityChanged(it.isConnected) } }
        made.start()
        PhonePages.report(opened.id, "page.summaryOpened", "trigger" to trigger.raw, "isPrivate" to opened.isPrivate)
        return true
    }

    fun dismissSummary(animated: Boolean) {
        pinches.reset()
        val session = summaryPresenter.session ?: return
        session.cancel()
        summaryWatch?.cancel()
        summaryWatch = null
        summaryPresenter.cardBounds.setEmpty()
        summaryPresenter.shown = false
        removeCallbacks(hideSummary)
        if (animated) postDelayed(hideSummary, SUMMARY_EXIT_MILLIS) else hideSummaryNow()
    }

    private fun hideSummaryNow() {
        summaryPresenter.session = null
        val layer = summaryLayer ?: return
        summaryLayer = null
        removeView(layer)
    }

    private fun showLoginChip(logins: com.ardia.logins.PageLogins?, offer: com.ardia.logins.PageLogins.Offer?) {
        if (logins == null || offer == null) {
            loginChip?.visibility = View.GONE
            return
        }
        val label = context.getString(if (offer.usernameOnly) com.ardia.browser.R.string.ardia_logins_fill_username else com.ardia.browser.R.string.ardia_logins_fill)
        offerLoginChip(label) {
            val activity = appContext.currentActivity ?: return@offerLoginChip
            logins.fill(activity, (page as? com.ardia.browser.WebViewPage)?.webViewOrNull)
        }
    }

    internal fun offerLoginChip(label: String = context.getString(com.ardia.browser.R.string.ardia_logins_fill), onTap: () -> Unit) {
        val chip = loginChip ?: android.widget.TextView(context).also { made ->
            val density = resources.displayMetrics.density
            made.isClickable = true
            made.isFocusable = true
            made.isFocusableInTouchMode = false
            made.minWidth = (LOGIN_CHIP_MIN_WIDTH_DP * density).roundToInt()
            androidx.core.view.ViewCompat.setAccessibilityDelegate(made, object : androidx.core.view.AccessibilityDelegateCompat() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: androidx.core.view.accessibility.AccessibilityNodeInfoCompat) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.className = android.widget.Button::class.java.name
                }
            })
            made.setTextColor(android.graphics.Color.WHITE)
            made.textSize = 15f
            made.gravity = android.view.Gravity.CENTER
            made.setPadding((18 * density).roundToInt(), 0, (18 * density).roundToInt(), 0)
            made.minHeight = (LOGIN_CHIP_HEIGHT_DP * density).roundToInt()
            made.background = android.graphics.drawable.GradientDrawable().apply {
                cornerRadius = LOGIN_CHIP_HEIGHT_DP * density / 2
                setColor(0xE6202124.toInt())
            }
            made.elevation = SUMMARY_ELEVATION_DP * density
            made.visibility = View.GONE
            addView(made, LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            loginChip = made
        }
        chip.text = label
        chip.contentDescription = label
        chip.setOnClickListener { onTap() }
        chip.visibility = View.VISIBLE
        chip.bringToFront()
        layOutChildren()
    }

    private fun layOutLoginChip(width: Int, height: Int, bands: PageBands.Frame) {
        val chip = loginChip ?: return
        if (chip.visibility == View.GONE) return
        val density = resources.displayMetrics.density
        chip.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.AT_MOST), MeasureSpec.makeMeasureSpec((LOGIN_CHIP_HEIGHT_DP * density).roundToInt(), MeasureSpec.EXACTLY))
        val left = (width - chip.measuredWidth) / 2
        val inset = maxOf(bands.bottom, (toneInsets.second * density).roundToInt(), (summaryBottomInset * density).roundToInt()) + (floatingBottomRoom * density).roundToInt()
        val bottom = height - inset - (LOGIN_CHIP_MARGIN_DP * density).roundToInt()
        chip.layout(left, bottom - chip.measuredHeight, left + chip.measuredWidth, bottom)
    }

    private fun ensureSummaryLayer(): View = summaryLayer ?: pageSummaryLayer(context, summaryPresenter).also { made ->
        made.elevation = SUMMARY_ELEVATION_DP * resources.displayMetrics.density
        made.visibility = View.GONE
        addView(made, LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        summaryLayer = made
    }

    private fun isOnSummary(x: Float, y: Float): Boolean {
        val layer = summaryLayer ?: return false
        if (layer.visibility != View.VISIBLE || summaryPresenter.session == null || summaryPresenter.cardBounds.isEmpty) return false
        return summaryPresenter.cardBounds.contains((x - layer.left).toInt(), (y - layer.top).toInt())
    }

    private fun layOutSummary(width: Int, height: Int, bands: PageBands.Frame) {
        val layer = summaryLayer ?: return
        if (layer.visibility == View.GONE) return
        val density = resources.displayMetrics.density
        val placement = PageBands.summaryPlacement(
            height = height,
            density = density,
            bands = bands,
            toneBottomPx = (toneInsets.second * density).roundToInt(),
            summaryBottomPx = (summaryBottomInset * density).roundToInt(),
            marginDp = SUMMARY_MARGIN_DP,
            heightShare = SUMMARY_HEIGHT_SHARE,
            minimumHeightDp = SUMMARY_MINIMUM_HEIGHT_DP,
        )
        if (summaryPresenter.maxHeightDp != placement.maxHeightDp) summaryPresenter.maxHeightDp = placement.maxHeightDp
        layer.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(placement.roomPx, MeasureSpec.AT_MOST))
        val top = height - placement.bottomPx - layer.measuredHeight
        layer.layout(0, top, width, top + layer.measuredHeight)
    }

    private companion object {
        const val TONE_SETTLE_MILLIS = 250L
        const val TONE_SAMPLE_BUDGET_MILLIS = 3_500L
        const val SWIPE_COVER_PREFIX = "pagerArrivalCover-"
        const val BLANK_PROBE_WIDTH = 96
        const val BLANK_PROBE_MAX_HEIGHT = 384
        const val BLANK_LOOK_AGAIN_MILLIS = 100L
        const val SUMMARY_EXIT_MILLIS = 300L
        const val SUMMARY_ELEVATION_DP = 16f
        const val LOGIN_CHIP_HEIGHT_DP = 48f
        const val LOGIN_CHIP_MIN_WIDTH_DP = 48f
        const val LOGIN_CHIP_MARGIN_DP = 12f
        const val SUMMARY_MARGIN_DP = 12f
        const val SUMMARY_HEIGHT_SHARE = 0.45f
        const val SUMMARY_MINIMUM_HEIGHT_DP = 160f
    }
}

internal object PageToneGate {
    fun reports(themeColor: Int?, failed: Boolean, sampledSinceBind: Boolean): Boolean = sampledSinceBind || themeColor != null || failed
}

internal object PageFront {
    const val OPAQUE = 0.99f
    private const val LEAST_WINDOW_SHARE = 0.5f
    private const val SCALE_TOLERANCE = 0.01f

    fun isFrontmost(page: View, content: View): Boolean {
        var root: View = page
        var parent = page.parent
        while (parent is View) {
            if (kotlin.math.abs(parent.scaleX - 1f) > SCALE_TOLERANCE || kotlin.math.abs(parent.scaleY - 1f) > SCALE_TOLERANCE) return false
            root = parent
            if (parent is com.facebook.react.uimanager.RootView) break
            parent = parent.parent
        }
        if (root !is com.facebook.react.uimanager.RootView || root !is ViewGroup || root.height <= 0) return false
        if (kotlin.math.abs(page.scaleX - 1f) > SCALE_TOLERANCE || kotlin.math.abs(page.scaleY - 1f) > SCALE_TOLERANCE) return false
        val shown = android.graphics.Rect()
        if (!content.getGlobalVisibleRect(shown) || shown.height() < root.height * LEAST_WINDOW_SHARE) return false
        val rootAt = IntArray(2).also(root::getLocationInWindow)
        val contentAt = IntArray(2).also(content::getLocationInWindow)
        val x = (contentAt[0] - rootAt[0] + content.width / 2).toFloat()
        val y = (contentAt[1] - rootAt[1] + content.height / 2).toFloat()
        val hit = com.facebook.react.uimanager.TouchTargetHelper.findTargetTagForTouch(x, y, root)
        return hit == page.id
    }
}
