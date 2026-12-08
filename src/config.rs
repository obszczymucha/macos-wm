//! Hotkeys and key remaps, read once at startup from `~/.config/macos-wm/config.yaml`.

use crate::display::Target;
use crate::hotkeys::Action;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::PathBuf;

/// Every key in `KEYS` has a virtual keycode below this.
pub const KEYCODE_COUNT: usize = 128;

/// The key a remapped key turns into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Remap {
    pub to_keycode: i64,
    /// The character macOS attaches to the target key (arrow keys use the
    /// private-use "function key" code points, e.g. NSLeftArrowFunctionKey).
    pub to_char: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Modifiers {
    pub cmd: bool,
    pub ctrl: bool,
    pub option: bool,
    pub shift: bool,
}

pub struct Hotkey {
    pub modifiers: Modifiers,
    pub keycode: usize,
    pub action: Action,
}

pub struct Config {
    pub hotkeys: Vec<Hotkey>,
    /// Indexed by source keycode.
    pub remaps: [Option<Remap>; KEYCODE_COUNT],
}

impl Config {
    fn empty() -> Self {
        Config {
            hotkeys: Vec::new(),
            remaps: [None; KEYCODE_COUNT],
        }
    }
}

/// The file as written. Sections are optional so that one with every entry
/// commented out means "none".
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    hotkeys: Option<BTreeMap<String, String>>,
    remaps: Option<BTreeMap<String, String>>,
}

/// Key names and their macOS virtual keycodes (Carbon's `Events.h`).
/// These are physical positions, named after the US layout. Also listed in
/// `docs/config.example.yaml`.
#[rustfmt::skip]
const KEYS: &[(&str, usize)] = &[
    ("a", 0x00), ("b", 0x0B), ("c", 0x08), ("d", 0x02), ("e", 0x0E), ("f", 0x03),
    ("g", 0x05), ("h", 0x04), ("i", 0x22), ("j", 0x26), ("k", 0x28), ("l", 0x25),
    ("m", 0x2E), ("n", 0x2D), ("o", 0x1F), ("p", 0x23), ("q", 0x0C), ("r", 0x0F),
    ("s", 0x01), ("t", 0x11), ("u", 0x20), ("v", 0x09), ("w", 0x0D), ("x", 0x07),
    ("y", 0x10), ("z", 0x06),
    ("0", 0x1D), ("1", 0x12), ("2", 0x13), ("3", 0x14), ("4", 0x15),
    ("5", 0x17), ("6", 0x16), ("7", 0x1A), ("8", 0x1C), ("9", 0x19),
    ("minus", 0x1B), ("equal", 0x18), ("leftbracket", 0x21), ("rightbracket", 0x1E),
    ("backslash", 0x2A), ("semicolon", 0x29), ("quote", 0x27), ("comma", 0x2B),
    ("period", 0x2F), ("slash", 0x2C), ("grave", 0x32),
    ("space", 0x31), ("tab", 0x30), ("return", 0x24), ("escape", 0x35),
    ("delete", 0x33), ("forwarddelete", 0x75),
    ("left", 0x7B), ("right", 0x7C), ("up", 0x7E), ("down", 0x7D),
    ("home", 0x73), ("end", 0x77), ("pageup", 0x74), ("pagedown", 0x79),
    ("f1", 0x7A), ("f2", 0x78), ("f3", 0x63), ("f4", 0x76), ("f5", 0x60), ("f6", 0x61),
    ("f7", 0x62), ("f8", 0x64), ("f9", 0x65), ("f10", 0x6D), ("f11", 0x67), ("f12", 0x6F),
];

/// Load the user's config. No config file means no hotkeys and no remaps.
pub fn load() -> Result<Config, String> {
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(Config::empty());
    };
    let path = PathBuf::from(home).join(".config/macos-wm/config.yaml");
    match std::fs::read_to_string(&path) {
        Ok(yaml) => parse(&yaml),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Config::empty()),
        Err(e) => Err(e.to_string()),
    }
    .map_err(|e| format!("{}: {e}", path.display()))
}

fn parse(yaml: &str) -> Result<Config, String> {
    let raw: RawConfig = serde_saphyr::from_str(yaml).map_err(|e| e.to_string())?;
    let hotkeys = raw.hotkeys.unwrap_or_default();
    let remaps = raw.remaps.unwrap_or_default();
    let mut config = Config::empty();

    for (keys, action) in &hotkeys {
        let (modifiers, keycode) = parse_keys(keys)?;
        // Without one of these the hotkey would swallow ordinary typing.
        if !(modifiers.cmd || modifiers.ctrl || modifiers.option) {
            return Err(format!("\"{keys}\": hotkeys need cmd, ctrl or option"));
        }
        if find_hotkey(&config.hotkeys, modifiers, keycode).is_some() {
            return Err(format!("\"{keys}\" is mapped more than once"));
        }
        let action = parse_action(action).map_err(|e| format!("\"{keys}\": {e}"))?;
        config.hotkeys.push(Hotkey {
            modifiers,
            keycode,
            action,
        });
    }

    for (keys, target) in &remaps {
        let (modifiers, keycode) = parse_keys(keys)?;
        let option_only = Modifiers {
            option: true,
            ..Default::default()
        };
        if modifiers != option_only {
            return Err(format!(
                "\"{keys}\": remaps must be option+<key>, e.g. option+h"
            ));
        }
        let remap = parse_target(target).map_err(|e| format!("\"{keys}\": {e}"))?;
        if config.remaps[keycode].replace(remap).is_some()
            || find_hotkey(&config.hotkeys, modifiers, keycode).is_some()
        {
            return Err(format!("\"{keys}\" is mapped more than once"));
        }
    }

    for (keys, action) in &hotkeys {
        println!("Mapped {keys} to {action}.");
    }
    for (keys, target) in &remaps {
        println!("Remapped {keys} to {target}.");
    }
    Ok(config)
}

/// Find the hotkey for exactly these modifiers and this key.
pub fn find_hotkey(hotkeys: &[Hotkey], modifiers: Modifiers, keycode: usize) -> Option<&Hotkey> {
    hotkeys
        .iter()
        .find(|h| h.modifiers == modifiers && h.keycode == keycode)
}

/// Parse e.g. `cmd+shift+k`.
fn parse_keys(keys: &str) -> Result<(Modifiers, usize), String> {
    let lower = keys.to_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    let mut modifiers = Modifiers::default();
    for part in parts {
        match part {
            "cmd" => modifiers.cmd = true,
            "ctrl" => modifiers.ctrl = true,
            "option" => modifiers.option = true,
            "shift" => modifiers.shift = true,
            _ => {
                return Err(format!(
                    "\"{keys}\": unknown modifier \"{part}\", expected cmd, ctrl, option or shift"
                ))
            }
        }
    }
    KEYS.iter()
        .find(|(name, _)| *name == key)
        .map(|(_, keycode)| (modifiers, *keycode))
        .ok_or_else(|| format!("\"{keys}\": unknown key \"{key}\""))
}

fn parse_action(action: &str) -> Result<Action, String> {
    match action.to_lowercase().as_str() {
        "focus-top" => Ok(Action::Focus(Target::Top)),
        "focus-bottom" => Ok(Action::Focus(Target::Bottom)),
        "move-top" => Ok(Action::MoveWindow(Target::Top)),
        "move-bottom" => Ok(Action::MoveWindow(Target::Bottom)),
        _ => Err(format!(
            "unknown action \"{action}\", expected focus-top, focus-bottom, move-top or move-bottom"
        )),
    }
}

// ponytail: arrows only. Other targets need their own character and event flags
// (see `apply_remap`).
fn parse_target(target: &str) -> Result<Remap, String> {
    let (to_keycode, to_char) = match target.to_lowercase().as_str() {
        "left" => (0x7B, 0xF702),
        "right" => (0x7C, 0xF703),
        "down" => (0x7D, 0xF701),
        "up" => (0x7E, 0xF700),
        _ => {
            return Err(format!(
                "unsupported target \"{target}\", expected left, right, up or down"
            ))
        }
    };
    Ok(Remap {
        to_keycode,
        to_char,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../docs/config.example.yaml");

    #[test]
    fn example_remaps_are_vim_arrows() {
        let remaps = parse(EXAMPLE).unwrap().remaps;
        let got: Vec<_> = (0..KEYCODE_COUNT)
            .filter_map(|k| remaps[k].map(|r| (k, r.to_keycode, r.to_char)))
            .collect();
        assert_eq!(
            got,
            [
                (0x04, 0x7B, 0xF702), // H -> Left
                (0x25, 0x7C, 0xF703), // L -> Right
                (0x26, 0x7D, 0xF701), // J -> Down
                (0x28, 0x7E, 0xF700), // K -> Up
            ]
        );
    }

    #[test]
    fn example_hotkeys() {
        let hotkeys = parse(EXAMPLE).unwrap().hotkeys;
        assert_eq!(hotkeys.len(), 4);
        for (shift, keycode, action) in [
            (false, 0x28, Action::Focus(Target::Top)),
            (false, 0x26, Action::Focus(Target::Bottom)),
            (true, 0x28, Action::MoveWindow(Target::Top)),
            (true, 0x26, Action::MoveWindow(Target::Bottom)),
        ] {
            let cmd = Modifiers {
                cmd: true,
                shift,
                ..Default::default()
            };
            assert_eq!(find_hotkey(&hotkeys, cmd, keycode).unwrap().action, action);
            let cmd_ctrl = Modifiers { ctrl: true, ..cmd };
            assert!(find_hotkey(&hotkeys, cmd_ctrl, keycode).is_none());
        }
    }

    #[test]
    fn every_key_is_valid_and_unique() {
        let mut seen = [false; KEYCODE_COUNT];
        for (name, keycode) in KEYS {
            assert!(!seen[*keycode], "{name} reuses a keycode");
            seen[*keycode] = true;
            assert!(parse(&format!("remaps:\n  option+{name}: left")).is_ok());
        }
    }

    #[test]
    fn empty_sections() {
        for yaml in ["hotkeys:\nremaps:\n", "hotkeys: {}", "remaps: {}"] {
            let config = parse(yaml).unwrap();
            assert!(config.hotkeys.is_empty());
            assert!(config.remaps.iter().all(Option::is_none));
        }
    }

    #[test]
    fn rejects_mistakes() {
        for yaml in [
            "remaps:\n  h: left",
            "remaps:\n  cmd+h: left",
            "remaps:\n  option+nope: left",
            "remaps:\n  option+h: a",
            "remaps:\n  option+h: left\n  option+h: right",
            "remaps:\n  option+h: left\n  Option+H: right",
            "remap:\n  option+h: left",
            "remaps: [",
            "hotkeys:\n  k: focus-top",
            "hotkeys:\n  shift+k: focus-top",
            "hotkeys:\n  super+k: focus-top",
            "hotkeys:\n  cmd+: focus-top",
            "hotkeys:\n  cmd+k: nope",
            "hotkeys:\n  cmd+shift+k: focus-top\n  shift+cmd+k: move-top",
            "hotkeys:\n  option+h: focus-top\nremaps:\n  option+h: left",
        ] {
            match parse(yaml) {
                Ok(_) => panic!("accepted: {yaml}"),
                Err(e) => println!("{e}"),
            }
        }
    }
}
