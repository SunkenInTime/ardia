package com.ardia.browser

internal val DevelopmentWebViewEngine.mediaSettingsNow: PageMediaSettings get() = mediaSettings.current

internal fun DevelopmentWebViewEngine.floatChanged(floating: String?) {
    roster.allPages.forEach { it.pictureInPictureChangedForFullscreenScroll(floating == it.id) }
    if (floating == null) return mediaAway.cameBack()
    mediaAway.left(sparing = floating)
    if (!mediaKeepsPlaying()) roster.allPages.filter { it.id != floating }.forEach { it.pauseSound() }
}

internal fun DevelopmentWebViewEngine.floatControl(target: PageMediaFloatTarget.Selection, action: String, seconds: Double? = null): Boolean =
    roster.page(target.pageId)?.media?.floatingCommand(target.frame, target.element, target.generation, action, seconds) == true
