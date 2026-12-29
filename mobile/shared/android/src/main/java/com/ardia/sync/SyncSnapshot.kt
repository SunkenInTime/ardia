package com.ardia.sync

import kotlinx.serialization.Serializable

@Serializable
data class SyncSnapshot(
    val devices: List<SyncedDevice> = emptyList(),
    val profiles: List<SyncedProfile> = emptyList(),
    val search: SyncedSearch? = null,
    val look: SyncedLook? = null,
    val syncedAt: Long? = null,
    val logins: List<SyncedLoginOwner>? = null,
    val loginsTruncated: Boolean = false,
) {
    val defaultProfile: SyncedProfile? get() = profiles.firstOrNull { it.isDefault } ?: profiles.firstOrNull()

    fun profile(syncId: String?): SyncedProfile? = syncId?.let { id -> profiles.firstOrNull { it.syncId == id } } ?: defaultProfile

    fun sameAs(other: SyncSnapshot): Boolean = copy(syncedAt = other.syncedAt) == other

    fun devicesThatReceiveTabs(profileSyncId: String?): List<SyncedDevice> {
        val profile = profile(profileSyncId) ?: return emptyList()
        return profile.sendTargets.orEmpty().mapNotNull { id -> devices.firstOrNull { it.id == id && it.canReceiveTabs && !it.isCurrent } }
    }

    val devicesInOrder: List<SyncedDevice>
        get() = devices.sortedWith(compareBy<SyncedDevice> { it.isCurrent }.thenByDescending { it.lastSeen ?: Double.NEGATIVE_INFINITY })

    companion object {
        val empty = SyncSnapshot()
    }
}

@Serializable
data class SyncedDevice(
    val id: String,
    val name: String,
    val kind: String,
    val lastSeen: Double? = null,
    val isCurrent: Boolean,
    val canReceiveTabs: Boolean,
) {
    companion object {
        const val MAC = "mac"
        const val PHONE = "phone"
    }
}

@Serializable
data class SyncedProfile(
    val syncId: String,
    val name: String,
    val color: String? = null,
    val icon: String? = null,
    val isDefault: Boolean,
    val theme: SyncedTheme? = null,
    val deviceTabs: List<DeviceTabs> = emptyList(),
    val pinned: PinnedArea = PinnedArea(),
    val bookmarks: List<BookmarkItem> = emptyList(),
    val history: List<HistoryItem> = emptyList(),
    val sendTargets: List<String>? = null,
    val loginsOwner: String? = null,
)

@Serializable
data class SyncedLogin(val origin: String, val username: String, val sealed: String)

@Serializable
data class SyncedLoginOwner(val owner: String, val logins: List<SyncedLogin> = emptyList())

@Serializable
data class SyncedTheme(
    val colors: List<String>,
    val darkColors: List<String>? = null,
    val mode: String? = null,
    val look: SyncedThemeLook? = null,
    val dark: SyncedThemeLook? = null,
)

@Serializable
data class SyncedThemeLook(
    val stops: List<SyncedThemeStop>,
    val intensity: Double = 0.6,
    val grain: Double = 0.0,
    val texture: String = "grain",
    val translucency: Double = 1.0,
    val angle: Double? = null,
)

@Serializable
data class SyncedThemeStop(val color: SyncedThemeColor, val x: Double = 0.5, val y: Double = 0.5)

@Serializable
data class SyncedThemeColor(val r: Double, val g: Double, val b: Double, val a: Double = 1.0)

@Serializable
data class DeviceTabs(val deviceId: String, val deviceName: String, val kind: String, val tabs: List<RemoteTab>)

@Serializable
data class RemoteTab(val url: String, val title: String) {
    val id: String get() = url + "\n" + title
}

@Serializable
data class PinnedArea(val tiles: List<PinnedTile> = emptyList(), val sections: List<PinnedSection> = emptyList()) {
    val isEmpty: Boolean get() = tiles.isEmpty() && sections.isEmpty()
}

@Serializable
data class PinnedTile(val key: String, val title: String, val url: String, val icon: String? = null, val folder: List<PinnedTab>? = null)

@Serializable
data class PinnedTab(val key: String, val title: String, val url: String, val icon: String? = null)

@Serializable
data class PinnedSection(val tab: PinnedTab? = null, val group: PinnedGroup? = null) {
    val id: String get() = tab?.let { "t:${it.key}" } ?: "g:${group?.key}"
}

@Serializable
data class PinnedGroup(val key: String, val name: String, val icon: String? = null, val color: String? = null, val items: List<PinnedSection> = emptyList())

@Serializable
data class BookmarkItem(
    val key: String,
    val title: String,
    val url: String? = null,
    val added: Double,
    val root: String? = null,
    val children: List<BookmarkItem>? = null,
) {
    val isFolder: Boolean get() = url == null

    companion object {
        const val BAR = "bar"
        const val OTHER = "other"
    }
}

@Serializable
data class HistoryItem(val url: String, val title: String, val visits: Int, val lastVisit: Double)

@Serializable
data class SyncedLook(val interfaceStyle: String? = null, val appearance: String? = null) {
    val shownInterfaceStyle: String? get() = interfaceStyle?.takeIf { it in INTERFACE_STYLES }

    val shownAppearance: String? get() = appearance?.takeIf { it in APPEARANCES }

    companion object {
        val INTERFACE_STYLES = setOf("glass", "classic")
        val APPEARANCES = setOf("auto", "light", "dark")
    }
}

@Serializable
data class SyncedSearch(val engineId: String, val customURL: String? = null, val customEngines: List<CustomEngine> = emptyList()) {
    @Serializable
    data class CustomEngine(val id: String, val name: String, val keyword: String, val url: String)
}

data class ReceivedTab(
    val key: String,
    val url: String,
    val title: String,
    val fromDevice: String,
    val sentAt: Long,
    val profileSyncId: String,
    val fromDeviceId: String,
)

data class LocalTabRecord(val url: String, val title: String, val lastActive: Long, val profileSyncId: String?, val isPrivate: Boolean = false)

data class LocalVisitRecord(val url: String, val title: String, val visitedAt: List<Long>, val profileSyncId: String?, val isPrivate: Boolean = false)

data class HistoryRemoval(val profileSyncId: String?, val urls: Set<String>, val includesUnassigned: Boolean = false)

sealed interface SyncPhase {
    data object Off : SyncPhase
    data object Starting : SyncPhase
    data object Updating : SyncPhase
    data object Updated : SyncPhase
    data class Stalled(val message: String) : SyncPhase
    data object Offline : SyncPhase
    data object NeedsFolderAccess : SyncPhase
    data object Locked : SyncPhase
    data object Reset : SyncPhase
}

class LocalBrowsingNotReady : IllegalStateException("the phone's browsing data is not ready to read")

interface LocalBrowsingSource {
    fun syncedTabs(): List<LocalTabRecord>

    fun syncedVisits(since: Long): List<LocalVisitRecord>

    fun syncedVisits(urls: Set<String>): List<LocalVisitRecord> =
        syncedVisits(System.currentTimeMillis() - SyncService.HISTORY_WINDOW_MS).filter { it.url in urls }

    fun removeVisits(urls: Set<String>, profileSyncId: String?)

    fun receive(tabs: List<ReceivedTab>): Boolean

    fun <T> readingTogether(block: () -> T): T = block()
}
