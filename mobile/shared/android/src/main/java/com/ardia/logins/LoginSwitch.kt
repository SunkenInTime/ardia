package com.ardia.logins

class LoginSwitch(private val read: () -> Boolean, private val write: (Boolean) -> Boolean) {
    @Volatile
    var offUnsaved: Boolean = false
        private set

    fun on(): Boolean = !offUnsaved && runCatching(read).getOrDefault(false)

    @Synchronized
    fun set(on: Boolean): Boolean {
        val saved = runCatching { write(on) }.getOrDefault(false)
        if (on) {
            if (saved) offUnsaved = false
        } else {
            offUnsaved = !saved
        }
        return saved
    }

    @Synchronized
    fun retry(): Boolean {
        if (!offUnsaved) return true
        if (runCatching { write(false) }.getOrDefault(false)) offUnsaved = false
        return !offUnsaved
    }
}
