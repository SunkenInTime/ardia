package com.ardia.android.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics

internal fun fieldLabel(label: String): @Composable (@Composable () -> Unit) -> Unit = { field ->
    Box(propagateMinConstraints = true) {
        field()
        Box(Modifier.matchParentSize().semantics { contentDescription = label })
    }
}
