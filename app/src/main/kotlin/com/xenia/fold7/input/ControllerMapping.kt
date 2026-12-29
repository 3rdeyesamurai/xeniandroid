package com.xenia.fold7.input

/** What to do when a key is already bound to another XInput button. */
enum class ConflictPolicy { Reject, Swap }

sealed interface RebindResult {
    data class Applied(val mapping: ControllerMapping) : RebindResult

    data class Conflict(val existing: XInputButton) : RebindResult
}

/** Android key code per XInput button. Immutable; every edit returns a new mapping. */
data class ControllerMapping(val bindings: Map<XInputButton, Int>) {
    init {
        require(bindings.keys.containsAll(XInputButton.entries)) { "mapping must bind every XInput button" }
    }

    fun keyCodeFor(button: XInputButton): Int = bindings.getValue(button)

    fun buttonFor(keyCode: Int): XInputButton? = bindings.entries.firstOrNull { it.value == keyCode }?.key

    val isDefault: Boolean get() = this == DEFAULT

    fun rebind(button: XInputButton, keyCode: Int, policy: ConflictPolicy = ConflictPolicy.Reject): RebindResult {
        val owner = buttonFor(keyCode)
        if (owner == button) return RebindResult.Applied(this)
        if (owner != null) {
            if (policy == ConflictPolicy.Reject) return RebindResult.Conflict(owner)
            return RebindResult.Applied(
                ControllerMapping(bindings + (owner to bindings.getValue(button)) + (button to keyCode)),
            )
        }
        return RebindResult.Applied(ControllerMapping(bindings + (button to keyCode)))
    }

    fun resetButton(button: XInputButton): ControllerMapping {
        val default = button.defaultKeyCode
        val owner = buttonFor(default)
        return if (owner == null || owner == button) {
            ControllerMapping(bindings + (button to default))
        } else {
            // Default key currently belongs to another button: swap so every key stays unique.
            ControllerMapping(bindings + (owner to bindings.getValue(button)) + (button to default))
        }
    }

    /** Stable text form for persistence: `A=96;B=97;...`. */
    fun serialize(): String = XInputButton.entries.joinToString(";") { "${it.name}=${bindings.getValue(it)}" }

    companion object {
        val DEFAULT = ControllerMapping(XInputButton.entries.associateWith { it.defaultKeyCode })

        /** Lenient: unknown names are ignored, malformed or duplicate key codes fall back to the default mapping. */
        fun deserialize(text: String?): ControllerMapping {
            if (text.isNullOrBlank()) return DEFAULT
            val parsed = text.split(';').mapNotNull { part ->
                val (name, code) = part.split('=', limit = 2).takeIf { it.size == 2 } ?: return@mapNotNull null
                val button = XInputButton.entries.firstOrNull { it.name == name } ?: return@mapNotNull null
                val keyCode = code.toIntOrNull() ?: return@mapNotNull null
                button to keyCode
            }.toMap()
            val merged = XInputButton.entries.associateWith { parsed[it] ?: it.defaultKeyCode }
            return if (merged.values.toSet().size == merged.size) ControllerMapping(merged) else DEFAULT
        }
    }
}

/**
 * Radial deadzones as fractions of full deflection (FR-INP-3). A title applies the XInput stick deadzone
 * itself (7849/32767 left, 8689/32767 right) and the two stack: a stick first answers at
 * `native + game * (1 - native)`. The stick defaults therefore only absorb drift: 0.06 puts the left
 * stick's first response at 0.285 of full deflection. The trigger default is the XInput threshold 30/255.
 */
data class DeadzoneConfig(
    val leftStick: Float = DEFAULT_LEFT,
    val rightStick: Float = DEFAULT_RIGHT,
    val trigger: Float = DEFAULT_TRIGGER,
) {
    init {
        require(leftStick in RANGE && rightStick in RANGE && trigger in RANGE) { "deadzone must be within $RANGE" }
    }

    companion object {
        const val DEFAULT_LEFT = 0.06f
        const val DEFAULT_RIGHT = 0.06f
        const val DEFAULT_TRIGGER = 30f / 255f
        val RANGE = 0f..0.5f

        fun coerced(leftStick: Float, rightStick: Float, trigger: Float) = DeadzoneConfig(
            leftStick.coerceIn(RANGE),
            rightStick.coerceIn(RANGE),
            trigger.coerceIn(RANGE),
        )
    }
}

/** Payload for the PROPOSED [com.xenia.fold7.nativebridge.InputConfigBridge]. */
data class InputConfig(val mapping: ControllerMapping, val deadzones: DeadzoneConfig, val pauseOnDisconnect: Boolean)
