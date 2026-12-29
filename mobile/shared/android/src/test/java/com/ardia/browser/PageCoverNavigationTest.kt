package com.ardia.browser

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageCoverNavigationTest {
    private class Handle(val name: String)

    private var now = 1_000L

    private fun tracker(listening: Boolean = true): PageCoverNavigation<Handle, Handle> =
        PageCoverNavigation<Handle, Handle>(clock = { now }).apply { listening(listening) }

    @Test
    fun bfcacheRestorationClearsWithoutSecondLoadEvent() {
        val cover = tracker()
        val pageA = Handle("pageA")
        val pageB = Handle("pageB")

        val navA = Handle("navA")
        cover.prepareAppNavigation(null, "https://example.com/a")
        cover.navigationStarted(navA, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navA, didCommit = true, didCommitErrorPage = false, page = pageA)
        assertTrue(cover.isPending)
        cover.pageLoadEvent(pageA)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        val navB = Handle("navB")
        cover.prepareAppNavigation("https://example.com/a", "https://example.com/b")
        cover.navigationStarted(navB, "https://example.com/b", isSameDocument = false)
        cover.navigationCompleted(navB, didCommit = true, didCommitErrorPage = false, page = pageB)
        cover.pageLoadEvent(pageB)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        val navBack = Handle("navBack")
        cover.prepareAppNavigation("https://example.com/b", "https://example.com/a")
        cover.navigationStarted(navBack, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navBack, didCommit = true, didCommitErrorPage = false, page = pageA)
        assertFalse(cover.aborted.value)
        assertTrue(cover.isPending)
        now += PageCoverNavigation.SETTLE_MILLIS - 1
        assertTrue(cover.isPending)
        now += 1
        assertFalse(cover.isPending)

        val navForward = Handle("navForward")
        cover.prepareAppNavigation("https://example.com/a", "https://example.com/b")
        cover.navigationStarted(navForward, "https://example.com/b", isSameDocument = false)
        cover.navigationCompleted(navForward, didCommit = true, didCommitErrorPage = false, page = pageB)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)
        assertFalse(cover.aborted.value)
    }

    @Test
    fun evictedPageRequiresFreshLoadEventWhenRevisited() {
        val cover = tracker()
        val pageA = Handle("pageA")
        val navA = Handle("navA")
        cover.navigationStarted(navA, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navA, didCommit = true, didCommitErrorPage = false, page = pageA)
        cover.pageLoadEvent(pageA)
        cover.pageDeleted(pageA)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        val pageAFresh = Handle("pageAFresh")
        val navBack = Handle("navBack")
        cover.navigationStarted(navBack, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navBack, didCommit = true, didCommitErrorPage = false, page = pageAFresh)
        now += 10_000
        assertTrue(cover.isPending)
        cover.pageLoadEvent(pageAFresh)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)
    }

    @Test
    fun pageLoadedAfterSupersededNavigationStillCountsAsLoadedForBfcache() {
        val cover = tracker()
        val pageA = Handle("pageA")
        val pageB = Handle("pageB")

        val navA = Handle("navA")
        cover.navigationStarted(navA, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navA, didCommit = true, didCommitErrorPage = false, page = pageA)

        val navB = Handle("navB")
        cover.navigationStarted(navB, "https://example.com/b", isSameDocument = false)
        cover.pageLoadEvent(pageA)
        assertTrue(cover.isPending)
        cover.navigationCompleted(navB, didCommit = true, didCommitErrorPage = false, page = pageB)
        cover.pageLoadEvent(pageB)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        val navBack = Handle("navBack")
        cover.navigationStarted(navBack, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navBack, didCommit = true, didCommitErrorPage = false, page = pageA)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)
    }

    @Test
    fun sameDocumentHistoryStepResolvesProvisionalTrackingWithoutDisturbingNewerNavigation() {
        val cover = tracker()
        val pageA = Handle("pageA")

        cover.prepareAppNavigation("https://example.com/b", "https://example.com/a")
        assertTrue(cover.isPending)
        val sameDoc = Handle("sameDoc")
        cover.navigationStarted(sameDoc, "https://example.com/a#section", isSameDocument = true)
        assertTrue(cover.isPending)
        cover.navigationCompleted(sameDoc, didCommit = true, didCommitErrorPage = false, page = pageA)
        assertFalse(cover.isPending)
        assertFalse(cover.aborted.value)

        cover.prepareAppNavigation("https://example.com/b", "https://example.com/a")
        val staleSameDoc = Handle("staleSameDoc")
        cover.navigationStarted(staleSameDoc, "https://example.com/a", isSameDocument = true)
        cover.prepareAppNavigation("https://example.com/a", "https://example.com/a")
        cover.navigationCompleted(staleSameDoc, didCommit = true, didCommitErrorPage = false, page = pageA)
        assertTrue(cover.isPending)

        val fullNav = Handle("fullNav")
        cover.navigationStarted(fullNav, "https://example.com/a", isSameDocument = false)
        val unrelatedSameDoc = Handle("unrelatedSameDoc")
        cover.navigationStarted(unrelatedSameDoc, "https://example.com/a", isSameDocument = true)
        cover.navigationCompleted(unrelatedSameDoc, didCommit = true, didCommitErrorPage = false, page = pageA)
        assertTrue(cover.isPending)
        cover.navigationCompleted(fullNav, didCommit = true, didCommitErrorPage = false, page = Handle("pageReload"))
        now += 10_000
        assertTrue(cover.isPending)
    }

    @Test
    fun fragmentOnlyAppNavigationDoesNotStartCoverTracking() {
        val cover = tracker()
        cover.prepareAppNavigation("https://example.com/a", "https://example.com/a#details")
        assertFalse(cover.isPending)
    }

    @Test
    fun redirectKeepsCoverPendingUntilFinalPageLoads() {
        val cover = tracker()
        val nav = Handle("nav")
        val targetPage = Handle("targetPage")

        cover.prepareAppNavigation(null, "https://example.com/start")
        cover.navigationStarted(nav, "https://example.com/start", isSameDocument = false)
        cover.navigationRedirected(nav, "https://example.com/final")
        cover.navigationCompleted(nav, didCommit = true, didCommitErrorPage = false, page = targetPage)
        now += 10_000
        assertTrue(cover.isPending)

        cover.pageLoadEvent(targetPage)
        assertTrue(cover.isPending)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)
        assertFalse(cover.aborted.value)
    }

    @Test
    fun abortedAndErrorAndDeletedNavigationsClearCorrectly() {
        val cover = tracker()

        val abortedNav = Handle("abortedNav")
        cover.prepareAppNavigation("https://example.com/stay", "https://example.com/download")
        cover.navigationStarted(abortedNav, "https://example.com/download", isSameDocument = false)
        cover.navigationCompleted(abortedNav, didCommit = false, didCommitErrorPage = false, page = null)
        assertFalse(cover.isPending)
        assertTrue(cover.aborted.value)

        val superseded = Handle("superseded")
        val replacement = Handle("replacement")
        cover.navigationStarted(superseded, "https://example.com/old", isSameDocument = false)
        cover.navigationStarted(replacement, "https://example.com/new", isSameDocument = false)
        cover.navigationCompleted(superseded, didCommit = false, didCommitErrorPage = false, page = null)
        assertTrue(cover.isPending)
        assertFalse(cover.aborted.value)
        cover.navigationCompleted(replacement, didCommit = true, didCommitErrorPage = true, page = Handle("errPage"))
        assertFalse(cover.aborted.value)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        val deletedPage = Handle("deletedPage")
        val navDeleted = Handle("navDeleted")
        cover.navigationStarted(navDeleted, "https://example.com/vanish", isSameDocument = false)
        cover.navigationCompleted(navDeleted, didCommit = true, didCommitErrorPage = false, page = deletedPage)
        assertTrue(cover.isPending)
        cover.pageDeleted(deletedPage)
        assertFalse(cover.aborted.value)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)
    }

    @Test
    fun stopAbortsOnlyWhenPendingAndResetClearsLoadedPages() {
        val cover = tracker()
        cover.stopped()
        assertFalse(cover.isPending)
        assertFalse(cover.aborted.value)

        val pageA = Handle("pageA")
        val navA = Handle("navA")
        cover.navigationStarted(navA, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navA, didCommit = true, didCommitErrorPage = false, page = pageA)
        cover.pageLoadEvent(pageA)

        cover.prepareAppNavigation("https://example.com/a", "https://example.com/slow")
        assertTrue(cover.isPending)
        cover.stopped()
        assertTrue(cover.aborted.value)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        cover.reset()
        assertFalse(cover.isPending)
        assertFalse(cover.aborted.value)
        cover.listening(true)
        val navAfterReset = Handle("navAfterReset")
        cover.navigationStarted(navAfterReset, "https://example.com/a", isSameDocument = false)
        cover.navigationCompleted(navAfterReset, didCommit = true, didCommitErrorPage = false, page = pageA)
        now += 10_000
        assertTrue(cover.isPending)
    }

    @Test
    fun legacyRedirectsAbortsDownloadsFailuresAndSameDocumentHistoryClearProperly() {
        val cover = tracker(listening = false)

        cover.prepareAppNavigation("https://example.com/b", "https://example.com/a")
        assertTrue(cover.isPending)
        cover.legacyHistoryUpdated("https://example.com/a", isReload = false)
        assertFalse(cover.isPending)
        assertFalse(cover.aborted.value)

        cover.prepareAppNavigation("https://example.com/a", "https://example.com/go")
        cover.legacyRedirect("https://example.com/dest")
        cover.legacyPageStarted("https://example.com/dest")
        cover.legacyPageFinished("https://example.com/dest", progress = 50)
        assertTrue(cover.isPending)
        cover.legacyPageFinished("https://example.com/go", progress = 100)
        assertTrue(cover.isPending)
        cover.legacyPageFinished("https://example.com/dest", progress = 100)
        assertTrue(cover.isPending)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)

        cover.prepareAppNavigation("https://example.com/dest", "https://example.com/short")
        cover.legacyRedirectCancelled()
        assertFalse(cover.isPending)
        assertTrue(cover.aborted.value)

        cover.prepareAppNavigation("https://example.com/dest", "https://example.com/file.pdf")
        cover.legacyDownload("https://example.com/file.pdf")
        assertFalse(cover.isPending)
        assertTrue(cover.aborted.value)

        cover.prepareAppNavigation("https://example.com/dest", "https://example.com/offline")
        cover.legacyFailed("https://example.com/offline")
        assertFalse(cover.aborted.value)
        now += PageCoverNavigation.SETTLE_MILLIS
        assertFalse(cover.isPending)
    }
}
