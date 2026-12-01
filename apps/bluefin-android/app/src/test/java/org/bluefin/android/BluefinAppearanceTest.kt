package org.bluefin.android

import androidx.compose.ui.graphics.Color
import org.junit.Assert.*
import org.junit.Test

class BluefinAppearanceTest {
    private val navy = Color(0xFF061727)
    private val silver = Color(0xFFCCD0D3)
    private val periwinkle = Color(0xFF8289A5)

    @Test fun dayAndNightInvertTheExactNavyAndSilver() {
        val day = bluefinColorScheme(false)
        val night = bluefinColorScheme(true)
        assertEquals(silver, day.background); assertEquals(navy, day.onBackground)
        assertEquals(navy, night.background); assertEquals(silver, night.onBackground)
        assertEquals(day.background, night.onBackground)
        assertEquals(night.background, day.onBackground)
    }
    @Test fun selectedActionsUsePeriwinkleInBothAppearances() {
        for (dark in listOf(false, true)) {
            val colors = bluefinColorScheme(dark)
            assertEquals(periwinkle, colors.primary)
            assertEquals(periwinkle, colors.primaryContainer)
            assertEquals(periwinkle, colors.secondaryContainer)
        }
    }
    @Test fun appColorRolesDoNotFallBackToBlackWhiteOrDefaultMaterialColors() {
        val allowed = setOf(navy, silver, periwinkle)
        for (dark in listOf(false, true)) {
            val c = bluefinColorScheme(dark)
            assertTrue(listOf(c.primary, c.onPrimary, c.primaryContainer, c.onPrimaryContainer,
                c.secondary, c.onSecondary, c.secondaryContainer, c.onSecondaryContainer,
                c.tertiary, c.onTertiary, c.tertiaryContainer, c.onTertiaryContainer,
                c.background, c.onBackground, c.surface, c.onSurface, c.surfaceVariant, c.onSurfaceVariant,
                c.outline, c.outlineVariant, c.inverseSurface, c.inverseOnSurface, c.inversePrimary,
                c.error, c.onError, c.errorContainer, c.onErrorContainer,
                c.surfaceBright, c.surfaceDim, c.surfaceContainerLowest, c.surfaceContainerLow,
                c.surfaceContainer, c.surfaceContainerHigh, c.surfaceContainerHighest).all { it in allowed })
            assertEquals(Color.Transparent, c.surfaceTint)
        }
    }
    @Test fun everyLandscapeWindowUsesTheTelevisionExperienceRegardlessOfDeviceClass() {
        for ((width, height) in listOf(568f to 320f, 844f to 390f, 1024f to 768f, 1920f to 1080f)) {
            assertTrue(bluefinUsesTelevisionLayout(width, height))
            assertFalse(bluefinUsesTelevisionLayout(height, width))
        }
    }
    @Test fun portraitTabletsAndSquareWindowsKeepThePhoneNavigation() {
        assertFalse(bluefinUsesTelevisionLayout(1024f, 1366f))
        assertFalse(bluefinUsesTelevisionLayout(900f, 900f))
        assertFalse(bluefinUsesTelevisionLayout(0f, 0f))
    }
}
