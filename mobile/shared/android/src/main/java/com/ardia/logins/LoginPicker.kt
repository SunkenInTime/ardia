package com.ardia.logins

import android.app.Activity
import android.content.res.Configuration
import androidx.activity.ComponentDialog
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.ardia.browser.R

object LoginPicker {
    fun show(activity: Activity, site: String, entries: List<LoginEntry>, onPick: (LoginEntry) -> Unit, onDismiss: () -> Unit): ComponentDialog? {
        if (activity.isFinishing || activity.isDestroyed) return null
        val dark = (activity.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        val dialog = ComponentDialog(activity)
        var picked = false
        val view = ComposeView(activity).apply {
            setContent {
                MaterialTheme(colorScheme = if (dark) darkColorScheme() else lightColorScheme()) {
                    Surface(shape = RoundedCornerShape(28.dp), tonalElevation = 6.dp) {
                        Column(Modifier.padding(vertical = 20.dp)) {
                            Text(site, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp))
                            LazyColumn(Modifier.heightIn(max = 360.dp)) {
                                items(entries) { entry ->
                                    val name = LoginOrigin.shown(entry.username).ifEmpty { activity.getString(R.string.ardia_logins_no_username) }
                                    Column(
                                        Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable(role = Role.Button) {
                                            if (picked) return@clickable
                                            picked = true
                                            dialog.setOnDismissListener(null)
                                            dialog.dismiss()
                                            onPick(entry)
                                        }.padding(horizontal = 24.dp, vertical = 10.dp),
                                    ) {
                                        Text(name, style = MaterialTheme.typography.bodyLarge)
                                        entry.profile?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        dialog.setContentView(view)
        dialog.window?.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT))
        dialog.setOnDismissListener { if (!picked) onDismiss() }
        return runCatching { dialog.show() }.map { dialog }.getOrNull()
    }
}
