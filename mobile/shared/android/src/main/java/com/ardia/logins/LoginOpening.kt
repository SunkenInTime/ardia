package com.ardia.logins

import java.util.concurrent.atomic.AtomicReference
import javax.crypto.Cipher

class OpenedLogin internal constructor(internal val activation: String, internal val connection: String, internal val row: IndexRow, password: CharArray) {
    private val password = AtomicReference<CharArray?>(password)

    internal fun take(): CharArray? = password.getAndSet(null)

    fun drop() {
        take()?.fill('\u0000')
    }
}

internal class LoginOpening(authorized: Cipher) {
    private var key: Cipher? = authorized
    private var opened: OpenedLogin? = null
    private var dropped = false

    @Synchronized
    fun takeKey(): Cipher? = key.also { key = null }

    @Synchronized
    fun arrived(login: OpenedLogin?) {
        if (dropped) login?.drop() else opened = login
    }

    @Synchronized
    fun login(): OpenedLogin? = opened

    @Synchronized
    fun drop() {
        dropped = true
        key = null
        opened?.drop()
        opened = null
    }
}
