package com.xenia.fold7.thermal

/** Content of the charging-heat guidance card (FR-THM-7/8). The app never claims it can toggle the OS setting. */
data class GuidanceText(val title: String, val body: String, val isSamsung: Boolean)

object BypassGuidance {
    fun textFor(manufacturer: String?): GuidanceText = if (manufacturer?.equals("samsung", ignoreCase = true) == true) {
        GuidanceText(
            title = "Reduce charging heat",
            body = "While charging, Samsung's \"Pause USB Power Delivery\" (bypass charging) option can keep battery heat down " +
                "during long sessions. Look for it in One UI's battery and Game Booster settings; its name and location vary by " +
                "One UI version. Xenia cannot change this setting for you.",
            isSamsung = true,
        )
    } else {
        GuidanceText(
            title = "Reduce charging heat",
            body = "Charging while playing adds heat. Unplug, use a slower charger, or enable any bypass-charging or " +
                "battery-protection option your device offers. Xenia cannot change these settings for you.",
            isSamsung = false,
        )
    }

    /**
     * AC-THM-3.1 / AC-THM-3.2: show only while actually charging, unless the user chose "Don't show again" or already
     * dismissed it this session.
     */
    fun shouldShow(isCharging: Boolean, dontShowAgain: Boolean, dismissedThisSession: Boolean): Boolean =
        isCharging && !dontShowAgain && !dismissedThisSession
}
