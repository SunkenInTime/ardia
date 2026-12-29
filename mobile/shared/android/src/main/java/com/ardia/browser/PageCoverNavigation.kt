package com.ardia.browser

import java.util.Collections
import java.util.IdentityHashMap
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

internal class PageCoverNavigation<N : Any, P : Any>(
    private val clock: () -> Long,
    private val settleMillis: Long = SETTLE_MILLIS,
) {
    private var listensForNavigation = false
    private var pendingUrl: String? = null
    private var activeNavigation: N? = null
    private var provisionalSameDocument: N? = null
    private var committedPage: P? = null
    private var legacyStarted = false
    private var endedAt = Long.MIN_VALUE / 2
    private val loadedPages: MutableSet<P> = Collections.newSetFromMap(IdentityHashMap())
    private val mutableAborted = MutableStateFlow(false)

    val aborted: StateFlow<Boolean> = mutableAborted.asStateFlow()

    val isPending: Boolean
        get() = pendingUrl != null || clock() - endedAt < settleMillis

    fun listening(enabled: Boolean) {
        listensForNavigation = enabled
    }

    fun prepareAppNavigation(currentUrl: String?, targetUrl: String) {
        if (currentUrl == targetUrl || currentUrl?.let(BrowserUrl::withoutFragment) != BrowserUrl.withoutFragment(targetUrl)) {
            begin(targetUrl)
        }
    }

    fun navigationStarted(navigation: N, url: String, isSameDocument: Boolean) {
        val normalized = BrowserUrl.withoutFragment(url)
        if (isSameDocument) {
            if (isUnclaimedProvisional(normalized)) provisionalSameDocument = navigation
            return
        }
        begin(url)
        activeNavigation = navigation
    }

    fun navigationRedirected(navigation: N, url: String) {
        if (navigation === activeNavigation) pendingUrl = BrowserUrl.withoutFragment(url)
    }

    fun navigationCompleted(navigation: N, didCommit: Boolean, didCommitErrorPage: Boolean, page: P?) {
        if (navigation === provisionalSameDocument) {
            clearProvisional()
            return
        }
        if (navigation !== activeNavigation) return
        val committed = page.takeIf { didCommit && !didCommitErrorPage }
        if (committed == null) {
            end(aborted = !didCommit)
        } else if (committed in loadedPages) {
            end(aborted = false)
        } else {
            activeNavigation = null
            committedPage = committed
        }
    }

    fun pageLoadEvent(page: P) {
        loadedPages.add(page)
        if (page === committedPage) end(aborted = false)
    }

    fun pageDeleted(page: P) {
        loadedPages.remove(page)
        if (page === committedPage) end(aborted = false)
    }

    fun legacyPageStarted(url: String) {
        if (listensForNavigation) return
        begin(url)
        legacyStarted = true
    }

    fun legacyRedirect(url: String) {
        if (!listensForNavigation && pendingUrl != null) pendingUrl = BrowserUrl.withoutFragment(url)
    }

    fun legacyRedirectCancelled() {
        if (!listensForNavigation && pendingUrl != null) end(aborted = true)
    }

    fun legacyDownload(url: String) {
        if (!listensForNavigation && pendingUrl == BrowserUrl.withoutFragment(url)) end(aborted = true)
    }

    fun legacyPageFinished(url: String, progress: Int) {
        if (!listensForNavigation && legacyStarted && progress == 100 && pendingUrl == BrowserUrl.withoutFragment(url)) {
            end(aborted = false)
        }
    }

    fun legacyFailed(url: String) {
        if (!listensForNavigation && pendingUrl == BrowserUrl.withoutFragment(url)) end(aborted = false)
    }

    fun legacyHistoryUpdated(url: String, isReload: Boolean) {
        if (!listensForNavigation && !legacyStarted && !isReload && pendingUrl == BrowserUrl.withoutFragment(url)) {
            clearProvisional()
        }
    }

    fun stopped() {
        if (pendingUrl != null) end(aborted = true) else clearPending(aborted = false)
    }

    fun restoreFailed() {
        if (isUnclaimedProvisional()) clearProvisional()
    }

    fun reset() {
        listensForNavigation = false
        pendingUrl = null
        activeNavigation = null
        provisionalSameDocument = null
        committedPage = null
        legacyStarted = false
        endedAt = Long.MIN_VALUE / 2
        loadedPages.clear()
        mutableAborted.value = false
    }

    private fun isUnclaimedProvisional(normalizedUrl: String? = null): Boolean =
        pendingUrl != null &&
            activeNavigation == null &&
            committedPage == null &&
            provisionalSameDocument == null &&
            (normalizedUrl == null || pendingUrl == normalizedUrl)

    private fun begin(url: String) {
        mutableAborted.value = false
        pendingUrl = BrowserUrl.withoutFragment(url)
        activeNavigation = null
        provisionalSameDocument = null
        committedPage = null
        legacyStarted = false
    }

    private fun clearProvisional() {
        pendingUrl = null
        provisionalSameDocument = null
        legacyStarted = false
    }

    private fun clearPending(aborted: Boolean) {
        pendingUrl = null
        activeNavigation = null
        provisionalSameDocument = null
        committedPage = null
        legacyStarted = false
        mutableAborted.value = aborted
    }

    private fun end(aborted: Boolean) {
        clearPending(aborted)
        if (!aborted) endedAt = clock()
    }

    companion object {
        const val SETTLE_MILLIS = 250L
    }
}
