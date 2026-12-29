package com.ardia.browser

class ShownPage internal constructor() {
    var visible: () -> Set<String> = { emptySet() }
    private var id: String? = null
    private var inFront = false

    internal fun isShown(pageId: String): Boolean = inFront && id == pageId

    internal fun show(next: String?): String? {
        if (id == next) return null
        id = next
        return if (inFront) next else null
    }

    internal fun enterFront(): String? {
        if (inFront) return null
        inFront = true
        return id
    }

    internal fun leaveFront() {
        inFront = false
    }
}
