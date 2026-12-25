package com.ardia.android.ui

internal enum class RestorePhase { Waiting, AwaitFrame, Failed }

internal fun restorePhase(failed: Boolean, visibleCommits: Long): RestorePhase = when {
    failed -> RestorePhase.Failed
    visibleCommits > 0L -> RestorePhase.AwaitFrame
    else -> RestorePhase.Waiting
}

internal enum class RestoreCover { Hidden, Progress, Picture }

internal fun RestorePhase.cover(
    restoring: Boolean,
    isPrivate: Boolean,
    browsing: Boolean,
    selectedId: String?,
    restoredId: String?,
    hasRequest: Boolean,
): RestoreCover = when {
    !restoring || !browsing || restoredId == null || selectedId != restoredId -> RestoreCover.Hidden
    hasRequest || this == RestorePhase.Failed -> RestoreCover.Hidden
    isPrivate -> RestoreCover.Progress
    else -> RestoreCover.Picture
}
