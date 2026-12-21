#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Maximum simultaneous `XInput` players.
pub const MAX_PLAYERS: usize = 4;

/// Default radial thumbstick deadzone (15%).
pub const DEFAULT_DEADZONE: f32 = 0.15;

// `XInput` button bitmask constants.
pub const XINPUT_DPAD_UP: u32 = 0x0001;
pub const XINPUT_DPAD_DOWN: u32 = 0x0002;
pub const XINPUT_DPAD_LEFT: u32 = 0x0004;
pub const XINPUT_DPAD_RIGHT: u32 = 0x0008;
pub const XINPUT_START: u32 = 0x0010;
pub const XINPUT_BACK: u32 = 0x0020;
pub const XINPUT_LEFT_THUMB: u32 = 0x0040;
pub const XINPUT_RIGHT_THUMB: u32 = 0x0080;
pub const XINPUT_LEFT_SHOULDER: u32 = 0x0100;
pub const XINPUT_RIGHT_SHOULDER: u32 = 0x0200;
pub const XINPUT_GUIDE: u32 = 0x0400;
pub const XINPUT_A: u32 = 1 << 12;
pub const XINPUT_B: u32 = 0x2000;
pub const XINPUT_X: u32 = 0x4000;
pub const XINPUT_Y: u32 = 0x8000;

/// Raw Android `AInputEvent` motion axes passed from `input_ndk_bridge.cpp`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct XeRawMotionAxes {
    pub device_id: i32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub ltrigger: f32,
    pub rtrigger: f32,
    pub brake: f32,
    pub gas: f32,
    pub hat_x: f32,
    pub hat_y: f32,
}

/// Normalized `XInput` gamepad state polled lock-free by Xenia HID thread.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeGamepadState {
    pub buttons_mask: u32,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub _pad: [u8; 2],
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// Applies scaled radial deadzone to a 2D stick pair in `[-1.0, 1.0]`.
#[must_use]
pub fn apply_radial_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    let dz = deadzone.clamp(0.0, 0.95);
    let mag = (x * x + y * y).sqrt();
    if !mag.is_finite() || mag <= dz {
        return (0.0, 0.0);
    }
    let scaled = ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    let factor = scaled / mag;
    ((x * factor).clamp(-1.0, 1.0), (y * factor).clamp(-1.0, 1.0))
}

/// Merges `AXIS_LTRIGGER`/`AXIS_BRAKE` or `AXIS_RTRIGGER`/`AXIS_GAS` into `0..=255`.
#[must_use]
pub fn merge_trigger_u8(primary: f32, secondary: f32) -> u8 {
    let p = if primary.is_finite() { primary } else { 0.0 };
    let s = if secondary.is_finite() {
        secondary
    } else {
        0.0
    };
    let v = p.max(s).clamp(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (v * 255.0).round() as u8
    }
}

/// Converts normalized `[-1.0, 1.0]` axis value to `XInput` `i16`.
#[must_use]
pub fn axis_to_i16(v: f32) -> i16 {
    let clamped = if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    #[allow(clippy::cast_possible_truncation)]
    if clamped < 0.0 {
        (clamped * 32768.0).round().clamp(-32768.0, 0.0) as i16
    } else {
        (clamped * 32767.0).round().clamp(0.0, 32767.0) as i16
    }
}

/// Maps Android `AKEYCODE_*` constants to `XInput` button bitmasks.
#[must_use]
pub const fn map_android_keycode(key_code: i32) -> u32 {
    match key_code {
        19 => XINPUT_DPAD_UP,
        20 => XINPUT_DPAD_DOWN,
        21 => XINPUT_DPAD_LEFT,
        22 => XINPUT_DPAD_RIGHT,
        96 => XINPUT_A,               // AKEYCODE_BUTTON_A
        97 => XINPUT_B,               // AKEYCODE_BUTTON_B
        99 => XINPUT_X,               // AKEYCODE_BUTTON_X
        100 => XINPUT_Y,              // AKEYCODE_BUTTON_Y
        102 => XINPUT_LEFT_SHOULDER,  // AKEYCODE_BUTTON_L1
        103 => XINPUT_RIGHT_SHOULDER, // AKEYCODE_BUTTON_R1
        106 => XINPUT_LEFT_THUMB,     // AKEYCODE_BUTTON_THUMBL
        107 => XINPUT_RIGHT_THUMB,    // AKEYCODE_BUTTON_THUMBR
        108 => XINPUT_START,          // AKEYCODE_BUTTON_START
        109 => XINPUT_BACK,           // AKEYCODE_BUTTON_SELECT
        110 => XINPUT_GUIDE,          // AKEYCODE_BUTTON_MODE
        _ => 0,
    }
}

/// Maximum Android `AKEYCODE_*` index supported by the lock-free remapping table.
pub const MAX_REMAPPABLE_KEYCODE: usize = 256;
/// `AKEYCODE_BUTTON_L2`: reported as a full left trigger when no custom mapping applies.
const KEYCODE_BUTTON_L2: i32 = 104;
/// `AKEYCODE_BUTTON_R2`: reported as a full right trigger when no custom mapping applies.
const KEYCODE_BUTTON_R2: i32 = 105;
const TRIGGER_KEY_LEFT: u32 = 1;
const TRIGGER_KEY_RIGHT: u32 = 2;
/// Sentinel stored in `custom_key_map` indicating a keycode is explicitly unbound.
const KEY_UNBOUND_SENTINEL: u32 = u32::MAX;

struct PlayerSlot {
    key_buttons: AtomicU32,
    /// `TRIGGER_KEY_*` bits held through the L2/R2 key events.
    trigger_keys: AtomicU32,
    hat_buttons: AtomicU32,
    /// Packed triggers and left stick coordinates.
    triggers_and_left: AtomicU64,
    right_stick: AtomicU32,
    /// Per-player radial deadzone stored as `f32::to_bits()`.
    deadzone_bits: AtomicU32,
    /// 1 while the player slot is connected.
    connected: AtomicBool,
    /// Per-player custom `AKEYCODE_*` -> `XInput` bitmask overrides (0 = default, `u32::MAX` = unbound).
    custom_key_map: [AtomicU32; MAX_REMAPPABLE_KEYCODE],
}

impl PlayerSlot {
    const fn new() -> Self {
        Self {
            key_buttons: AtomicU32::new(0),
            trigger_keys: AtomicU32::new(0),
            hat_buttons: AtomicU32::new(0),
            triggers_and_left: AtomicU64::new(0),
            right_stick: AtomicU32::new(0),
            deadzone_bits: AtomicU32::new(DEFAULT_DEADZONE.to_bits()),
            connected: AtomicBool::new(false),
            custom_key_map: [const { AtomicU32::new(0) }; MAX_REMAPPABLE_KEYCODE],
        }
    }
}

/// Lock-free 4-player gamepad state mapper (`#![forbid(unsafe_code)]`).
pub struct InputMapper {
    players: [PlayerSlot; MAX_PLAYERS],
}

impl InputMapper {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            players: [const { PlayerSlot::new() }; MAX_PLAYERS],
        }
    }

    /// Ingests raw `AInputEvent` motion axes for `player_idx`.
    #[must_use]
    #[allow(clippy::similar_names)]
    pub fn push_motion(&self, player_idx: u32, raw: &XeRawMotionAxes) -> bool {
        let Some(slot) = self.players.get(player_idx as usize) else {
            return false;
        };
        let dz = f32::from_bits(slot.deadzone_bits.load(Ordering::Relaxed));
        let (lx_f, ly_f) = apply_radial_deadzone(raw.left_x, -raw.left_y, dz);
        let (rx_f, ry_f) = apply_radial_deadzone(raw.right_x, -raw.right_y, dz);

        let lt = merge_trigger_u8(raw.ltrigger, raw.brake);
        let rt = merge_trigger_u8(raw.rtrigger, raw.gas);
        let lx = u16::from_ne_bytes(axis_to_i16(lx_f).to_ne_bytes());
        let ly = u16::from_ne_bytes(axis_to_i16(ly_f).to_ne_bytes());
        let rx = u16::from_ne_bytes(axis_to_i16(rx_f).to_ne_bytes());
        let ry = u16::from_ne_bytes(axis_to_i16(ry_f).to_ne_bytes());

        let packed_l =
            u64::from(lt) | (u64::from(rt) << 8) | (u64::from(lx) << 16) | (u64::from(ly) << 32);
        let packed_r = u32::from(rx) | (u32::from(ry) << 16);

        let mut hat = 0u32;
        if raw.hat_x < -0.5 {
            hat |= XINPUT_DPAD_LEFT;
        } else if raw.hat_x > 0.5 {
            hat |= XINPUT_DPAD_RIGHT;
        }
        if raw.hat_y < -0.5 {
            hat |= XINPUT_DPAD_UP;
        } else if raw.hat_y > 0.5 {
            hat |= XINPUT_DPAD_DOWN;
        }

        slot.connected.store(true, Ordering::Release);
        slot.hat_buttons.store(hat, Ordering::Relaxed);
        slot.triggers_and_left.store(packed_l, Ordering::Release);
        slot.right_stick.store(packed_r, Ordering::Release);
        true
    }

    /// Ingests an Android keycode press/release for `player_idx`.
    #[must_use]
    pub fn push_key(&self, player_idx: u32, key_code: i32, pressed: bool) -> bool {
        let Some(slot) = self.players.get(player_idx as usize) else {
            return false;
        };
        let mut trigger_bit = 0;
        let bit = if let Ok(idx) = usize::try_from(key_code) {
            if let Some(entry) = slot.custom_key_map.get(idx) {
                match entry.load(Ordering::Acquire) {
                    0 => {
                        trigger_bit = match key_code {
                            KEYCODE_BUTTON_L2 => TRIGGER_KEY_LEFT,
                            KEYCODE_BUTTON_R2 => TRIGGER_KEY_RIGHT,
                            _ => 0,
                        };
                        map_android_keycode(key_code)
                    }
                    KEY_UNBOUND_SENTINEL => 0,
                    custom => custom,
                }
            } else {
                map_android_keycode(key_code)
            }
        } else {
            0
        };
        slot.connected.store(true, Ordering::Release);
        if trigger_bit != 0 {
            if pressed {
                slot.trigger_keys.fetch_or(trigger_bit, Ordering::Release);
            } else {
                slot.trigger_keys.fetch_and(!trigger_bit, Ordering::Release);
            }
        }
        if bit != 0 {
            if pressed {
                slot.key_buttons.fetch_or(bit, Ordering::Release);
            } else {
                slot.key_buttons.fetch_and(!bit, Ordering::Release);
            }
        }
        true
    }

    /// Marks `player_idx` connected or disconnected. Disconnecting clears the held buttons,
    /// triggers and sticks so nothing stays pressed after the pad goes away.
    #[must_use]
    pub fn set_connected(&self, player_idx: u32, connected: bool) -> bool {
        let Some(slot) = self.players.get(player_idx as usize) else {
            return false;
        };
        if !connected {
            slot.key_buttons.store(0, Ordering::Release);
            slot.trigger_keys.store(0, Ordering::Release);
            slot.hat_buttons.store(0, Ordering::Release);
            slot.triggers_and_left.store(0, Ordering::Release);
            slot.right_stick.store(0, Ordering::Release);
        }
        slot.connected.store(connected, Ordering::Release);
        true
    }

    /// Bit `i` is set while player `i` is connected.
    #[must_use]
    pub fn connected_mask(&self) -> u32 {
        self.players.iter().enumerate().fold(0, |mask, (i, p)| {
            mask | (u32::from(p.connected.load(Ordering::Acquire)) << i)
        })
    }

    /// Configures a custom `android_keycode` -> `xinput_button_mask` mapping for `player_idx`.
    /// Passing `xinput_button_mask == 0` explicitly unbinds that keycode.
    #[must_use]
    pub fn set_mapping(
        &self,
        player_idx: u32,
        android_keycode: i32,
        xinput_button_mask: u32,
    ) -> bool {
        let Some(slot) = self.players.get(player_idx as usize) else {
            return false;
        };
        let Ok(idx) = usize::try_from(android_keycode) else {
            return false;
        };
        let Some(entry) = slot.custom_key_map.get(idx) else {
            return false;
        };
        let stored = if xinput_button_mask == 0 {
            KEY_UNBOUND_SENTINEL
        } else {
            xinput_button_mask
        };
        entry.store(stored, Ordering::Release);
        // A key held across the change would otherwise release through the new mapping.
        slot.key_buttons.store(0, Ordering::Release);
        slot.trigger_keys.store(0, Ordering::Release);
        true
    }

    /// Configures per-player radial thumbstick deadzone in `[0.0, 0.95]`.
    #[must_use]
    pub fn set_deadzone(&self, player_idx: u32, deadzone: f32) -> bool {
        if !deadzone.is_finite() {
            return false;
        }
        let Some(slot) = self.players.get(player_idx as usize) else {
            return false;
        };
        let clamped = deadzone.clamp(0.0, 0.95);
        slot.deadzone_bits
            .store(clamped.to_bits(), Ordering::Release);
        true
    }

    /// Returns the active radial thumbstick deadzone for `player_idx`.
    #[must_use]
    pub fn deadzone(&self, player_idx: u32) -> Option<f32> {
        let slot = self.players.get(player_idx as usize)?;
        Some(f32::from_bits(slot.deadzone_bits.load(Ordering::Acquire)))
    }

    /// Polls the latest normalized `XeGamepadState` lock-free.
    #[must_use]
    pub fn poll_state(&self, player_idx: u32) -> Option<XeGamepadState> {
        let slot = self.players.get(player_idx as usize)?;
        let buttons =
            slot.key_buttons.load(Ordering::Acquire) | slot.hat_buttons.load(Ordering::Relaxed);
        let packed_l = slot.triggers_and_left.load(Ordering::Acquire);
        let packed_r = slot.right_stick.load(Ordering::Acquire);

        let trigger_keys = slot.trigger_keys.load(Ordering::Acquire);
        let key_trigger = |bit: u32| if trigger_keys & bit != 0 { u8::MAX } else { 0 };
        let lt = ((packed_l & 0xFF) as u8).max(key_trigger(TRIGGER_KEY_LEFT));
        let rt = (((packed_l >> 8) & 0xFF) as u8).max(key_trigger(TRIGGER_KEY_RIGHT));
        #[allow(clippy::cast_possible_truncation)]
        let lx = i16::from_ne_bytes(((packed_l >> 16) as u16).to_ne_bytes());
        #[allow(clippy::cast_possible_truncation)]
        let ly = i16::from_ne_bytes(((packed_l >> 32) as u16).to_ne_bytes());
        #[allow(clippy::cast_possible_truncation)]
        let rx = i16::from_ne_bytes((packed_r as u16).to_ne_bytes());
        #[allow(clippy::cast_possible_truncation)]
        let ry = i16::from_ne_bytes(((packed_r >> 16) as u16).to_ne_bytes());

        Some(XeGamepadState {
            buttons_mask: buttons,
            left_trigger: lt,
            right_trigger: rt,
            _pad: [0; 2],
            thumb_lx: lx,
            thumb_ly: ly,
            thumb_rx: rx,
            thumb_ry: ry,
        })
    }
}

impl Default for InputMapper {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadzone_and_trigger_brake_gas_merge() {
        assert_eq!(apply_radial_deadzone(0.05, 0.05, 0.15), (0.0, 0.0));
        let (x, y) = apply_radial_deadzone(1.0, 0.0, 0.15);
        assert!((x - 1.0).abs() < 1e-6 && y.abs() < 1e-6);
        assert_eq!(merge_trigger_u8(0.0, 0.5), 128);
        assert_eq!(merge_trigger_u8(1.0, 0.2), 255);
    }

    #[test]
    fn connection_mask_and_disconnect_clears_held_state() {
        let mapper = InputMapper::new();
        assert_eq!(mapper.connected_mask(), 0);
        assert!(mapper.push_key(1, 96, true));
        assert!(mapper.push_motion(
            2,
            &XeRawMotionAxes {
                left_x: 1.0,
                rtrigger: 1.0,
                hat_x: 1.0,
                ..XeRawMotionAxes::default()
            }
        ));
        assert_eq!(mapper.connected_mask(), 0b0110);
        let held = mapper.poll_state(2).expect("player 2");
        assert_ne!(held.thumb_lx, 0);
        assert_eq!(held.right_trigger, 255);

        assert!(mapper.set_connected(1, false));
        assert!(mapper.set_connected(2, false));
        assert_eq!(mapper.connected_mask(), 0);
        assert_eq!(mapper.poll_state(1), Some(XeGamepadState::default()));
        assert_eq!(mapper.poll_state(2), Some(XeGamepadState::default()));

        assert!(mapper.set_connected(3, true));
        assert_eq!(mapper.connected_mask(), 0b1000);
        assert!(!mapper.set_connected(4, true));
    }

    #[test]
    fn lock_free_motion_key_and_hat_mapping() {
        let mapper = InputMapper::new();
        assert!(mapper.push_key(0, 96, true)); // A
        assert!(mapper.push_key(0, 108, true)); // START
        assert!(mapper.push_motion(
            0,
            &XeRawMotionAxes {
                device_id: 1,
                left_x: 1.0,
                left_y: -1.0, // Android up -> `XInput` +Y
                right_x: -1.0,
                right_y: 0.0,
                ltrigger: 0.0,
                rtrigger: 0.25,
                brake: 0.75,
                gas: 1.0,
                hat_x: 1.0,
                hat_y: -1.0,
            }
        ));
        let st = mapper.poll_state(0).expect("player 0");
        assert_eq!(
            st.buttons_mask,
            XINPUT_A | XINPUT_START | XINPUT_DPAD_RIGHT | XINPUT_DPAD_UP
        );
        assert_eq!(st.left_trigger, 191);
        assert_eq!(st.right_trigger, 255);
        assert!(st.thumb_lx > 20_000);
        assert!(st.thumb_ly > 20_000);
        assert_eq!(st.thumb_rx, -32768);
    }

    #[test]
    fn custom_mapping_and_deadzone_override() {
        let mapper = InputMapper::new();
        assert!(mapper.set_mapping(0, 96, XINPUT_B)); // remap A -> B
        assert!(mapper.set_deadzone(0, 0.30));
        assert!((mapper.deadzone(0).expect("dz") - 0.30).abs() < 1e-6);

        assert!(mapper.push_key(0, 96, true));
        assert!(mapper.push_motion(
            0,
            &XeRawMotionAxes {
                left_x: 0.25, // inside 0.30 deadzone
                ..XeRawMotionAxes::default()
            }
        ));
        let st = mapper.poll_state(0).expect("player 0");
        assert_eq!(st.buttons_mask, XINPUT_B);
        assert_eq!(st.thumb_lx, 0);

        // Unbind keycode 96
        assert!(mapper.push_key(0, 96, false));
        assert!(mapper.set_mapping(0, 96, 0));
        assert!(mapper.push_key(0, 96, true));
        assert_eq!(mapper.poll_state(0).expect("p0").buttons_mask, 0);
        assert!(mapper.poll_state(4).is_none());
    }

    #[test]
    fn trigger_keys_report_full_trigger_while_held() {
        let mapper = InputMapper::new();
        assert!(mapper.push_key(0, 104, true));
        let st = mapper.poll_state(0).expect("p0");
        assert_eq!((st.left_trigger, st.right_trigger), (255, 0));
        assert_eq!(st.buttons_mask, 0);
        assert!(mapper.push_key(0, 105, true));
        assert_eq!(mapper.poll_state(0).expect("p0").right_trigger, 255);
        assert!(mapper.push_key(0, 104, false));
        let st = mapper.poll_state(0).expect("p0");
        assert_eq!((st.left_trigger, st.right_trigger), (0, 255));
        assert!(mapper.set_connected(0, false));
        assert_eq!(mapper.poll_state(0), Some(XeGamepadState::default()));
    }

    #[test]
    fn mapping_change_releases_held_keys() {
        let mapper = InputMapper::new();
        assert!(mapper.push_key(0, 96, true));
        assert!(mapper.push_key(0, 104, true));
        assert!(mapper.set_mapping(0, 96, 0));
        let st = mapper.poll_state(0).expect("p0");
        assert_eq!(st.buttons_mask, 0);
        assert_eq!(st.left_trigger, 0);
        assert!(mapper.push_key(0, 97, true));
        assert!(mapper.set_mapping(0, 97, XINPUT_X));
        assert_eq!(mapper.poll_state(0).expect("p0").buttons_mask, 0);
    }
}
