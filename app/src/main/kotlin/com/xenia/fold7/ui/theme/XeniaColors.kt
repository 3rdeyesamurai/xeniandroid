// GENERATED FILE - DO NOT EDIT.
// Source of truth: design/tokens/tokens.json (run design/tools/build-tokens.mjs).
// Tokens are unverified on a physical Galaxy Z Fold 7 (AGENTS.md honesty rule).

package com.xenia.fold7.ui.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

/** AMOLED surface tiers (tonal elevation, no shadows). */
object XeniaSurface {
    val lowest = Color(0xFF000000)
    val base = Color(0xFF07090C)
    val containerLow = Color(0xFF0E1116)
    val container = Color(0xFF141820)
    val containerHigh = Color(0xFF1B2029)
    val containerHighest = Color(0xFF242A35)
    val bright = Color(0xFF2D3440)
}

/** Raw status hues. Never convey state with a hue alone - use XeniaStatusStyle (glyph + label + level). */
object XeniaPalette {
    val blue = Color(0xFF6EC3FF)
    val ice = Color(0xFFC3E6FA)
    val yellow = Color(0xFFFFF50F)
    val gold = Color(0xFFEBC373)
    val vermilion = Color(0xFFFF6419)
    val magenta = Color(0xFFF578C3)
    val white = Color(0xFFFAFFFA)
    val grey = Color(0xFFBEC3CA)
    val rose = Color(0xFFFF5A91)
}

/** DPAD / gamepad / keyboard focus ring: 3px ring, 2px offset, 2px dark inner separator on light art. */
object XeniaFocus {
    val ring = Color(0xFFFFFFFF)
    val ringInner = Color(0xFF000000)
}

/** Telemetry HUD colours. scrim already includes 0.8 alpha; contrast verified worst-case over white. */
object XeniaHud {
    val scrim = Color(0xCC000000)
    val text = Color(0xFFFFFFFF)
    val textMuted = Color(0xFFD3DAE5)
}

/** Game viewport surround. */
object XeniaGame {
    val letterbox = Color(0xFF000000)
    val placeholderA = Color(0xFF1E2B45)
    val placeholderB = Color(0xFF3A2F66)
}

/** Material 3 dark ColorScheme (dark-first; there is no light scheme in v1 - PRD is silent, see HANDOFF D-1). */
val XeniaDarkColorScheme: ColorScheme = darkColorScheme(
    primary = Color(0xFF8BE15C),
    onPrimary = Color(0xFF0A1400),
    primaryContainer = Color(0xFF244510),
    onPrimaryContainer = Color(0xFFC9F7AA),
    inversePrimary = Color(0xFF2F6A12),
    secondary = Color(0xFFA9BDDF),
    onSecondary = Color(0xFF0F1B2E),
    secondaryContainer = Color(0xFF2A3A57),
    onSecondaryContainer = Color(0xFFD9E5FF),
    tertiary = Color(0xFFCDBBFF),
    onTertiary = Color(0xFF251750),
    tertiaryContainer = Color(0xFF3A2F66),
    onTertiaryContainer = Color(0xFFE8DEFF),
    background = Color(0xFF07090C),
    onBackground = Color(0xFFE9EDF3),
    surface = Color(0xFF07090C),
    onSurface = Color(0xFFE9EDF3),
    surfaceVariant = Color(0xFF2A303B),
    onSurfaceVariant = Color(0xFFAAB4C3),
    surfaceTint = Color(0xFF8BE15C),
    inverseSurface = Color(0xFFE3E8EF),
    inverseOnSurface = Color(0xFF1A1F27),
    error = Color(0xFFFF9A78),
    onError = Color(0xFF3A0E00),
    errorContainer = Color(0xFF5C1F0A),
    onErrorContainer = Color(0xFFFFDBCF),
    outline = Color(0xFF8590A2),
    outlineVariant = Color(0xFF323A47),
    scrim = Color(0xFF000000),
    surfaceDim = XeniaSurface.base,
    surfaceBright = XeniaSurface.bright,
    surfaceContainerLowest = XeniaSurface.lowest,
    surfaceContainerLow = XeniaSurface.containerLow,
    surfaceContainer = XeniaSurface.container,
    surfaceContainerHigh = XeniaSurface.containerHigh,
    surfaceContainerHighest = XeniaSurface.containerHighest,
)

/** Content colour for disabled controls (exempt from contrast; always pair with a state label). */
val XeniaDisabledContent = Color(0xFF667182)

/** Glyph keys; drawable name = ic_xenia_<key with _>. materialSymbol is the closest stock Material Symbol or '(custom vector)'. */
enum class XeniaGlyph(val key: String, val materialSymbol: String) {
    Snowflake("snowflake", "ac_unit"),
    Flame("flame", "local_fire_department"),
    FlameDown("flame-down", "(custom vector)"),
    CheckCircle("check-circle", "check_circle"),
    ThermoLow("thermo-low", "(custom vector)"),
    ThermoMid("thermo-mid", "(custom vector)"),
    ThermoHigh("thermo-high", "device_thermostat"),
    AlertOctagon("alert-octagon", "dangerous"),
    AlertOctagonBang("alert-octagon-bang", "(custom vector)"),
    Power("power", "power_settings_new"),
    MinusWave("minus-wave", "(custom vector)"),
    TrendDown("trend-down", "trending_down"),
    XCircle("x-circle", "cancel"),
    ShieldCheck("shield-check", "verified_user"),
    ShieldQuestion("shield-question", "(custom vector)"),
    ShieldX("shield-x", "(custom vector)"),
    Hourglass("hourglass", "hourglass_empty");

    /** Android resource name of the matching VectorDrawable (design/tokens/generated/android-vectors). */
    val drawableName: String get() = "ic_xenia_" + key.replace('-', '_')
}

/** Badge silhouette - a second non-colour cue next to the glyph. */
enum class XeniaBadgeShape { Circle, Triangle, Octagon, Square, Diamond }

/** One state of a status set. label is the English default - move to string resources. */
@Immutable
data class XeniaStatusStyle(
    val label: String,
    val level: Int,
    val fg: Color,
    val container: Color,
    val border: Color,
    val onContainer: Color,
    val glyph: XeniaGlyph,
    val shape: XeniaBadgeShape,
)

/** adpf_governor tier (telemetry_ring thermal_tier 0/1/2). */
object XeniaGovernorTier {
    val cool = XeniaStatusStyle(label = "Cool", level = 0, fg = Color(0xFF6EC3FF), container = Color(0xFF223344), border = Color(0xFF5EA6D9), onContainer = Color(0xFF6EC3FF), glyph = XeniaGlyph.Snowflake, shape = XeniaBadgeShape.Circle)
    val warm = XeniaStatusStyle(label = "Warm", level = 1, fg = Color(0xFFFFF50F), container = Color(0xFF3A3B1D), border = Color(0xFFD9D00D), onContainer = Color(0xFFFFF50F), glyph = XeniaGlyph.Flame, shape = XeniaBadgeShape.Triangle)
    val throttled = XeniaStatusStyle(label = "Throttled", level = 2, fg = Color(0xFFFF5A91), container = Color(0xFF3A2332), border = Color(0xFFD94D7B), onContainer = Color(0xFFFF5A91), glyph = XeniaGlyph.FlameDown, shape = XeniaBadgeShape.Octagon)
    val all: List<XeniaStatusStyle> = listOf(cool, warm, throttled)
    fun fromLevel(level: Int): XeniaStatusStyle = all.firstOrNull { it.level == level } ?: all.last()
}

/** Android OS thermal status (levels 0..6). Not in telemetry_ring v1.0.0 - see HANDOFF D-3. */
object XeniaThermalStatus {
    val nominal = XeniaStatusStyle(label = "Nominal", level = 0, fg = Color(0xFF6EC3FF), container = Color(0xFF223344), border = Color(0xFF5EA6D9), onContainer = Color(0xFF6EC3FF), glyph = XeniaGlyph.CheckCircle, shape = XeniaBadgeShape.Circle)
    val light = XeniaStatusStyle(label = "Light", level = 1, fg = Color(0xFFC3E6FA), container = Color(0xFF303943), border = Color(0xFFA6C4D5), onContainer = Color(0xFFC3E6FA), glyph = XeniaGlyph.ThermoLow, shape = XeniaBadgeShape.Circle)
    val moderate = XeniaStatusStyle(label = "Moderate", level = 2, fg = Color(0xFFFFF50F), container = Color(0xFF3A3B1D), border = Color(0xFFD9D00D), onContainer = Color(0xFFFFF50F), glyph = XeniaGlyph.ThermoMid, shape = XeniaBadgeShape.Triangle)
    val severe = XeniaStatusStyle(label = "Severe", level = 3, fg = Color(0xFFEBC373), container = Color(0xFF36332D), border = Color(0xFFC8A662), onContainer = Color(0xFFEBC373), glyph = XeniaGlyph.ThermoHigh, shape = XeniaBadgeShape.Triangle)
    val critical = XeniaStatusStyle(label = "Critical", level = 4, fg = Color(0xFFFF6419), container = Color(0xFF3A241F), border = Color(0xFFD95515), onContainer = Color(0xFFFF6419), glyph = XeniaGlyph.AlertOctagon, shape = XeniaBadgeShape.Octagon)
    val emergency = XeniaStatusStyle(label = "Emergency", level = 5, fg = Color(0xFFF578C3), container = Color(0xFF38273A), border = Color(0xFFD066A6), onContainer = Color(0xFFF578C3), glyph = XeniaGlyph.AlertOctagonBang, shape = XeniaBadgeShape.Octagon)
    val shutdown = XeniaStatusStyle(label = "Shutdown", level = 6, fg = Color(0xFFFAFFFA), container = Color(0xFFFAFFFA), border = Color(0xFF0B0D10), onContainer = Color(0xFF0B0D10), glyph = XeniaGlyph.Power, shape = XeniaBadgeShape.Square)
    val all: List<XeniaStatusStyle> = listOf(nominal, light, moderate, severe, critical, emergency, shutdown)
    fun fromLevel(level: Int): XeniaStatusStyle = all.firstOrNull { it.level == level } ?: all.last()
}

/** Frame-rate health vs ADPF target. */
object XeniaFpsState {
    val onTarget = XeniaStatusStyle(label = "On target", level = 0, fg = Color(0xFF6EC3FF), container = Color(0xFF223344), border = Color(0xFF5EA6D9), onContainer = Color(0xFF6EC3FF), glyph = XeniaGlyph.CheckCircle, shape = XeniaBadgeShape.Circle)
    val slightlyLow = XeniaStatusStyle(label = "Slightly low", level = 1, fg = Color(0xFFFFF50F), container = Color(0xFF3A3B1D), border = Color(0xFFD9D00D), onContainer = Color(0xFFFFF50F), glyph = XeniaGlyph.MinusWave, shape = XeniaBadgeShape.Triangle)
    val low = XeniaStatusStyle(label = "Low", level = 2, fg = Color(0xFFEBC373), container = Color(0xFF36332D), border = Color(0xFFC8A662), onContainer = Color(0xFFEBC373), glyph = XeniaGlyph.TrendDown, shape = XeniaBadgeShape.Diamond)
    val stalling = XeniaStatusStyle(label = "Stalling", level = 3, fg = Color(0xFFFF5A91), container = Color(0xFF3A2332), border = Color(0xFFD94D7B), onContainer = Color(0xFFFF5A91), glyph = XeniaGlyph.XCircle, shape = XeniaBadgeShape.Octagon)
    val all: List<XeniaStatusStyle> = listOf(onTarget, slightlyLow, low, stalling)
    fun fromLevel(level: Int): XeniaStatusStyle = all.firstOrNull { it.level == level } ?: all.last()
}

/** turnip_loader DriverVerifyStatus + PendingPin. */
object XeniaDriverStatus {
    val verified = XeniaStatusStyle(label = "Verified", level = 0, fg = Color(0xFF6EC3FF), container = Color(0xFF223344), border = Color(0xFF5EA6D9), onContainer = Color(0xFF6EC3FF), glyph = XeniaGlyph.ShieldCheck, shape = XeniaBadgeShape.Circle)
    val unverified = XeniaStatusStyle(label = "Unverified", level = 1, fg = Color(0xFFFFF50F), container = Color(0xFF3A3B1D), border = Color(0xFFD9D00D), onContainer = Color(0xFFFFF50F), glyph = XeniaGlyph.ShieldQuestion, shape = XeniaBadgeShape.Triangle)
    val mismatch = XeniaStatusStyle(label = "Mismatch — blocked", level = 2, fg = Color(0xFFFF5A91), container = Color(0xFF3A2332), border = Color(0xFFD94D7B), onContainer = Color(0xFFFF5A91), glyph = XeniaGlyph.ShieldX, shape = XeniaBadgeShape.Octagon)
    val pendingPin = XeniaStatusStyle(label = "Hash pending pin", level = 3, fg = Color(0xFFBEC3CA), container = Color(0xFF2F333B), border = Color(0xFFA2A6AC), onContainer = Color(0xFFBEC3CA), glyph = XeniaGlyph.Hourglass, shape = XeniaBadgeShape.Square)
    val all: List<XeniaStatusStyle> = listOf(verified, unverified, mismatch, pendingPin)
    fun fromLevel(level: Int): XeniaStatusStyle = all.firstOrNull { it.level == level } ?: all.last()
}
