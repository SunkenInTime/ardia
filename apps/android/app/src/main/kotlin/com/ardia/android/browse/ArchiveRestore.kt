package com.ardia.android.browse

import com.ardia.android.core.CoreStore
import com.ardia.mobile.TabAction
import kotlinx.coroutines.flow.MutableStateFlow

internal class ArchiveRestore(
    private val store: CoreStore,
    private val archiveOpen: MutableStateFlow<Boolean>,
    private val show: (String) -> Unit,
    private val fetch: suspend (String) -> Boolean = store::fetchArchived,
) {
    suspend fun restore(id: String) {
        val selected = store.snapshot.value.selectedId
        if (!fetch(id)) return
        val stillHere = archiveOpen.value && store.snapshot.value.selectedId == selected
        store.apply(TabAction.RestoreArchived(id, selecting = stillHere)) ?: return
        if (!stillHere) return
        if (store.snapshot.value.open.any { it.id == id }) show(id)
        archiveOpen.value = false
    }
}
