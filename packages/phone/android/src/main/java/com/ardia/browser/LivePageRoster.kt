package com.ardia.browser

interface DiscardablePage {
    val isLive: Boolean

    fun makeLive()

    fun discard()
}

class LivePageRoster<P : DiscardablePage>(limit: Int, private val kept: () -> PageMediaKeeper.Kept = { PageMediaKeeper.Kept.NONE }) {
    val limit: Int = maxOf(1, limit)
    private val recency = ArrayList<String>()
    private val pages = LinkedHashMap<String, P>()

    val liveIds: List<String> get() = recency.filter { pages[it]?.isLive == true }

    val mostRecent: String? get() = recency.lastOrNull()

    val allPages: Collection<P> get() = pages.values

    fun page(id: String): P? = pages[id]

    fun register(page: P, id: String) {
        pages[id] = page
    }

    fun rename(id: String, newId: String): Boolean {
        if (newId in pages) return false
        val page = pages.remove(id) ?: return false
        pages[newId] = page
        recency.replaceAll { if (it == id) newId else it }
        return true
    }

    fun activate(id: String) {
        val page = pages[id] ?: return
        recency.remove(id)
        recency.add(id)
        if (!page.isLive) page.makeLive()
        trim(keeping = id)
    }

    fun prime(id: String) {
        val page = pages[id] ?: return
        if (page.isLive) return
        val recent = mostRecent
        if (recent != null && recent != id && !hasRoomBeside(recent)) return
        if (id !in recency) recency.add((recency.size - 1).coerceAtLeast(0), id)
        page.makeLive()
        trim(keeping = recent ?: id)
    }

    fun remove(id: String): P? {
        recency.remove(id)
        val page = pages.remove(id) ?: return null
        if (page.isLive) page.discard()
        return page
    }

    fun retrim() {
        recency.lastOrNull()?.let(::trim)
    }

    fun discardAll(except: String?) {
        val firm = kept().underPressure
        for (id in recency) {
            if (id == except || id in firm) continue
            val page = pages[id] ?: continue
            if (page.isLive) page.discard()
        }
        recency.retainAll { it != except && it in firm && pages[it]?.isLive == true }
        if (except != null && pages[except]?.isLive == true) recency.add(except)
    }

    private fun held(): Set<String> = kept().let { it.firm + it.whileMemoryAllows }

    private fun hasRoomBeside(shown: String): Boolean {
        val held = held()
        val live = liveIds
        return live.size < limit || live.any { it != shown && it !in held }
    }

    private fun trim(keeping: String) {
        val live = liveIds.toMutableList()
        val held = held()
        while (live.size > limit) {
            val oldest = live.firstOrNull { it != keeping && it !in held } ?: break
            pages[oldest]?.discard()
            recency.remove(oldest)
            live.remove(oldest)
        }
    }
}
