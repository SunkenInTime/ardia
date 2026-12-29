package com.ardia.phone

data class AppIconAlias(val id: String, val className: String, val enabled: Boolean, val iconResource: Int = 0)

data class AppIconSwitch(val enable: String?, val disable: List<String>) {
    val changesNothing: Boolean get() = enable == null && disable.isEmpty()
}

object AppIconChoices {
    const val META_DATA = "com.ardia.phone.appIcon"
    const val DEFAULT = "default"
    private const val LONGEST_ID = 64

    fun choices(aliases: List<AppIconAlias>): List<String> = aliases.map { it.id }.distinct()

    fun current(aliases: List<AppIconAlias>): AppIconAlias? {
        val enabled = aliases.filter { it.enabled }
        return enabled.firstOrNull { it.id != DEFAULT } ?: enabled.firstOrNull()
    }

    fun currentId(aliases: List<AppIconAlias>): String = current(aliases)?.id ?: DEFAULT

    fun wanted(pending: String?, aliases: List<AppIconAlias>): String = pending?.let { offered(it, aliases) }?.id ?: currentId(aliases)

    fun pendingAfterChoosing(id: String, aliases: List<AppIconAlias>): String? = id.takeUnless { it == currentId(aliases) }

    fun offered(id: String, aliases: List<AppIconAlias>): AppIconAlias? {
        if (id.isEmpty() || id.length > LONGEST_ID) return null
        return aliases.firstOrNull { it.id == id }
    }

    fun repair(aliases: List<AppIconAlias>): AppIconSwitch? {
        val enabled = aliases.filter { it.enabled }
        if (enabled.size == 1) return null
        if (enabled.isEmpty()) return aliases.firstOrNull { it.id == DEFAULT }?.let { AppIconSwitch(enable = it.className, disable = emptyList()) }
        return switchTo(currentId(aliases), aliases)
    }

    fun switchTo(id: String, aliases: List<AppIconAlias>): AppIconSwitch? {
        val target = offered(id, aliases) ?: return null
        return AppIconSwitch(
            enable = target.className.takeUnless { target.enabled },
            disable = aliases.filter { it.enabled && it.className != target.className }.map { it.className }.distinct(),
        )
    }
}
