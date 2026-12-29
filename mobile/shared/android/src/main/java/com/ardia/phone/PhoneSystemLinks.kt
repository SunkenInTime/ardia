package com.ardia.phone

import android.app.SearchManager
import android.content.Intent
import android.net.Uri
import com.ardia.appmodel.SystemLink
import com.ardia.browser.BrowserUrl

object PhoneSystemLinks {
    const val SOURCE_EXTRA = "com.ardia.SOURCE"
    private const val HANDLED_EXTRA = "com.ardia.phone.LINK_HANDLED"
    private const val INBOX_HOST = "inbox"
    private const val QUEUE_LIMIT = 20
    const val LONGEST_LINK = 32 * 1024
    private const val LONGEST_TEXT = 64 * 1024
    private const val LONGEST_QUERY = 2048

    fun fitsLink(link: String): Boolean = link.length <= LONGEST_LINK && link.toByteArray(Charsets.UTF_8).size <= LONGEST_LINK

    fun sharedSearch(text: String): SystemLink.Search = SystemLink.Search(PagePayloads.clampText(text, LONGEST_QUERY))

    private val sharedLink = Regex("(?i)\\bhttps?://[^\\s<>\"]+")
    private const val TRAILING = ".,;:!?)]}'\""

    fun interface Listener {
        fun link(payload: Map<String, Any?>)
    }

    @Volatile
    private var linkKey: String? = null

    fun trustLinksSignedWith(key: String?) {
        linkKey = key
    }

    private val lock = Any()
    private val queued = ArrayDeque<Map<String, Any?>>()
    private val held = ArrayDeque<Map<String, Any?>>()
    private var heldFile: java.io.File? = null
    private var listener: Listener? = null

    fun keepHeldIn(file: java.io.File) = synchronized(lock) {
        heldFile = file
        held.clear()
        held.addAll(HeldLinks.read(file).takeLast(QUEUE_LIMIT).map { it + ("replayed" to true) })
    }

    private fun persistHeld() {
        val file = heldFile ?: return
        runCatching { HeldLinks.write(file, held.toList()) }
    }

    private fun takeAllLocked(): List<Map<String, Any?>> {
        val all = ArrayList(held) + ArrayList(queued)
        val hadHeld = held.isNotEmpty()
        held.clear()
        queued.clear()
        if (hadHeld) persistHeld()
        return all
    }

    @Volatile
    private var holding: () -> Boolean = { false }

    fun holdWhile(predicate: () -> Boolean) {
        holding = predicate
    }

    fun release() {
        if (holding()) return
        val (current, waiting) = synchronized(lock) {
            val current = listener ?: return
            current to takeAllLocked()
        }
        waiting.forEach { runCatching { current.link(it) } }
    }

    fun link(intent: Intent?): Map<String, Any?>? {
        intent ?: return null
        return when (intent.action) {
            Intent.ACTION_VIEW -> intent.data?.let { view(it, intent.getStringExtra(SOURCE_EXTRA), LinkKey.matches(intent.getStringExtra(LinkKey.EXTRA), linkKey)) }
            Intent.ACTION_WEB_SEARCH, Intent.ACTION_SEARCH -> words(intent.getStringExtra(SearchManager.QUERY), "intent") ?: payload(SystemLink.Search(null), "intent")
            Intent.ACTION_PROCESS_TEXT -> words(intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)?.toString(), "intent")
            Intent.ACTION_SEND -> shared(intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString())
            else -> null
        }
    }

    fun receive(intent: Intent?, restored: Boolean = false) {
        intent ?: return
        if (restored || intent.getBooleanExtra(HANDLED_EXTRA, false)) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val payload = link(intent) ?: return
        intent.putExtra(HANDLED_EXTRA, true)
        deliver(payload)
    }

    fun activityStarted(intent: Intent?, restored: Boolean) {
        if (!restored) synchronized(lock) { queued.clear() }
        receive(intent, restored)
    }

    fun takeInitial(): Map<String, Any?>? = if (holding()) null else synchronized(lock) {
        held.removeFirstOrNull()?.also { persistHeld() } ?: queued.removeFirstOrNull()
    }

    fun listen(listener: Listener): Listener {
        val waiting = synchronized(lock) {
            this.listener = listener
            if (holding()) emptyList() else takeAllLocked()
        }
        waiting.forEach { runCatching { listener.link(it) } }
        return listener
    }

    fun stopListening(listener: Listener) = synchronized(lock) {
        if (this.listener === listener) this.listener = null
    }

    internal fun forgetForTests() = synchronized(lock) {
        queued.clear()
        held.clear()
        heldFile = null
        listener = null
        linkKey = null
        holding = { false }
    }

    private fun deliver(payload: Map<String, Any?>) {
        val current = synchronized(lock) {
            listener?.takeUnless { holding() } ?: run {
                if (holding()) {
                    if (held.size >= QUEUE_LIMIT) held.removeFirst()
                    held.addLast(payload + ("replayed" to true))
                    persistHeld()
                } else {
                    if (queued.size >= QUEUE_LIMIT) queued.removeFirst()
                    queued.addLast(payload)
                }
                null
            }
        }
        current?.let { runCatching { it.link(payload) } }
    }

    private fun view(uri: Uri, declaredSource: String?, signed: Boolean): Map<String, Any?>? {
        val scheme = uri.scheme?.lowercase() ?: return null
        if (!fitsLink(uri.toString())) return null
        if (scheme == "http" || scheme == "https") {
            val source = if (signed && declaredSource == "extension") "extension" else "web"
            return mapOf("kind" to "open", "url" to uri.toString(), "source" to source)
        }
        if (scheme != SystemLink.SCHEME) return null
        val source = when {
            !signed -> "system"
            declaredSource == "shortcut" -> "shortcut"
            else -> "extension"
        }
        if (uri.host?.lowercase() == INBOX_HOST) return mapOf("kind" to "inbox", "source" to source)
        return SystemLink.parse(uri.toString())?.takeIf(SyncOffer::allows)?.let { payload(it, source) }
    }

    private fun words(text: String?, source: String): Map<String, Any?>? {
        val trimmed = text?.take(LONGEST_TEXT)?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        if (!trimmed.contains(' ') && BrowserUrl.isWeb(trimmed)) return mapOf("kind" to "open", "url" to trimmed, "source" to source)
        return payload(sharedSearch(trimmed), source)
    }

    private fun shared(text: String?): Map<String, Any?>? {
        val clean = text?.take(LONGEST_TEXT)?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val link = sharedLink.find(clean)?.value?.trimEnd { it in TRAILING }?.takeIf { it.substringAfter("://").isNotEmpty() }
        if (link != null) return mapOf("kind" to "open", "url" to link, "source" to "share")
        return words(clean, "share")
    }

    fun payload(link: SystemLink, source: String): Map<String, Any?> = when (link) {
        is SystemLink.Search -> if (link.query == null) mapOf("kind" to "search", "source" to source) else mapOf("kind" to "search", "query" to link.query, "source" to source)
        SystemLink.VoiceSearch -> mapOf("kind" to "voiceSearch", "source" to source)
        SystemLink.Incognito -> mapOf("kind" to "incognito", "source" to source)
        is SystemLink.Open -> mapOf("kind" to "open", "url" to link.url, "source" to source)
        is SystemLink.Tab -> mapOf("kind" to "tab", "id" to link.id, "source" to source)
        SystemLink.MacTabs -> mapOf("kind" to "macTabs", "source" to source)
    }
}
