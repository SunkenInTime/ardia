package com.ardia.logins

interface LoginConditions {
    fun switchedOn(): Boolean

    fun capable(): Readiness

    fun lock(): Readiness
}

class DeviceConditions(
    private val switch: () -> Boolean,
    private val offered: () -> Boolean,
    private val worlds: () -> Boolean?,
    private val secure: () -> Boolean,
    private val answer: () -> Int?,
) : LoginConditions {
    override fun switchedOn(): Boolean = switch()

    override fun capable(): Readiness = try {
        when {
            !offered() -> Readiness.NOT_READY
            else -> when (worlds()) {
                true -> Readiness.READY
                false -> Readiness.NOT_READY
                null -> Readiness.UNKNOWN
            }
        }
    } catch (error: Exception) {
        Readiness.UNKNOWN
    }

    override fun lock(): Readiness = try {
        LoginStore.readinessOf(secure(), answer())
    } catch (error: Exception) {
        Readiness.UNKNOWN
    }
}
