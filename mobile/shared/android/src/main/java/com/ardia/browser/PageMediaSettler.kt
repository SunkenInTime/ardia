package com.ardia.browser

class PageMediaSettler(
    private val keeper: PageMediaKeeper,
    private val roster: LivePageRoster<*>,
    private val clock: () -> Long,
    private val scheduleAt: (Long?) -> Unit,
    private val parkAll: (now: Long) -> Unit,
    private val refresh: (id: String) -> Unit,
) {
    fun settle() {
        val now = clock()
        roster.retrim()
        parkAll(now)
        for (id in keeper.refreshDue(now)) {
            keeper.refreshed(id, now)
            refresh(id)
        }
        scheduleAt(keeper.nextCheckAt(now))
    }
}
