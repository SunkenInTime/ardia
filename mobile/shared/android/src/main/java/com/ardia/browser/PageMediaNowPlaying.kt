package com.ardia.browser

data class PageMediaSessionItem(
    val pageId: String,
    val isPrivate: Boolean,
    val playing: Boolean,
    val hasVideo: Boolean,
    val title: String,
    val artist: String,
    val artworkUrl: String?,
    val durationMs: Long?,
    val positionMs: Long,
    val rate: Float,
    val sampledAtWallMs: Double,
    val startedAtWallMs: Double,
    val canPrevious: Boolean,
    val canNext: Boolean,
    val ended: Boolean = false,
    val playback: Int = 0,
    val frame: String = "",
    val bare: Boolean = false,
    val resumeUntil: Long? = null,
    val controlUntil: Long? = null,
    val controlPending: Boolean = false,
    val controlSuppressed: Boolean = false,
)

class PageMediaNowPlaying {
    private val latest = LinkedHashMap<String, PageMediaSessionItem>()

    fun take(payload: Map<String, Any?>): Boolean {
        if (payload["name"] != PageMediaPublisher.EVENT) return false
        val pageId = payload["pageId"] as? String ?: return false
        val before = front()
        val item = item(pageId, payload)
        if (item == null) latest.remove(pageId) else latest[pageId] = item
        return front() != before
    }

    fun of(pageId: String): PageMediaSessionItem? = latest[pageId]

    fun forget(pageId: String): Boolean {
        val before = front()
        latest.remove(pageId)
        return front() != before
    }

    fun front(valid: (PageMediaSessionItem) -> Boolean = { true }): PageMediaSessionItem? =
        latest.values.filter(valid).maxWithOrNull(compareBy<PageMediaSessionItem> { it.playing }.thenBy { it.startedAtWallMs })


    private fun item(pageId: String, payload: Map<String, Any?>): PageMediaSessionItem? {
        val state = payload["state"]
        if (state != PageMediaState.Playing.wire && state != PageMediaState.Paused.wire) return null
        val duration = (payload["duration"] as? Number)?.toDouble()?.takeIf { it.isFinite() && it > 0 }
        return PageMediaSessionItem(
            pageId = pageId,
            isPrivate = payload["isPrivate"] == true,
            playing = state == PageMediaState.Playing.wire,
            hasVideo = payload["hasVideo"] == true,
            title = payload["title"] as? String ?: "",
            artist = payload["artist"] as? String ?: "",
            artworkUrl = payload["artworkUrl"] as? String,
            durationMs = duration?.let { (it * 1000).toLong() },
            positionMs = (((payload["position"] as? Number)?.toDouble() ?: 0.0) * 1000).toLong().coerceAtLeast(0),
            rate = ((payload["rate"] as? Number)?.toFloat() ?: 1f).takeIf { it.isFinite() && it >= 0 } ?: 1f,
            sampledAtWallMs = (payload["at"] as? Number)?.toDouble() ?: 0.0,
            startedAtWallMs = (payload["startedAt"] as? Number)?.toDouble() ?: 0.0,
            canPrevious = payload["canPrevious"] == true,
            canNext = payload["canNext"] == true,
            ended = payload["ended"] == true,
            playback = (payload["playback"] as? Number)?.toInt()?.takeIf { it > 0 } ?: 0,
            frame = payload["frame"] as? String ?: "",
            resumeUntil = (payload["resumeUntil"] as? Number)?.toLong(),
            controlUntil = (payload["controlUntil"] as? Number)?.toLong(),
            controlPending = payload["controlPending"] == true,
            controlSuppressed = payload["controlSuppressed"] == true,
        )
    }
}

data class PageMediaSessionView(
    val title: String,
    val artist: String?,
    val artworkUrl: String?,
    val durationMs: Long?,
    val positionMs: Long,
    val playing: Boolean,
    val skipMs: Long,
    val canPrevious: Boolean,
    val canNext: Boolean,
    val speed: Float = 1f,
    val moving: Boolean = false,
    val bare: Boolean = false,
    val canResume: Boolean = false,
) {
    companion object {
        const val INCOGNITO_TITLE = "Playing in Incognito"

        fun of(item: PageMediaSessionItem, skipSeconds: Int, host: (String) -> String, pageTitle: (String) -> String, nowWallMs: Double): PageMediaSessionView {
            val moving = item.playing && item.rate > 0f
            val speed = if (item.rate > 0f) item.rate else 1f
            val moved = if (moving) ((nowWallMs - item.sampledAtWallMs).coerceAtLeast(0.0) * item.rate).toLong() else 0L
            val position = (item.positionMs + moved).let { at -> item.durationMs?.let { at.coerceAtMost(it) } ?: at }
            val skip = (PageMediaFrames.skipSeconds(skipSeconds.toDouble()) ?: PageMediaFrames.SKIP_CHOICES[1]) * 1000L
            if (item.isPrivate) {
                return PageMediaSessionView(INCOGNITO_TITLE, null, null, item.durationMs, position, item.playing, skip, item.canPrevious, item.canNext, speed, moving, item.bare, item.resumeUntil != null)
            }
            val site = host(item.pageId)
            val title = item.title.ifEmpty { pageTitle(item.pageId) }.ifEmpty { site }
            val artist = item.artist.ifEmpty { site }.takeIf { it.isNotEmpty() && it != title }
            return PageMediaSessionView(title, artist, item.artworkUrl, item.durationMs, position, item.playing, skip, item.canPrevious, item.canNext, speed, moving, item.bare, item.resumeUntil != null)
        }
    }
}
