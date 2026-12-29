package com.ardia.browser

fun DevelopmentWebViewEngine.adopt(id: String, newId: String): Page? {
    val page = roster.page(id)?.takeIf { it.isLive } ?: return null
    if (!roster.rename(id, newId)) return null
    mediaKeeper.forget(id)
    inUse.renamed(id, newId)
    page.renamed(newId)
    mediaAway.forgot(id)
    return page
}
