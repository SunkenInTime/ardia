package com.ardia.phone

object HostTrips {
    @Volatile
    var awaitingResult = false
        private set

    fun <T> forResult(start: () -> T): T {
        awaitingResult = true
        return try {
            start()
        } catch (failure: Throwable) {
            awaitingResult = false
            throw failure
        }
    }

    fun <T> forRequest(requestCode: Int, start: () -> T): T = if (requestCode < 0) start() else forResult(start)

    fun returned() {
        awaitingResult = false
    }
}
