package com.ardia.research

import java.net.InetAddress
import java.util.Locale
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

object ResearchAddressPolicy {
    private val localSuffixes = listOf("localhost", "local", "internal", "lan", "home", "home.arpa", "localdomain", "intranet", "corp", "private")

    fun allowsUrl(url: String): Boolean = runCatching { url.toHttpUrlOrNull() }.getOrNull()?.let(::allowsUrl) ?: false

    fun allowsUrl(url: HttpUrl): Boolean {
        if (url.scheme != "http" && url.scheme != "https") return false
        if (url.port != HttpUrl.defaultPort(url.scheme)) return false
        if (url.username.isNotEmpty() || url.password.isNotEmpty()) return false
        return allowsHost(url.host)
    }

    fun allowsHost(rawHost: String): Boolean {
        val exact = rawHost.lowercase(Locale.ROOT).removePrefix("[").removeSuffix("]")
        val host = exact.trimEnd('.')
        if (host.isEmpty()) return false
        literalAddress(host)?.let { return isPublic(it) && (host.contains(':') || isDottedDecimal(exact)) }
        if (host.contains(':') || host.contains('%') || endsInNumber(host)) return false
        if (!host.contains('.')) return false
        return localSuffixes.none { host == it || host.endsWith(".$it") }
    }

    fun literalAddress(rawHost: String): ByteArray? {
        val host = rawHost.lowercase(Locale.ROOT).removePrefix("[").removeSuffix("]")
        if (host.contains(':')) {
            val bare = host.substringBefore('%')
            if (!bare.all { it in '0'..'9' || it in 'a'..'f' || it == ':' || it == '.' }) return null
            return runCatching { InetAddress.getByName(bare).address }.getOrNull()
        }
        return ipv4(host.trimEnd('.'))
    }

    fun isPublic(address: InetAddress): Boolean = isPublic(address.address)

    fun isPublic(address: ByteArray): Boolean = when (address.size) {
        4 -> isPublicV4(address)
        16 -> isPublicV6(address)
        else -> false
    }

    private fun isDottedDecimal(host: String): Boolean {
        val parts = host.split('.')
        return parts.size == 4 && parts.all { part -> part.length in 1..3 && part.all { it in '0'..'9' } && (part == "0" || !part.startsWith("0")) }
    }

    private fun endsInNumber(host: String): Boolean {
        val last = host.trimEnd('.').substringAfterLast('.')
        if (last.isEmpty()) return false
        if (last.all { it in '0'..'9' }) return true
        return last.startsWith("0x") && last.drop(2).all { it in '0'..'9' || it in 'a'..'f' }
    }

    private fun ipv4(host: String): ByteArray? {
        if (!endsInNumber(host)) return null
        val parts = host.split('.')
        if (parts.size > 4 || parts.any { it.isEmpty() }) return null
        val numbers = parts.map { part -> ipv4Number(part) ?: return null }
        if (numbers.dropLast(1).any { it > 255 }) return null
        val last = numbers.last()
        if (last >= 1L shl (8 * (5 - numbers.size))) return null
        var value = last
        numbers.dropLast(1).forEachIndexed { index, number -> value += number shl (8 * (3 - index)) }
        return byteArrayOf((value shr 24).toByte(), (value shr 16).toByte(), (value shr 8).toByte(), value.toByte())
    }

    private fun ipv4Number(part: String): Long? {
        val (digits, radix) = when {
            part.startsWith("0x") -> part.drop(2) to 16
            part.length > 1 && part.startsWith("0") -> part.drop(1) to 8
            else -> part to 10
        }
        if (digits.isEmpty()) return if (radix == 16) 0L else null
        if (digits.length > 12) return null
        return digits.toLongOrNull(radix)
    }

    private fun isPublicV4(address: ByteArray): Boolean {
        val a = address[0].toInt() and 0xff
        val b = address[1].toInt() and 0xff
        val c = address[2].toInt() and 0xff
        return when {
            a == 0 || a == 10 || a == 127 -> false
            a == 100 && b in 64..127 -> false
            a == 169 && b == 254 -> false
            a == 172 && b in 16..31 -> false
            a == 192 && b == 168 -> false
            a == 192 && b == 0 && c == 0 -> (address[3].toInt() and 0xff) in 9..10
            a == 192 && b == 0 && c == 2 -> false
            a == 192 && b == 88 && c == 99 -> false
            a == 198 && (b == 18 || b == 19) -> false
            a == 198 && b == 51 && c == 100 -> false
            a == 203 && b == 0 && c == 113 -> false
            a >= 224 -> false
            else -> true
        }
    }

    private fun isPublicV6(address: ByteArray): Boolean {
        val byte = { index: Int -> address[index].toInt() and 0xff }
        val embedded = { from: Int -> address.copyOfRange(from, from + 4) }
        val leadingZeros = (0 until 10).all { byte(it) == 0 }
        return when {
            leadingZeros && byte(10) == 0xff && byte(11) == 0xff -> isPublicV4(embedded(12))
            byte(0) == 0x00 && byte(1) == 0x64 && byte(2) == 0xff && byte(3) == 0x9b && (4 until 12).all { byte(it) == 0 } -> isPublicV4(embedded(12))
            (byte(0) and 0xe0) != 0x20 -> false
            byte(0) == 0x20 && byte(1) == 0x02 -> isPublicV4(embedded(2))
            byte(0) == 0x20 && byte(1) == 0x01 && (byte(2) and 0xfe) == 0x00 -> when {
                byte(2) == 0x00 && byte(3) == 0x03 -> true
                byte(2) == 0x00 && byte(3) == 0x04 && byte(4) == 0x01 && byte(5) == 0x12 -> true
                byte(2) == 0x00 && byte(3) == 0x01 && (4 until 15).all { byte(it) == 0 } && byte(15) in 1..3 -> true
                else -> false
            }
            byte(0) == 0x20 && byte(1) == 0x01 && byte(2) == 0x0d && byte(3) == 0xb8 -> false
            byte(0) == 0x3f && byte(1) == 0xff && (byte(2) and 0xf0) == 0x00 -> false
            else -> true
        }
    }
}
