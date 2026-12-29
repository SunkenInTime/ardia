package com.ardia.browser

import android.app.Activity

interface BundledTabs {
    val version: String
    val liveIds: List<String>
    val hasPrivatePages: Boolean
    fun attach(activity: Activity)
    fun detach()
    fun open(id: String, setup: PageSetup): Page
    fun existing(id: String): Page?
    fun prime(id: String)
    fun show(id: String?)
    fun close(id: String)
    fun discardBackgroundPages()
}

internal fun PageSetup.canUseBundledChromium() =
    savedState == null && BrowserUrl.isWeb(url)
