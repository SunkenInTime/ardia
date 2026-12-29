package com.ardia.talk

object TalkVoicePack {
    const val FILE_NAME = "phonon-31m-en-android.zip"
    const val URL = "https://github.com/ardia-browser/ardia-voices/releases/download/phonon-31m-en-v0.7.1/$FILE_NAME"
    const val BYTES = 55_915_832L
    const val SHA256 = "2e2500eb2117346d820b11d66d08d4ace91f28ed3a9c5401659c457661cfd8c3"

    data class Pin(val url: String, val bytes: Long, val sha256: String)

    val PINNED = Pin(URL, BYTES, SHA256)
}
