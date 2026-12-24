package com.ardia.browser

class PageMediaKeeper {
    data class Claim(val playing: Boolean, val hasVideo: Boolean, val startedAt: Long, val pausedAt: Long?, val ended: Boolean = false, val resumeUntil: Long? = null)

    data class Kept(val firm: Set<String>, val whileMemoryAllows: Set<String>, val underPressure: Set<String>) {
        fun alsoKeeping(ids: Set<String>): Kept = if (ids.isEmpty()) this else Kept(firm + ids, whileMemoryAllows, underPressure + ids)

        companion object {
            val NONE = Kept(emptySet(), emptySet(), emptySet())
        }
    }

    private class Heard(val claim: Claim, val at: Long, var askedAt: Long)

    private val claims = HashMap<String, Heard>()
    private val playAsked = HashMap<String, Long>()
    private val lingering = HashMap<String, Long>()

    fun claim(id: String, claim: Claim?, now: Long) {
        if (claim == null) {
            if (claims.remove(id)?.claim?.hasVideo == true) lingering[id] = now + LINGER_MS
            return
        }
        lingering.remove(id)
        claims[id] = Heard(claim, now, now)
        if (claim.playing) playAsked.remove(id)
    }

    fun take(id: String, heard: PageMediaIntake.Heard<*>, now: Long): Boolean {
        val frame = heard.frame
        val at = frame?.updatedAt ?: now
        if (heard.publish) {
            claim(id, frame?.let { Claim(it.report.state == PageMediaState.Playing, it.report.hasVideo, it.startedAt, it.pausedAt, it.report.ended, heard.resumeUntil) }, at)
            return true
        }
        if (!heard.renewed) return false
        val held = claims[id] ?: return false
        claims[id] = Heard(held.claim, at, maxOf(held.askedAt, at))
        return true
    }

    private fun holdAfterPause(claim: Claim): Long = if (claim.ended) LINGER_MS else SoundHold.GRACE_MILLIS

    private fun heldPaused(now: Long): Pair<String, Long>? = claims.entries
        .mapNotNull { (id, heard) -> pausedHoldEnds(heard.claim)?.takeIf { it > now }?.let { Triple(id, it, heard.claim.pausedAt ?: 0L) } }
        .maxByOrNull { it.third }
        ?.let { it.first to it.second }

    private fun pausedHoldEnds(claim: Claim): Long? {
        if (!claim.hasVideo || claim.playing) return null
        return claim.resumeUntil ?: claim.pausedAt?.let { it + holdAfterPause(claim) }
    }

    fun forget(id: String) {
        claims.remove(id)
        playAsked.remove(id)
        lingering.remove(id)
    }

    fun controlsHeld(now: Long): Boolean = claims.values.any { (it.claim.resumeUntil ?: Long.MIN_VALUE) > now }

    fun visibleHold(now: Long, keepsPlaying: Boolean): String? {
        lingering.entries.removeAll { it.value <= now }
        if (!keepsPlaying) return null
        val video = claims.entries.filter { it.value.claim.hasVideo }
        video.filter { fresh(it.value, now) }.maxByOrNull { it.value.claim.startedAt }?.let { return it.key }
        heldPaused(now)?.let { return it.first }
        return lingering.maxByOrNull { it.value }?.key
    }

    private fun fresh(heard: Heard, now: Long): Boolean = heard.claim.playing && now - heard.at < CLAIM_LIFETIME_MS

    fun kept(now: Long): Kept {
        val firm = claims.entries
            .filter { fresh(it.value, now) }
            .sortedByDescending { it.value.claim.startedAt }
            .take(MOST_PLAYING)
            .map { it.key }
        val paused = claims.entries
            .filter { !it.value.claim.playing && now - (it.value.claim.pausedAt ?: now) < PAUSED_FOR_MS }
            .sortedByDescending { it.value.claim.pausedAt ?: 0L }
            .take(PAUSED_SLOTS)
            .map { it.key }
        val controls = claims.entries.filter { (it.value.claim.resumeUntil ?: Long.MIN_VALUE) > now }.sortedByDescending { it.value.claim.pausedAt ?: 0L }.take(PAUSED_SLOTS).map { it.key }
        return Kept((firm + controls).toSet(), paused.toSet(), (firm.take(1) + controls.take(1)).toSet())
    }

    fun parks(id: String, now: Long): Boolean {
        val heard = claims[id]
        if (heard != null && heard.claim.hasVideo && id in kept(now).firm) return true
        if (heard?.claim?.hasVideo == true && (heard.claim.resumeUntil ?: Long.MIN_VALUE) > now) return true
        return (playAsked[id] ?: Long.MIN_VALUE) > now
    }

    fun playAsked(id: String, now: Long) {
        playAsked[id] = now + PLAY_CONFIRM_MS
    }

    fun playRefused(id: String) {
        playAsked.remove(id)
    }

    fun refreshDue(now: Long): List<String> {
        val firm = kept(now).firm
        return firm.filter { id -> claims[id]?.let { it.claim.playing && now - maxOf(it.at, it.askedAt) >= REFRESH_MS } == true }
    }

    fun refreshed(id: String, now: Long) {
        claims[id]?.askedAt = now
    }

    fun nextCheckAt(now: Long): Long? {
        val times = ArrayList<Long>()
        val kept = kept(now)
        for ((id, heard) in claims) {
            if (fresh(heard, now)) times += heard.at + CLAIM_LIFETIME_MS
            if (id in kept.firm && heard.claim.playing) times += maxOf(heard.at, heard.askedAt) + REFRESH_MS
            val pausedAt = heard.claim.pausedAt
            if (id in kept.whileMemoryAllows && pausedAt != null) times += pausedAt + PAUSED_FOR_MS
        }
        for (until in playAsked.values) if (until > now) times += until
        heldPaused(now)?.let { times += it.second }
        for (until in lingering.values) if (until > now) times += until
        return times.minOrNull()
    }

    companion object {
        const val MOST_PLAYING = 2
        const val PAUSED_SLOTS = 2
        const val PAUSED_FOR_MS = 600_000L
        const val CLAIM_LIFETIME_MS = 60_000L
        const val REFRESH_MS = 20_000L
        const val PLAY_CONFIRM_MS = 3_000L
        const val LINGER_MS = 1_000L
    }
}
