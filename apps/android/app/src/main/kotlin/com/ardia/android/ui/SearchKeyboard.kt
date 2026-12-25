package com.ardia.android.ui

internal data class SearchKeyboard(val searching: Boolean = false, val stillLeaving: Boolean = true) {
    fun searchIs(open: Boolean): SearchKeyboard = SearchKeyboard(searching = open, stillLeaving = open || stillLeaving)

    fun left(): SearchKeyboard = if (searching) this else copy(stillLeaving = false)

    fun pageMakesRoomFor(targetHeight: Int): Boolean = !searching && !stillLeaving && targetHeight > 0

    companion object {
        const val LEAVE_MILLIS = 500L
    }
}
