package com.ardia.browser

import android.content.res.AssetManager

object PageVideoButton {
    const val ASSET = "ardia-video-button.js"

    @Volatile
    private var loaded: String? = null

    const val NATIVE_FLOAT_PLACEHOLDER = "__ARDIA_NATIVE_FLOAT__"

    fun load(assets: AssetManager): String? =
        loaded ?: runCatching { assets.open(ASSET).bufferedReader().use { it.readText() } }.getOrNull()
            ?.replace(NATIVE_FLOAT_PLACEHOLDER, "true")?.also { loaded = it }
}
