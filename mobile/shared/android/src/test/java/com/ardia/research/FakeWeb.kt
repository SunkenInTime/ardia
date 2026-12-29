package com.ardia.research

import java.io.Closeable
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketAddress
import java.util.concurrent.CopyOnWriteArrayList
import javax.net.SocketFactory
import kotlin.concurrent.thread
import okhttp3.Dns

class FakeWeb : Closeable {
    private val server = ServerSocket(0, 50, InetAddress.getLoopbackAddress())
    private val routes = java.util.concurrent.ConcurrentHashMap<String, String>()
    val requested = CopyOnWriteArrayList<String>()
    val seenHeaders = java.util.concurrent.ConcurrentHashMap<String, Map<String, String>>()
    private val ourClientPorts = java.util.concurrent.ConcurrentHashMap.newKeySet<Int>()

    val names = object : Dns {
        override fun lookup(hostname: String): List<InetAddress> = when (val host = hostname) {
            "public.example", "www.public.example" -> listOf(InetAddress.getByAddress(host, byteArrayOf(93, 184.toByte(), 216.toByte(), 34)))
            "rebind.example" -> listOf(InetAddress.getByAddress(host, byteArrayOf(10, 0, 0, 5)))
            "mixed.example" -> listOf(InetAddress.getByAddress(host, byteArrayOf(93, 184.toByte(), 216.toByte(), 34)), InetAddress.getByAddress(host, byteArrayOf(127, 0, 0, 1)))
            "mapped.example" -> listOf(InetAddress.getByAddress(host, ByteArray(10) + byteArrayOf(0xff.toByte(), 0xff.toByte(), 192.toByte(), 168.toByte(), 1, 1)))
            else -> throw java.net.UnknownHostException(host)
        }
    }

    val sockets = object : SocketFactory() {
        override fun createSocket(): Socket = object : Socket() {
            override fun connect(endpoint: SocketAddress, timeout: Int) {
                if (!isBound) bind(InetSocketAddress(InetAddress.getLoopbackAddress(), 0))
                val port = localPort
                ourClientPorts += port
                try {
                    super.connect(InetSocketAddress(InetAddress.getLoopbackAddress(), server.localPort), timeout)
                } catch (error: IOException) {
                    ourClientPorts -= port
                    throw error
                }
            }
        }

        override fun createSocket(host: String, port: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(host: InetAddress, port: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(address: InetAddress, port: Int, localAddress: InetAddress, localPort: Int): Socket = throw UnsupportedOperationException()
    }

    init {
        thread(isDaemon = true) {
            while (!server.isClosed) {
                val socket = runCatching { server.accept() }.getOrNull() ?: break
                if (!ourClientPorts.remove(socket.port)) {
                    runCatching { socket.close() }
                    continue
                }
                thread(isDaemon = true) { answer(socket) }
            }
        }
    }

    fun page(hostAndPath: String, text: String) {
        routes[hostAndPath] = response("200 OK", "Content-Type: text/html; charset=utf-8", "<html><body><p>$text</p></body></html>")
    }

    fun redirect(hostAndPath: String, location: String) {
        routes[hostAndPath] = response("302 Found", "Location: $location", "")
    }

    private fun response(status: String, header: String, body: String): String {
        val bytes = body.toByteArray()
        return "HTTP/1.1 $status\r\n$header\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n$body"
    }

    private fun answer(socket: Socket) {
        socket.use {
            val reader = it.getInputStream().bufferedReader()
            val path = reader.readLine()?.split(' ')?.getOrNull(1) ?: return
            var host = ""
            val headers = LinkedHashMap<String, String>()
            while (true) {
                val line = reader.readLine() ?: break
                if (line.isEmpty()) break
                val name = line.substringBefore(':').trim().lowercase()
                val value = line.substringAfter(':', "").trim()
                headers[name] = value
                if (name == "host") host = value
            }
            requested += host + path
            seenHeaders[host + path] = headers
            val reply = routes[host + path] ?: response("404 Not Found", "Content-Type: text/plain", "")
            it.getOutputStream().apply {
                write(reply.toByteArray())
                flush()
            }
        }
    }

    override fun close() = server.close()
}
