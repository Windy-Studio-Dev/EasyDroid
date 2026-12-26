// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Built-in key-mapping presets.
//!
//! The editor exposes sixteen binding kinds, which is the right amount of
//! power for someone who already knows what a "cast" binding is and far too
//! much for a first-time user staring at a blank screen. A preset is a
//! complete, playable layout for a genre: the user picks "射击游戏" and gets
//! WASD + a crosshair + fire + jump, then adjusts.
//!
//! Presets are ordinary `KeyBinding[]` values, so they go through exactly the
//! same save path and the same overlay renderer as a hand-built layout - there
//! is no second code path to keep in sync.

use serde::Serialize;

/// A named starting point shown in the editor's preset picker.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeymapPreset {
    /// Stable identifier persisted in config.
    pub id: &'static str,
    /// Chinese display name (the UI is bilingual; this is the fallback).
    pub label_zh: &'static str,
    /// English display name.
    pub label_en: &'static str,
    /// One-line description of what the layout is for.
    pub hint_zh: &'static str,
    pub hint_en: &'static str,
    /// Bindings, using the same JSON shape the frontend persists.
    pub bindings: Vec<serde_json::Value>,
}

fn b(kind: &str, key: &str, x: f64, y: f64) -> serde_json::Value {
    // Keep this in sync with the defaults in `keymap-editor.ts:newBinding`.
    let mut m = serde_json::Map::new();
    m.insert("id".into(), serde_json::json!(format!("preset-{kind}-{key}-{x}-{y}")));
    m.insert("key".into(), serde_json::json!(key));
    m.insert("kind".into(), serde_json::json!(kind));
    m.insert("x".into(), serde_json::json!(x));
    m.insert("y".into(), serde_json::json!(y));
    m.insert("width".into(), serde_json::json!(9.0));
    m.insert("height".into(), serde_json::json!(9.0));
    m.insert("rotation".into(), serde_json::json!(0.0));
    m.insert("trigger".into(), serde_json::json!("press"));
    m.insert("count".into(), serde_json::json!(3));
    m.insert("intervalMs".into(), serde_json::json!(50));
    m.insert("direction".into(), serde_json::json!("up"));
    m.insert("distance".into(), serde_json::json!(20.0));
    m.insert("durationMs".into(), serde_json::json!(150));
    m.insert("keys".into(), serde_json::json!({ "up": "", "down": "", "left": "", "right": "" }));
    m.insert("directionMode".into(), serde_json::json!("tap"));
    m.insert("radius".into(), serde_json::json!(15.0));
    m.insert("axisX".into(), serde_json::json!(0.0));
    m.insert("axisY".into(), serde_json::json!(0.0));
    m.insert("sensitivity".into(), serde_json::json!(1.0));
    m.insert("resetOutside".into(), serde_json::json!(false));
    m.insert("custom".into(), serde_json::json!(false));
    serde_json::Value::Object(m)
}

/// A "system key" binding: `key` is the **host** key the hook reports (F1,
/// Escape, …) and `keycode` is the Android key that gets injected.  The old
/// presets passed the Android keycode as the host key and never set `keycode`,
/// so these bindings could never fire.
fn sys(host_key: &str, keycode: &str, x: f64, y: f64) -> serde_json::Value {
    let mut m = b("system_key", host_key, x, y);
    if let Some(obj) = m.as_object_mut() {
        obj.insert("keycode".into(), serde_json::json!(keycode));
    }
    m
}

/// All presets, in the order the picker shows them.
pub fn presets() -> Vec<KeymapPreset> {
    vec![
        fps(),
        moba(),
        retro(),
        empty(),
    ]
}

/// Shooting games: WASD movement, mouse look, left click to fire.
fn fps() -> KeymapPreset {
    let mut bindings = Vec::new();

    // Movement stick driven by WASD.
    let mut stick = b("dpad", "W", 16.0, 68.0);
    if let Some(obj) = stick.as_object_mut() {
        obj.insert("keys".into(), serde_json::json!({
            "up": "W", "down": "S", "left": "A", "right": "D"
        }));
        obj.insert("radius".into(), serde_json::json!(18.0));
        obj.insert("directionMode".into(), serde_json::json!("stick"));
    }
    bindings.push(stick);

    // Crosshair: mouse movement maps to the aim binding.
    let mut aim = b("aim", "MOUSE_MOVE", 62.0, 46.0);
    if let Some(obj) = aim.as_object_mut() {
        obj.insert("sensitivity".into(), serde_json::json!(1.2));
    }
    bindings.push(aim);

    bindings.push(b("fire", "MOUSE_LEFT", 78.0, 62.0));
    bindings.push(b("tap", "SPACE", 78.0, 44.0)); // jump
    bindings.push(b("tap", "R", 88.0, 30.0)); // reload
    bindings.push(b("tap", "E", 70.0, 30.0)); // interact
    bindings.push(b("scroll", "MOUSE_WHEEL", 90.0, 50.0)); // weapon switch
    bindings.push(sys("F1", "KEYCODE_BACK", 6.0, 8.0));
    bindings.push(sys("F2", "KEYCODE_APP_SWITCH", 14.0, 8.0));

    KeymapPreset {
        id: "fps",
        label_zh: "射击游戏",
        label_en: "Shooter",
        hint_zh: "WASD 移动、鼠标转视角、左键开火",
        hint_en: "WASD to move, mouse to look, left click to fire",
        bindings,
    }
}

/// MOBA / action RPG: click to move, skills on QWER.
fn moba() -> KeymapPreset {
    let mut bindings = Vec::new();
    bindings.push(b("walk_right", "MOUSE_RIGHT", 50.0, 50.0));
    bindings.push(b("tap", "Q", 74.0, 76.0));
    bindings.push(b("tap", "W", 82.0, 68.0));
    bindings.push(b("tap", "E", 90.0, 60.0));
    bindings.push(b("tap", "R", 96.0, 52.0));
    bindings.push(b("tap", "B", 60.0, 88.0)); // recall
    bindings.push(b("scroll", "MOUSE_WHEEL", 20.0, 50.0)); // zoom
    bindings.push(sys("F1", "KEYCODE_BACK", 6.0, 8.0));

    KeymapPreset {
        id: "moba",
        label_zh: "MOBA / 动作",
        label_en: "MOBA / Action",
        hint_zh: "右键移动、QWER 技能",
        hint_en: "Right click to move, QWER for skills",
        bindings,
    }
}

/// Retro / platformer: arrows + two action buttons.
fn retro() -> KeymapPreset {
    let mut bindings = Vec::new();
    let mut dpad = b("dpad", "Up", 16.0, 70.0);
    if let Some(obj) = dpad.as_object_mut() {
        obj.insert("keys".into(), serde_json::json!({
            "up": "Up", "down": "Down",
            "left": "Left", "right": "Right"
        }));
        obj.insert("radius".into(), serde_json::json!(18.0));
    }
    bindings.push(dpad);
    bindings.push(b("tap", "J", 82.0, 66.0)); // A
    bindings.push(b("tap", "K", 92.0, 56.0)); // B
    bindings.push(b("tap", "Enter", 50.0, 88.0)); // start
    bindings.push(sys("F1", "KEYCODE_BACK", 6.0, 8.0));

    KeymapPreset {
        id: "retro",
        label_zh: "复古 / 平台跳跃",
        label_en: "Retro / Platformer",
        hint_zh: "方向键移动、J/K 跳跃攻击",
        hint_en: "Arrow keys to move, J/K to jump and attack",
        bindings,
    }
}

/// Nothing at all - the "I'll build it myself" option.
fn empty() -> KeymapPreset {
    KeymapPreset {
        id: "empty",
        label_zh: "空白",
        label_en: "Blank",
        hint_zh: "从零开始自定义",
        hint_en: "Start from scratch",
        bindings: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_has_an_id_and_labels() {
        for p in presets() {
            assert!(!p.id.is_empty());
            assert!(!p.label_zh.is_empty());
            assert!(!p.label_en.is_empty());
        }
    }

    #[test]
    fn bindings_carry_the_fields_the_editor_expects() {
        for p in presets() {
            for binding in &p.bindings {
                let obj = binding.as_object().expect("binding is an object");
                for field in [
                    "id", "key", "kind", "x", "y", "width", "height", "trigger", "direction",
                ] {
                    assert!(obj.contains_key(field), "{} missing {field}", p.id);
                }
            }
        }
    }
}
