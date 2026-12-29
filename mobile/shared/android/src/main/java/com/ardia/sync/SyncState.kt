package com.ardia.sync

data class SyncState(
    val phase: SyncPhase = SyncPhase.Off,
    val statusText: String = "Off",
    val isEnabled: Boolean = false,
    val isDemo: Boolean = false,
    val pendingDownloads: Int = 0,
    val lastSynced: Long? = null,
    val folderName: String? = null,
    val deviceName: String = SyncMeta.DEFAULT_DEVICE_NAME,
    val selectedProfileId: String? = null,
    val selectionSequence: Int = 0,
    val isSyncing: Boolean = false,
    val usesGoogleDrive: Boolean = false,
    val skippedOversized: Map<String, Int> = emptyMap(),
) {
    val words: SyncStatusWords get() = SyncStatusWords(phase, statusText, isEnabled, skippedOversized.isNotEmpty())
}

internal fun SyncDevice.toSyncState(
    selectedProfileId: String?,
    skippedOversized: Map<String, Int>,
    timers: SyncTimers,
    selectionSequence: Int,
): SyncState = SyncState(
    phase = phase,
    statusText = SyncStatusText.of(phase, lastSynced, pendingDownloads, timers.now(), skippedOversized, usesGoogleDrive),
    skippedOversized = skippedOversized,
    isEnabled = isEnabled,
    isDemo = isDemo,
    pendingDownloads = pendingDownloads,
    lastSynced = lastSynced,
    folderName = folderName,
    usesGoogleDrive = usesGoogleDrive,
    deviceName = deviceName,
    selectedProfileId = selectedProfileId,
    selectionSequence = selectionSequence,
)

internal fun SyncState.forDisplay(updatingShown: Boolean, cycling: Boolean, timers: SyncTimers): SyncState {
    val shown = if (updatingShown && phase == SyncPhase.Updated) {
        copy(
            phase = SyncPhase.Updating,
            statusText = SyncStatusText.of(SyncPhase.Updating, lastSynced, pendingDownloads, timers.now(), skippedOversized),
        )
    } else {
        this
    }
    return shown.copy(isSyncing = cycling)
}
