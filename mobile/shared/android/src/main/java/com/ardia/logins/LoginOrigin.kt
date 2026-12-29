package com.ardia.logins

data class LoginOrigin(val host: String, val port: Int?) {
    val serialized: String get() = if (port == null) "https://$host" else "https://$host:$port"

    companion object {
        private const val MOST_HOST = 253
        private const val MOST_PROFILE_NAME = 120
        private val HTTPS_ORIGIN = Regex("^https://([^/:@\\s]{1,253})(?::([1-9][0-9]{0,4}))?$")
        private val HOST_LABEL = Regex("^[a-z0-9_](?:[a-z0-9_-]{0,61}[a-z0-9_])?$")
        private val DOTTED_QUAD = Regex("^(?:0|[1-9][0-9]{0,2})(?:\\.(?:0|[1-9][0-9]{0,2})){3}$")
        private val DIGITS = Regex("^[0-9]+$")
        private val HEX_NUMBER = Regex("^0x[0-9a-f]*$")

        fun parse(text: String): LoginOrigin? {
            val match = HTTPS_ORIGIN.matchEntire(text) ?: return null
            val host = match.groupValues[1]
            val portText = match.groups[2]?.value
            val port = portText?.toIntOrNull()
            if (portText != null && (port == null || port > 65535 || port == 443)) return null
            if (!isHost(host)) return null
            return LoginOrigin(host, port).takeIf { it.serialized == text }
        }

        fun isHost(host: String): Boolean {
            if (host.isEmpty() || host.length > MOST_HOST) return false
            val labels = (if (host.endsWith(".")) host.dropLast(1) else host).split('.')
            if (!labels.all { HOST_LABEL.matches(it) }) return false
            val last = labels.last()
            if (DIGITS.matches(last) || HEX_NUMBER.matches(last)) return DOTTED_QUAD.matches(host) && labels.all { it.toInt() <= 255 }
            return true
        }

        fun shown(text: String): String {
            val out = StringBuilder(text.length)
            var index = 0
            while (index < text.length) {
                val char = text[index]
                if (Character.isHighSurrogate(char) && index + 1 < text.length && Character.isLowSurrogate(text[index + 1])) {
                    out.append(char).append(text[index + 1])
                    index += 2
                    continue
                }
                out.append(if (Character.isSurrogate(char) || isHidden(char)) '\uFFFD' else char)
                index++
            }
            return out.toString()
        }

        fun isProfileName(text: String): Boolean = text.length <= MOST_PROFILE_NAME && isShownText(text)

        private fun isShownText(text: String): Boolean {
            var index = 0
            while (index < text.length) {
                val char = text[index]
                if (Character.isHighSurrogate(char)) {
                    if (index + 1 >= text.length || !Character.isLowSurrogate(text[index + 1])) return false
                    index += 2
                    continue
                }
                if (Character.isLowSurrogate(char) || isHidden(char)) return false
                index++
            }
            return true
        }

        private fun isHidden(char: Char): Boolean {
            val code = char.code
            return code < 0x20 || code in 0x7f..0x9f || code == 0xad || code in 0x200b..0x200f || code in 0x2028..0x202e ||
                code in 0x2060..0x2069 || code == 0xfeff || code in 0xfff9..0xfffb
        }
    }
}

data class PageOrigin(val host: String, val port: Int?) {
    fun admits(login: LoginOrigin): Boolean = login.host == host && login.port == port

    companion object {
        fun ofUrl(url: String?): PageOrigin? {
            if (url == null || url.length > 8_192 || !url.startsWith("https://")) return null
            val rest = url.substring("https://".length)
            val end = rest.indexOfFirst { it == '/' || it == '?' || it == '#' }.let { if (it < 0) rest.length else it }
            val origin = LoginOrigin.parse("https://" + rest.substring(0, end)) ?: return null
            return PageOrigin(origin.host, origin.port)
        }
    }
}
