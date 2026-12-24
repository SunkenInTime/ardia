package com.ardia.android.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.ardia.android.theme.LocalMaterialDesign

const val FLAT_EDGE = 0.5f

@Composable
fun liftOf(material: Dp): Dp = if (LocalMaterialDesign.current) material else 0.dp

@Composable
fun flatEdge(): BorderStroke? = if (LocalMaterialDesign.current) null else BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = FLAT_EDGE))

@Composable
fun Modifier.lifted(material: Dp, shape: Shape): Modifier = flatEdge()?.let { border(it, shape) } ?: shadow(material, shape)
