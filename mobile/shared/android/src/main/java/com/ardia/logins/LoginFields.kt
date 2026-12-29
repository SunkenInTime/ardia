package com.ardia.logins

data class LoginFieldReport(val token: String, val field: String, val password: Boolean, val usernameOnly: Boolean = false)

data class LoginFillAck(val token: String, val field: String, val wrote: Boolean)

object LoginFields {
    const val PREFIX = "loginField:"
    const val HIDE = "loginField:hide"
    const val FILL = "loginFill:"
    const val FILL_USERNAME = "loginFillUsername:"
    private const val MOST_REPORT = 140
    private val REPORT = Regex("^loginField:\\{\"t\":\"([0-9a-f]{32})\",\"f\":\"([0-9a-f]{32})\",\"p\":(true|false(?:,\"u\":true)?)\\}$")

    const val FILLED = "loginFilled:"
    const val REFUSED = "loginFillRefused:"
    private val ACK = Regex("^loginFill(?:ed|Refused):\\{\"t\":\"([0-9a-f]{32})\",\"f\":\"([0-9a-f]{32})\"\\}$")

    fun isReport(data: String?): Boolean = data != null && (data.startsWith(PREFIX) || data.startsWith(FILLED) || data.startsWith(REFUSED))

    fun ack(data: String?): LoginFillAck? {
        if (data == null || data.length > MOST_REPORT) return null
        val match = ACK.matchEntire(data) ?: return null
        return LoginFillAck(match.groupValues[1], match.groupValues[2], data.startsWith(FILLED))
    }

    fun parse(data: String?): LoginFieldReport? {
        if (data == null || data.length > MOST_REPORT) return null
        val match = REPORT.matchEntire(data) ?: return null
        val kind = match.groupValues[3]
        return LoginFieldReport(match.groupValues[1], match.groupValues[2], kind == "true", kind == "false,\"u\":true")
    }

    fun pageOrigin(committedUrl: String?, frameOrigin: String?): PageOrigin? {
        val top = PageOrigin.ofUrl(committedUrl) ?: return null
        if (frameOrigin == null || frameOrigin.length > 300 || frameOrigin.any { it.code <= 0x20 || it.code >= 0x7f }) return null
        val frame = PageOrigin.ofUrl(frameOrigin) ?: return null
        if (frameOrigin.trimEnd('/') != frame.serialized) return null
        return top.takeIf { it == frame }
    }

    const val MOST_OFFERED = 50

    fun offered(page: PageOrigin, entries: List<LoginEntry>): List<LoginEntry> =
        entries.asSequence().filter { page.admits(it.origin) }.take(MOST_OFFERED).toList().sortedWith(compareBy({ it.username }, { it.profile ?: "" }))

    fun fill(token: String, field: String, username: String, password: CharArray): String {
        val out = StringBuilder(FILL.length + 96 + username.length * 2 + password.size * 2)
        out.append(FILL).append("{\"t\":\"").append(token).append("\",\"f\":\"").append(field).append("\",\"u\":\"")
        for (char in username) escape(out, char)
        out.append("\",\"p\":\"")
        for (char in password) escape(out, char)
        return out.append("\"}").toString()
    }

    fun fillUsername(token: String, field: String, username: String): String {
        val out = StringBuilder(FILL_USERNAME.length + 96 + username.length * 2)
        out.append(FILL_USERNAME).append("{\"t\":\"").append(token).append("\",\"f\":\"").append(field).append("\",\"u\":\"")
        for (char in username) escape(out, char)
        return out.append("\"}").toString()
    }

    private fun escape(out: StringBuilder, char: Char) {
        when {
            char == '"' -> out.append("\\\"")
            char == '\\' -> out.append("\\\\")
            char.code < 0x20 || char.code in 0x7f..0x9f || char.code in 0x2028..0x2029 || Character.isSurrogate(char) -> out.append("\\u").append(String.format("%04x", char.code))
            else -> out.append(char)
        }
    }
}

val PageOrigin.serialized: String get() = if (port == null) "https://$host" else "https://$host:$port"
