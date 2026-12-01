package org.bluefin.android

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

private val Navy = Color(0xFF061727)
private val Silver = Color(0xFFCCD0D3)
private val Periwinkle = Color(0xFF8289A5)

private val LogoLight = lightColorScheme(
    primary = Periwinkle, onPrimary = Navy,
    primaryContainer = Periwinkle, onPrimaryContainer = Navy,
    secondary = Periwinkle, onSecondary = Navy,
    secondaryContainer = Periwinkle, onSecondaryContainer = Navy,
    tertiary = Periwinkle, onTertiary = Navy,
    tertiaryContainer = Periwinkle, onTertiaryContainer = Navy,
    background = Silver, onBackground = Navy,
    surface = Silver, onSurface = Navy, surfaceVariant = Silver, onSurfaceVariant = Navy,
    outline = Navy, outlineVariant = Periwinkle,
    inverseSurface = Navy, inverseOnSurface = Silver, inversePrimary = Periwinkle,
    surfaceTint = Color.Transparent, scrim = Navy,
    error = Navy, onError = Silver, errorContainer = Periwinkle, onErrorContainer = Navy,
    surfaceBright = Silver, surfaceDim = Silver,
    surfaceContainerLowest = Silver, surfaceContainerLow = Silver, surfaceContainer = Silver,
    surfaceContainerHigh = Silver, surfaceContainerHighest = Silver,
)

private val LogoDark = darkColorScheme(
    primary = Periwinkle, onPrimary = Navy,
    primaryContainer = Periwinkle, onPrimaryContainer = Navy,
    secondary = Periwinkle, onSecondary = Navy,
    secondaryContainer = Periwinkle, onSecondaryContainer = Navy,
    tertiary = Periwinkle, onTertiary = Navy,
    tertiaryContainer = Periwinkle, onTertiaryContainer = Navy,
    background = Navy, onBackground = Silver,
    surface = Navy, onSurface = Silver, surfaceVariant = Navy, onSurfaceVariant = Silver,
    outline = Silver, outlineVariant = Periwinkle,
    inverseSurface = Silver, inverseOnSurface = Navy, inversePrimary = Navy,
    surfaceTint = Color.Transparent, scrim = Navy,
    error = Periwinkle, onError = Navy, errorContainer = Periwinkle, onErrorContainer = Navy,
    surfaceBright = Navy, surfaceDim = Navy,
    surfaceContainerLowest = Navy, surfaceContainerLow = Navy, surfaceContainer = Navy,
    surfaceContainerHigh = Navy, surfaceContainerHighest = Navy,
)

@Composable
internal fun bluefinColorScheme(): ColorScheme = bluefinColorScheme(isSystemInDarkTheme())

internal fun bluefinColorScheme(dark: Boolean): ColorScheme = if (dark) LogoDark else LogoLight

/** The actual app window controls the experience, including rotation and split-screen resizing. */
internal fun bluefinUsesTelevisionLayout(width: Float, height: Float): Boolean =
    width > 0 && height > 0 && width > height
