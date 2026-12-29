package com.ardia.android.browse

import com.ardia.browser.PageDownload

internal class DownloadRetries(private val asks: (PageDownload) -> Boolean, private val closeEmptyTab: (String) -> Unit) {
    private val failed = HashMap<String, String>()

    fun opened(tabId: String, downloadId: String) {
        failed[tabId] = downloadId
    }

    fun tabFor(downloadId: String): String? = failed.entries.firstOrNull { it.value == downloadId }?.key

    fun forget(tabId: String) {
        failed.remove(tabId)
    }

    fun ask(tabId: String, download: PageDownload) {
        val retryOf = failed.remove(tabId)
        asks(download.copy(retryOf = retryOf))
        if (retryOf != null) closeEmptyTab(tabId)
    }
}
