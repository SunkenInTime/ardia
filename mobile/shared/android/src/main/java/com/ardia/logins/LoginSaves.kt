package com.ardia.logins

import android.content.Context

class LoginSubmission(val token: String, val id: String, val username: String, val password: CharArray)

data class LoginSubmitGone(val token: String, val id: String)

enum class SaveKind { SAVE, UPDATE }

enum class SaveAnswer { SAVE, NOT_NOW, NEVER }

data class StoredSeal(val username: String, val sealed: String)

object LoginSubmits {
    const val SUBMIT = "loginSubmit:"
    const val GONE = "loginSubmitGone:"
    const val ARM = "loginSaveArm:"
    const val HELLO = "loginSaveHello:"
    const val DISARM = "loginSaveDisarm:"
    private val HELLO_REPORT = Regex("^loginSaveHello:\\{\"t\":\"([0-9a-f]{32})\"\\}$")
    const val LONGEST_PASSWORD = 4_096
    const val LONGEST_PASSWORD_BYTES = 4_096
    const val MOST_SUBMIT = 96 + (LONGEST_PASSWORD + LoginRows.LONGEST_USERNAME_BYTES) * 6
    private const val MOST_GONE = 100
    private val HEAD = Regex("^loginSubmit:\\{\"t\":\"([0-9a-f]{32})\",\"s\":\"([0-9a-f]{32})\",\"u\":\"")
    private const val PASSWORD_KEY = "\",\"p\":\""
    private val GONE_REPORT = Regex("^loginSubmitGone:\\{\"t\":\"([0-9a-f]{32})\",\"s\":\"([0-9a-f]{32})\"\\}$")

    fun isSubmit(data: String?): Boolean = data != null && (data.startsWith(SUBMIT) || data.startsWith(GONE) || data.startsWith(HELLO))

    fun hello(data: String?): String? {
        if (data == null || data.length > MOST_GONE) return null
        return HELLO_REPORT.matchEntire(data)?.groupValues?.get(1)
    }

    fun arm(token: String): String = "$ARM{\"t\":\"$token\"}"

    fun disarm(token: String): String = "$DISARM{\"t\":\"$token\"}"

    fun usernameFits(username: String): Boolean {
        if (LoginRows.escapedBytes(username) > LoginRows.LONGEST_USERNAME_BYTES) return false
        var index = 0
        while (index < username.length) {
            val point = username.codePointAt(index)
            if (point != ZERO_WIDTH_JOINER && Character.getType(point).toByte() in REFUSED_TYPES) return false
            index += Character.charCount(point)
        }
        return true
    }

    private const val ZERO_WIDTH_JOINER = 0x200D
    private val REFUSED_TYPES = setOf(
        Character.CONTROL,
        Character.FORMAT,
        Character.LINE_SEPARATOR,
        Character.PARAGRAPH_SEPARATOR,
        Character.SURROGATE,
        Character.PRIVATE_USE,
        Character.UNASSIGNED,
    )

    fun token(data: String?): String? {
        if (data == null || data.length > MOST_SUBMIT) return null
        return HEAD.find(data)?.groupValues?.get(1)
    }

    fun gone(data: String?): LoginSubmitGone? {
        if (data == null || data.length > MOST_GONE) return null
        val match = GONE_REPORT.matchEntire(data) ?: return null
        return LoginSubmitGone(match.groupValues[1], match.groupValues[2])
    }

    fun parse(data: String?): LoginSubmission? {
        if (data == null || data.length > MOST_SUBMIT) return null
        val head = HEAD.find(data) ?: return null
        val username = CharArray(LoginRows.LONGEST_USERNAME_BYTES)
        val password = CharArray(LONGEST_PASSWORD)
        try {
            val afterUsername = read(data, head.range.last + 1, username) ?: return null
            val usernameText = String(username, 0, afterUsername.second)
            if (!data.startsWith(PASSWORD_KEY, afterUsername.first - 1)) return null
            val afterPassword = read(data, afterUsername.first - 1 + PASSWORD_KEY.length, password) ?: return null
            val length = afterPassword.second
            if (afterPassword.first != data.length - 1 || data[data.length - 1] != '}') return null
            if (length <= 0 || !wellFormed(password, length) || !wellFormed(username, afterUsername.second)) return null
            if (utf8Bytes(password, length) > LONGEST_PASSWORD_BYTES) return null
            if (!usernameFits(usernameText)) return null
            return LoginSubmission(head.groupValues[1], head.groupValues[2], usernameText, password.copyOf(length))
        } finally {
            password.fill('\u0000')
        }
    }

    private fun read(data: String, from: Int, into: CharArray): Pair<Int, Int>? {
        var at = from
        var length = 0
        while (at < data.length) {
            val char = data[at]
            if (char == '"') return (at + 1) to length
            if (char.code < 0x20) return null
            val decoded = if (char != '\\') {
                at += 1
                char
            } else {
                if (at + 1 >= data.length) return null
                val escape = data[at + 1]
                at += 2
                when (escape) {
                    '"' -> '"'
                    '\\' -> '\\'
                    '/' -> '/'
                    'b' -> '\b'
                    'f' -> '\u000C'
                    'n' -> '\n'
                    'r' -> '\r'
                    't' -> '\t'
                    'u' -> {
                        if (at + 4 > data.length) return null
                        val code = hex(data, at) ?: return null
                        at += 4
                        code.toChar()
                    }
                    else -> return null
                }
            }
            if (length >= into.size) return null
            into[length++] = decoded
        }
        return null
    }

    private fun hex(data: String, at: Int): Int? {
        var value = 0
        for (index in at until at + 4) {
            val char = data[index]
            val digit = when (char) {
                in '0'..'9' -> char - '0'
                in 'a'..'f' -> char - 'a' + 10
                in 'A'..'F' -> char - 'A' + 10
                else -> return null
            }
            value = value * 16 + digit
        }
        return value
    }

    private fun utf8Bytes(chars: CharArray, length: Int): Int {
        var bytes = 0
        var index = 0
        while (index < length) {
            val code = chars[index].code
            bytes += when {
                code < 0x80 -> 1
                code < 0x800 -> 2
                Character.isHighSurrogate(chars[index]) -> {
                    index += 1
                    4
                }
                else -> 3
            }
            index += 1
        }
        return bytes
    }

    private fun wellFormed(chars: CharArray, length: Int): Boolean {
        var index = 0
        while (index < length) {
            val char = chars[index]
            if (Character.isHighSurrogate(char)) {
                if (index + 1 >= length || !Character.isLowSurrogate(chars[index + 1])) return false
                index += 2
                continue
            }
            if (Character.isLowSurrogate(char)) return false
            index += 1
        }
        return true
    }
}

object LoginSaving {
    const val MOST_NEVER = 500

    fun decide(username: String, sealed: String, stored: List<StoredSeal>?): SaveKind? {
        val same = stored?.filter { it.username == username } ?: return SaveKind.SAVE
        if (same.isEmpty()) return SaveKind.SAVE
        return if (same.any { it.sealed == sealed }) null else SaveKind.UPDATE
    }

    fun neverAfter(list: List<String>, origin: String): List<String> = (list.filter { it != origin } + origin).takeLast(MOST_NEVER)

    fun neverRead(text: String?): List<String> =
        text.orEmpty().split('\n').filter { it.isNotEmpty() && LoginOrigin.parse(it) != null }.distinct().takeLast(MOST_NEVER)
}

class LoginSaveSettings(private val read: (String) -> String?, private val write: (String, String?) -> Boolean, readOffers: () -> Boolean, writeOffers: (Boolean) -> Boolean) {
    private val offerSwitch = LoginSwitch(readOffers, writeOffers)
    private val unsavedNever = LinkedHashSet<String>()

    fun offers(): Boolean = offerSwitch.on()

    fun setOffers(on: Boolean): Boolean = offerSwitch.set(on)

    @Synchronized
    fun never(): List<String> = (LoginSaving.neverRead(runCatching { read(NEVER) }.getOrNull()) + unsavedNever).distinct().takeLast(LoginSaving.MOST_NEVER)

    fun isNever(origin: String): Boolean = origin in never()

    @Synchronized
    fun addNever(origin: String): Boolean {
        val next = LoginSaving.neverAfter(LoginSaving.neverRead(runCatching { read(NEVER) }.getOrNull()), origin)
        val saved = runCatching { write(NEVER, next.joinToString("\n")) }.getOrDefault(false)
        if (saved) unsavedNever.remove(origin) else unsavedNever.add(origin)
        return saved
    }

    @Synchronized
    fun clearNever(): Boolean {
        val saved = runCatching { write(NEVER, null) }.getOrDefault(false)
        if (saved) unsavedNever.clear()
        return saved
    }

    companion object {
        private val serial = java.util.concurrent.Executors.newSingleThreadExecutor { work -> Thread(work, "ardia-logins-settings").apply { isDaemon = true } }

        fun <T> serially(work: () -> T): T = serial.submit(java.util.concurrent.Callable(work)).get()

        fun later(work: () -> Unit) {
            serial.execute(work)
        }

        private const val PREFERENCES = "ardia-logins"
        private const val NEVER = "never-saved"
        private const val OFFERS = "offers-to-save"

        @Volatile
        private var shared: LoginSaveSettings? = null

        fun shared(context: Context): LoginSaveSettings = shared ?: synchronized(this) {
            shared ?: run {
                val preferences = (context.applicationContext ?: context).getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)
                LoginSaveSettings(
                    read = { key -> preferences.getString(key, null) },
                    write = { key, value ->
                        val previous = preferences.getString(key, null)
                        val saved = (if (value == null) preferences.edit().remove(key) else preferences.edit().putString(key, value)).commit()
                        if (!saved) (if (previous == null) preferences.edit().remove(key) else preferences.edit().putString(key, previous)).apply()
                        saved
                    },
                    readOffers = { preferences.getBoolean(OFFERS, true) },
                    writeOffers = { on ->
                        val previous = preferences.getBoolean(OFFERS, true)
                        val saved = preferences.edit().putBoolean(OFFERS, on).commit()
                        if (!saved) preferences.edit().putBoolean(OFFERS, previous).apply()
                        saved
                    },
                ).also { shared = it }
            }
        }
    }
}
