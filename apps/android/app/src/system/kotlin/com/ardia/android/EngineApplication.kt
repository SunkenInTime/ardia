package com.ardia.android

import android.app.Application
import com.ardia.browser.BundledTabs

open class EngineApplication : Application() {
    val bundledTabs: BundledTabs? = null
    val engineChild = false
}
