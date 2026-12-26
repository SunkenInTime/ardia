package com.ardia.android.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import com.ardia.android.browse.SearchSession
import com.ardia.mobile.CancelToken
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal const val REMOTE_SUGGESTION_PAUSE_MS = 160L

internal data class OpenSearch(val session: SearchSession, val incognito: Boolean)

@Composable
internal fun SuggestWhileOpen(
    search: OpenSearch,
    leaving: Boolean,
    query: String,
    preventInline: Boolean,
    scope: Any?,
    clear: () -> Unit,
    local: suspend (CancelToken) -> Boolean,
    remote: suspend (CancelToken) -> Unit,
    failed: () -> Unit,
) {
    LaunchedEffect(search.session.serial, leaving, query, search.incognito, preventInline, scope) {
        if (leaving || scope != null) return@LaunchedEffect
        if (query.isBlank()) {
            clear()
            return@LaunchedEffect
        }
        val token = CancelToken()
        try {
            if (!local(token)) return@LaunchedEffect
            if (!search.incognito) {
                withContext(Dispatchers.Main) { delay(REMOTE_SUGGESTION_PAUSE_MS) }
                remote(token)
            }
        } catch (cancelled: CancellationException) {
            token.cancel()
            throw cancelled
        } catch (error: Exception) {
            token.cancel()
            failed()
        }
    }
}
