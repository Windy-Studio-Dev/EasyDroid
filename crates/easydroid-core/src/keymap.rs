// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Key-mapping model.
//!
//! The vocabulary follows MuMu's key-mapping guide
//! (<https://mumu.163.com/help/arm/use-keyboard-mouse-gamepad.html>) one-to-one,
//! because that is what users already know. MuMu's palette has 13 keyboard and
//! mouse controls plus gamepad sticks; all of them are represented here so a
//! scheme authored against that mental model maps onto real controls.
//!
//! Every control is stored as a percentage of the emulator surface, so a scheme
//! survives a resolution change. Parameters are flat rather than nested: the
//! editor edits one control at a time, and a flat shape keeps the JSON (and the
//! TypeScript mirror in `apps/desktop/src/types.ts`) readable.

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// One control type from the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    // ---- keyboard & mouse ----
    /// 点击按键: one tap at the control's position.
    #[default]
    Tap,
    /// 连击按键: several taps at the same spot, on hold or on press.
    Repeat,
    /// 滑动键位: a swipe in a fixed direction.
    Swipe,
    /// 方向按键: a four-way wheel (WASD by default) placed on an in-game wheel.
    Dpad,
    /// 准星键: mouse movement turns the view inside an X/Y region.
    Aim,
    /// 视角移动: keys step the view up/down/left/right.
    ViewMove,
    /// 开火/攻击键: the left mouse button, used together with 准星.
    Fire,
    /// 右键行走: click or hold the right button to walk towards the pointer.
    WalkRight,
    /// 技能施法: a directional cast whose direction follows the pointer.
    Cast,
    /// 重力感应: keys tilt the device up/down/left/right.
    Gravity,
    /// 滚动键: keys scroll up/down.
    Scroll,
    /// 缩放键: keys zoom in/out.
    Zoom,
    /// 观察键: free look around without moving.
    Observe,

    // ---- gamepad ----
    /// 左摇杆: the left stick drives an on-screen direction wheel.
    LeftStick,
    /// 右摇杆: the right stick turns the view.
    RightStick,

    // ---- system ----
    /// 系统按键: a plain Android key event (back, home, volume, ...).
    SystemKey,
}

impl KeyKind {
    /// Human name, matching the guide's wording.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Tap => "点击按键",
            Self::Repeat => "连击按键",
            Self::Swipe => "滑动键位",
            Self::Dpad => "方向按键",
            Self::Aim => "准星键",
            Self::ViewMove => "视角移动",
            Self::Fire => "开火/攻击键",
            Self::WalkRight => "右键行走",
            Self::Cast => "技能施法",
            Self::Gravity => "重力感应",
            Self::Scroll => "滚动键",
            Self::Zoom => "缩放键",
            Self::Observe => "观察键",
            Self::LeftStick => "左摇杆",
            Self::RightStick => "右摇杆",
            Self::SystemKey => "系统按键",
        }
    }

    /// True for controls driven by the pointer rather than by their own key.
    /// The editor does not ask for a trigger key for these.
    pub fn pointer_driven(self) -> bool {
        matches!(self, Self::Aim | Self::Fire | Self::WalkRight)
    }

    /// True when the control is a region rather than a point; the editor draws
    /// it as a box and lets the user resize it.
    pub fn is_region(self) -> bool {
        matches!(
            self,
            Self::Aim | Self::Dpad | Self::LeftStick | Self::Observe | Self::ViewMove
        )
    }

    /// True when the backend can actually produce this effect today.
    ///
    /// Gravity needs a guest sensor bridge that this QEMU device model does not
    /// expose yet; reporting it honestly is better than a control that silently
    /// does nothing.
    pub fn is_supported(self) -> bool {
        !matches!(self, Self::Gravity)
    }

    /// Why an unsupported control cannot run, for the UI.
    pub fn unsupported_reason(self) -> Option<&'static str> {
        match self {
            Self::Gravity => Some(
                "当前 QEMU 设备模型不提供传感器接口，重力感应暂不可用（键位会保留，便于以后启用）",
            ),
            _ => None,
        }
    }
}

/// When a control that can repeat actually fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    /// Fire once when the key goes down.
    #[default]
    Press,
    /// Fire continuously while the key is held.
    Hold,
}

/// Direction used by swipes and as the default for directional controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwipeDirection {
    #[default]
    Up,
    Down,
    Left,
    Right,
}

impl SwipeDirection {
    /// Unit vector in screen space (y grows downwards).
    pub fn vector(self) -> (f32, f32) {
        match self {
            Self::Up => (0.0, -1.0),
            Self::Down => (0.0, 1.0),
            Self::Left => (-1.0, 0.0),
            Self::Right => (1.0, 0.0),
        }
    }
}

/// Whether a directional control sends discrete taps or a continuous drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DirectionMode {
    #[default]
    Tap,
    Swipe,
}

/// When a 技能施法 control releases the skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CastMode {
    /// 松开释放: release on key-up.
    #[default]
    Release,
    /// 立即释放: cast as soon as the key goes down.
    Immediate,
    /// 手动释放: first press arms, the next press (or left click) casts.
    Manual,
}

/// How a 技能施法 control takes its direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DpadControl {
    /// 关闭: the cast direction ignores the direction keys.
    #[default]
    Off,
    /// 跟随方向控制: the cast direction follows the direction keys.
    Follow,
    /// 独立配置: the cast has its own direction keys.
    Independent,
}

/// Four key names, used by the d-pad, view movement and gravity tilt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FourKeys {
    pub up: String,
    pub down: String,
    pub left: String,
    pub right: String,
}

impl Default for FourKeys {
    fn default() -> Self {
        Self {
            up: "W".into(),
            down: "S".into(),
            left: "A".into(),
            right: "D".into(),
        }
    }
}

/// Two key names, used by scroll and zoom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TwoKeys {
    pub first: String,
    pub second: String,
}

impl Default for TwoKeys {
    fn default() -> Self {
        Self {
            first: "Q".into(),
            second: "E".into(),
        }
    }
}

/// One on-screen control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyBinding {
    /// Stable identifier referenced by edits.
    pub id: String,
    /// Trigger key: `W`, `Space`, `Mouse1`, `PadA`. Empty for pointer-driven
    /// controls, which use the mouse instead.
    pub key: String,
    pub kind: KeyKind,

    /// Centre of the control in percent of the emulator surface.
    pub x: f32,
    pub y: f32,
    /// Region size for region controls (aim area, wheel, stick); 0 = default.
    pub width: f32,
    pub height: f32,
    /// Rotation of a wheel/stick, in degrees.
    pub rotation: f32,

    /// 长按触发 / 按键后触发, and the cadence for repeat.
    pub trigger: TriggerMode,
    pub count: u32,
    pub interval_ms: u32,

    /// 滑动键位 direction, distance (percent of width) and duration.
    pub direction: SwipeDirection,
    pub distance: f32,
    pub duration_ms: u32,

    /// 方向按键 / 左摇杆: the four direction keys and how they act.
    pub keys: FourKeys,
    pub direction_mode: DirectionMode,
    /// Wheel radius in percent of the surface.
    pub radius: f32,

    /// 准星键: the X/Y region, sensitivity and recentre behaviour.
    pub axis_x: f32,
    pub axis_y: f32,
    pub sensitivity: f32,
    pub reset_outside: bool,

    /// 技能施法 parameters, named after the guide.
    pub cast_mode: CastMode,
    pub cast_radius: f32,
    pub wheel_radius: f32,
    pub cancel_key: String,
    pub follow_direction: bool,
    pub dpad_control: DpadControl,
    pub cast_op_mode: DirectionMode,
    pub stop_wheel_on_press: bool,

    /// 重力感应 / 视角移动: tilt or step amount.
    pub tilt_degrees: f32,
    pub step: f32,

    /// 滚动键 / 缩放键: the two keys and the amount.
    pub scroll_keys: TwoKeys,
    pub scroll_step: f32,
    pub zoom_keys: TwoKeys,
    pub zoom_amount: f32,

    /// 系统按键: the Android key event name.
    pub keycode: String,
    /// Optional literal text the binding types into the focused field
    /// (`adb shell input text`). Used with [`KeyKind::SystemKey`]: when set,
    /// pressing the host key types this text instead of sending `keycode`.
    /// ASCII printable only — `adb input text` cannot carry anything else.
    pub text: String,
}

impl Default for KeyBinding {
    fn default() -> Self {
        Self {
            id: String::new(),
            key: String::new(),
            kind: KeyKind::Tap,
            x: 50.0,
            y: 50.0,
            width: 0.0,
            height: 0.0,
            rotation: 0.0,
            trigger: TriggerMode::Press,
            count: 3,
            interval_ms: 60,
            direction: SwipeDirection::Up,
            distance: 18.0,
            duration_ms: 180,
            keys: FourKeys::default(),
            direction_mode: DirectionMode::Tap,
            radius: 16.0,
            axis_x: 60.0,
            axis_y: 60.0,
            sensitivity: 1.0,
            reset_outside: true,
            cast_mode: CastMode::Release,
            cast_radius: 12.0,
            wheel_radius: 20.0,
            cancel_key: String::new(),
            follow_direction: false,
            dpad_control: DpadControl::Off,
            cast_op_mode: DirectionMode::Swipe,
            stop_wheel_on_press: false,
            tilt_degrees: 15.0,
            step: 12.0,
            scroll_keys: TwoKeys {
                first: "PageUp".into(),
                second: "PageDown".into(),
            },
            scroll_step: 25.0,
            zoom_keys: TwoKeys {
                first: "Equal".into(),
                second: "Minus".into(),
            },
            zoom_amount: 25.0,
            keycode: "KEYCODE_BACK".into(),
            text: String::new(),
        }
    }
}

impl KeyBinding {
    /// Region size with the per-kind default applied.
    pub fn region(&self) -> (f32, f32) {
        let default = match self.kind {
            KeyKind::Aim => (self.axis_x, self.axis_y),
            KeyKind::Dpad | KeyKind::LeftStick => (self.radius * 2.0, self.radius * 2.0),
            KeyKind::Observe | KeyKind::ViewMove => (self.axis_x, self.axis_y),
            _ => (0.0, 0.0),
        };
        let width = if self.width > 0.0 {
            self.width
        } else {
            default.0
        };
        let height = if self.height > 0.0 {
            self.height
        } else {
            default.1
        };
        (width.max(1.0), height.max(1.0))
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.id.trim().is_empty() || self.id.len() > 64 {
            return Err(CoreError::InvalidConfig(
                "every key binding needs a short id".into(),
            ));
        }
        if !self.kind.pointer_driven() && self.key.trim().is_empty() {
            return Err(CoreError::InvalidConfig(format!(
                "{} needs a trigger key",
                self.kind.display_name()
            )));
        }
        if !self.key.trim().is_empty() {
            validate_key_name(&self.key, "trigger key")?;
        }
        if self.kind == KeyKind::SystemKey {
            if self.text.trim().is_empty() {
                validate_keycode(&self.keycode)?;
            } else {
                validate_text(&self.text)?;
            }
        }
        if self.kind == KeyKind::Dpad || self.kind == KeyKind::LeftStick {
            for (label, value) in [
                ("up", &self.keys.up),
                ("down", &self.keys.down),
                ("left", &self.keys.left),
                ("right", &self.keys.right),
            ] {
                validate_key_name(value, &format!("direction {label} key"))?;
            }
        }
        for (name, value) in [("x", self.x), ("y", self.y)] {
            if !(0.0..=100.0).contains(&value) {
                return Err(CoreError::InvalidConfig(format!(
                    "key binding {name} must be between 0 and 100 percent"
                )));
            }
        }
        for (name, value) in [
            ("width", self.width),
            ("height", self.height),
            ("axisX", self.axis_x),
            ("axisY", self.axis_y),
        ] {
            if !(0.0..=100.0).contains(&value) {
                return Err(CoreError::InvalidConfig(format!(
                    "key binding {name} must be between 0 and 100 percent"
                )));
            }
        }
        if !(1.0..=60.0).contains(&self.radius) {
            return Err(CoreError::InvalidConfig(
                "wheel radius must be between 1 and 60 percent".into(),
            ));
        }
        if !(1..=50).contains(&self.count) {
            return Err(CoreError::InvalidConfig(
                "repeat count must be between 1 and 50".into(),
            ));
        }
        if !(10..=5000).contains(&self.interval_ms) {
            return Err(CoreError::InvalidConfig(
                "repeat interval must be between 10 and 5000 ms".into(),
            ));
        }
        if !(1.0..=100.0).contains(&self.distance) {
            return Err(CoreError::InvalidConfig(
                "swipe distance must be between 1 and 100 percent".into(),
            ));
        }
        if !(20..=5000).contains(&self.duration_ms) {
            return Err(CoreError::InvalidConfig(
                "swipe duration must be between 20 and 5000 ms".into(),
            ));
        }
        if !(0.05..=10.0).contains(&self.sensitivity) {
            return Err(CoreError::InvalidConfig(
                "sensitivity must be between 0.05 and 10".into(),
            ));
        }
        if !(0.0..=360.0).contains(&self.rotation) {
            return Err(CoreError::InvalidConfig(
                "rotation must be between 0 and 360 degrees".into(),
            ));
        }
        Ok(())
    }
}

fn validate_key_name(value: &str, what: &str) -> CoreResult<()> {
    let key = value.trim();
    if key.is_empty()
        || key.len() > 32
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
    {
        return Err(CoreError::InvalidConfig(format!(
            "{what} must be a short key name such as W, F2, Space or Mouse1"
        )));
    }
    Ok(())
}

fn validate_keycode(value: &str) -> CoreResult<()> {
    let keycode = value.trim();
    if !keycode.starts_with("KEYCODE_")
        || keycode.len() > 48
        || !keycode
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(CoreError::InvalidConfig(
            "system-key bindings need an Android KEYCODE_* name".into(),
        ));
    }
    Ok(())
}

/// Text a binding may type into the guest. `adb shell input text` only takes
/// printable ASCII and treats its arguments as an argv list, so a leading `-`
/// or a space would be misread — reject both rather than escape them.
pub fn validate_text(value: &str) -> CoreResult<()> {
    let text = value.trim();
    if text.is_empty() || text.len() > 64 {
        return Err(CoreError::InvalidConfig(
            "key text must be 1 to 64 ASCII characters".into(),
        ));
    }
    let bad = text
        .chars()
        .any(|c| !c.is_ascii() || c.is_ascii_control() || c == ' ' || c == '%');
    if text.starts_with('-') || bad {
        return Err(CoreError::InvalidConfig(
            "key text only supports printable ASCII, without spaces or a leading '-'".into(),
        ));
    }
    Ok(())
}

/// One named set of controls — MuMu calls these 方案.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyMapScheme {
    pub id: String,
    pub name: String,
    pub bindings: Vec<KeyBinding>,
    /// True for schemes the user authored, false for the shipped default.
    pub custom: bool,
}

impl Default for KeyMapScheme {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "默认方案".into(),
            bindings: default_nav_bindings(),
            custom: false,
        }
    }
}

/// The three Android navigation keys every default layout must offer —
/// without them the emulator is a dead end (Esc is the MuMu default for Back).
fn default_nav_bindings() -> Vec<KeyBinding> {
    let make = |id: &str, key: &str, keycode: &str| KeyBinding {
        id: id.into(),
        key: key.into(),
        kind: KeyKind::SystemKey,
        keycode: keycode.into(),
        ..Default::default()
    };
    vec![
        make("default-esc-back", "Escape", "KEYCODE_BACK"),
        make("default-f1-home", "F1", "KEYCODE_HOME"),
        make("default-f2-recents", "F2", "KEYCODE_APP_SWITCH"),
    ]
}

/// Which input device a scheme is edited for — MuMu has 键鼠 / 手柄 tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InputDevice {
    #[default]
    KeyboardMouse,
    Gamepad,
}

/// The whole key-mapping feature: schemes plus the overlay settings that MuMu
/// keeps in its floating panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyMapConfig {
    /// Scheme currently in use.
    pub active: String,
    pub schemes: Vec<KeyMapScheme>,
    /// 显示按键提示.
    pub show_hints: bool,
    /// 按键提示透明度, 0.15 - 1.0.
    pub hint_opacity: f32,
    /// 灵敏度.
    pub sensitivity: f32,
    /// Which palette tab the editor shows.
    pub device: InputDevice,
    /// Remember the last time each scheme was edited, for the scheme list.
    pub updated_at: Option<String>,
}

impl Default for KeyMapConfig {
    fn default() -> Self {
        Self {
            active: "default".into(),
            schemes: vec![KeyMapScheme::default()],
            show_hints: true,
            hint_opacity: 0.85,
            sensitivity: 1.0,
            device: InputDevice::KeyboardMouse,
            updated_at: None,
        }
    }
}

impl KeyMapConfig {
    /// Fill the shipped default scheme with the navigation keys when it is
    /// still empty. Configs written before the default layout existed have
    /// `bindings: []`, which left no key able to send Back/Home/Recents.
    pub fn ensure_nav_defaults(&mut self) {
        for scheme in &mut self.schemes {
            if scheme.id == "default" && !scheme.custom && scheme.bindings.is_empty() {
                scheme.bindings = default_nav_bindings();
            }
        }
    }

    pub fn active_scheme(&self) -> Option<&KeyMapScheme> {
        self.schemes
            .iter()
            .find(|scheme| scheme.id == self.active)
            .or_else(|| self.schemes.first())
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.schemes.len() > 32 {
            return Err(CoreError::InvalidConfig(
                "at most 32 key-map schemes are supported".into(),
            ));
        }
        if !(0.15..=1.0).contains(&self.hint_opacity) {
            return Err(CoreError::InvalidConfig(
                "overlay opacity must be between 0.15 and 1".into(),
            ));
        }
        if !(0.05..=10.0).contains(&self.sensitivity) {
            return Err(CoreError::InvalidConfig(
                "sensitivity must be between 0.05 and 10".into(),
            ));
        }
        let mut scheme_ids = std::collections::HashSet::new();
        for scheme in &self.schemes {
            if scheme.id.trim().is_empty() || scheme.id.len() > 64 {
                return Err(CoreError::InvalidConfig(
                    "every scheme needs a short id".into(),
                ));
            }
            if !scheme_ids.insert(scheme.id.as_str()) {
                return Err(CoreError::InvalidConfig(format!(
                    "duplicate key-map scheme id {:?}",
                    scheme.id
                )));
            }
            if scheme.bindings.len() > 64 {
                return Err(CoreError::InvalidConfig(
                    "at most 64 key bindings are supported per scheme".into(),
                ));
            }
            let mut binding_ids = std::collections::HashSet::new();
            for binding in &scheme.bindings {
                binding.validate()?;
                if !binding_ids.insert(binding.id.as_str()) {
                    return Err(CoreError::InvalidConfig(format!(
                        "duplicate key binding id {:?}",
                        binding.id
                    )));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(kind: KeyKind, key: &str) -> KeyBinding {
        KeyBinding {
            id: format!("id-{key}-{kind:?}"),
            key: key.into(),
            kind,
            ..KeyBinding::default()
        }
    }

    #[test]
    fn default_config_is_valid() {
        KeyMapConfig::default().validate().expect("default key map");
    }

    #[test]
    fn every_kind_from_the_palette_is_addressable() {
        // The guide lists 13 keyboard/mouse controls plus two sticks.
        let kinds = [
            KeyKind::Tap,
            KeyKind::Repeat,
            KeyKind::Swipe,
            KeyKind::Dpad,
            KeyKind::Aim,
            KeyKind::ViewMove,
            KeyKind::Fire,
            KeyKind::WalkRight,
            KeyKind::Cast,
            KeyKind::Gravity,
            KeyKind::Scroll,
            KeyKind::Zoom,
            KeyKind::Observe,
            KeyKind::LeftStick,
            KeyKind::RightStick,
            KeyKind::SystemKey,
        ];
        assert_eq!(kinds.len(), 16);
        for kind in kinds {
            let json = serde_json::to_string(&kind).expect("serialize kind");
            let back: KeyKind = serde_json::from_str(&json).expect("deserialize kind");
            assert_eq!(back, kind);
        }
    }

    #[test]
    fn pointer_driven_controls_do_not_need_a_key() {
        for kind in [KeyKind::Aim, KeyKind::Fire, KeyKind::WalkRight] {
            let control = KeyBinding {
                id: format!("id-{kind:?}"),
                kind,
                key: String::new(),
                ..KeyBinding::default()
            };
            control.validate().expect("pointer control needs no key");
        }
        let tap = KeyBinding {
            id: "tap".into(),
            kind: KeyKind::Tap,
            key: String::new(),
            ..KeyBinding::default()
        };
        assert!(tap.validate().is_err());
    }

    #[test]
    fn gravity_is_reported_as_unsupported_not_hidden() {
        assert!(!KeyKind::Gravity.is_supported());
        assert!(KeyKind::Gravity.unsupported_reason().is_some());
        assert!(KeyKind::Tap.is_supported());
        assert!(KeyKind::Tap.unsupported_reason().is_none());
    }

    #[test]
    fn scheme_with_duplicate_binding_ids_is_rejected() {
        let duplicate = binding(KeyKind::Tap, "Space");
        let config = KeyMapConfig {
            active: "default".into(),
            schemes: vec![KeyMapScheme {
                id: "default".into(),
                name: "x".into(),
                bindings: vec![duplicate.clone(), duplicate],
                custom: true,
            }],
            ..KeyMapConfig::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn region_uses_the_per_kind_default() {
        let aim = KeyBinding {
            kind: KeyKind::Aim,
            axis_x: 70.0,
            axis_y: 55.0,
            ..KeyBinding::default()
        };
        assert_eq!(aim.region(), (70.0, 55.0));

        let wheel = KeyBinding {
            kind: KeyKind::Dpad,
            radius: 10.0,
            ..KeyBinding::default()
        };
        assert_eq!(wheel.region(), (20.0, 20.0));
    }

    #[test]
    fn text_bindings_validate_like_system_keys() {
        let mut binding = KeyBinding {
            id: "typing".into(),
            key: "Home".into(),
            kind: KeyKind::SystemKey,
            text: "hello123".into(),
            ..KeyBinding::default()
        };
        binding.validate().expect("printable ASCII text is accepted");
        for bad in ["", "has space", "-leading", "caf\u{e9}"] {
            binding.text = bad.into();
            assert!(binding.validate().is_err(), "{bad:?} must be rejected");
        }
        binding.text.clear();
        binding.keycode = "not-a-keycode".into();
        assert!(binding.validate().is_err());
    }
}
