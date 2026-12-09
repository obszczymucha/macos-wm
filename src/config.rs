//! Hotkeys and key remaps, read once at startup from `~/.config/macos-wm/config.yaml`.

use crate::display::Target;
use crate::hotkeys::Action;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::PathBuf;

/// Every key in `KEYS` has a virtual keycode below this.
pub const KEYCODE_COUNT: usize = 128;

/// A key combination and the one it turns into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Remap {
    pub from: Modifiers,
    pub keycode: usize,
    pub to: Modifiers,
    pub to_keycode: usize,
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
    pub remaps: Vec<Remap>,
}

impl Config {
    fn empty() -> Self {
        Config {
            hotkeys: Vec::new(),
            remaps: Vec::new(),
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
        let (modifiers, keycode) = parse_source(keys)?;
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
        let (from, keycode) = parse_source(keys)?;
        let (to, to_keycode) = parse_keys(target).map_err(|e| format!("\"{keys}\": {e}"))?;
        if config
            .remaps
            .iter()
            .any(|r| r.from == from && r.keycode == keycode)
            || find_hotkey(&config.hotkeys, from, keycode).is_some()
        {
            return Err(format!("\"{keys}\" is mapped more than once"));
        }
        config.remaps.push(Remap {
            from,
            keycode,
            to,
            to_keycode,
        });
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

/// Find the index of the remap for a key-down.
///
/// Modifiers must match exactly, so e.g. a remap of Option+H leaves Cmd+Option+H
/// ("Hide Others") alone. The exception is an extra Shift when the target moves
/// the cursor: with Option+H as Left, Option+Shift+H is Shift+Left (extend
/// selection), unless it has a remap of its own.
pub fn find_remap(remaps: &[Remap], modifiers: Modifiers, keycode: usize) -> Option<usize> {
    let find = |modifiers, any_target| {
        remaps.iter().position(|r| {
            r.keycode == keycode
                && r.from == modifiers
                && (any_target || moves_cursor(r.to_keycode))
        })
    };
    let unshifted = Modifiers {
        shift: false,
        ..modifiers
    };
    find(modifiers, true).or_else(|| find(unshifted, false))
}

/// Arrow keys, Home, End, Page Up and Page Down.
fn moves_cursor(keycode: usize) -> bool {
    matches!(keycode, 0x7B..=0x7E | 0x73 | 0x77 | 0x74 | 0x79)
}

/// Parse the keys of a hotkey or the source of a remap.
fn parse_source(keys: &str) -> Result<(Modifiers, usize), String> {
    let (modifiers, keycode) = parse_keys(keys)?;
    // Without one of these it would take over ordinary typing.
    if !(modifiers.cmd || modifiers.ctrl || modifiers.option) {
        return Err(format!("\"{keys}\": needs cmd, ctrl or option"));
    }
    Ok((modifiers, keycode))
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

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        cmd: false,
        ctrl: false,
        option: false,
        shift: false,
    };
    const CMD: Modifiers = Modifiers { cmd: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
    const OPTION: Modifiers = Modifiers {
        option: true,
        ..NONE
    };

    fn shift(modifiers: Modifiers) -> Modifiers {
        Modifiers {
            shift: true,
            ..modifiers
        }
    }

    const EXAMPLE: &str = include_str!("../docs/config.example.yaml");

    #[test]
    fn example_remaps_are_vim_arrows() {
        let remaps = parse(EXAMPLE).unwrap().remaps;
        assert_eq!(remaps.len(), 4);
        // H -> Left, J -> Down, K -> Up, L -> Right
        for (keycode, to_keycode) in [(0x04, 0x7B), (0x26, 0x7D), (0x28, 0x7E), (0x25, 0x7C)] {
            for modifiers in [OPTION, shift(OPTION)] {
                let remap = remaps[find_remap(&remaps, modifiers, keycode).unwrap()];
                assert_eq!((remap.to, remap.to_keycode), (NONE, to_keycode));
            }
            let cmd_option = Modifiers {
                cmd: true,
                ..OPTION
            };
            for modifiers in [NONE, shift(NONE), CMD, cmd_option] {
                assert!(find_remap(&remaps, modifiers, keycode).is_none());
            }
        }
    }

    #[test]
    fn remaps_any_modifiers() {
        let yaml = "remaps:
  ctrl+c: cmd+c
  cmd+c: ctrl+c
  ctrl+option+c: cmd+shift+v
  option+h: left
  option+shift+h: home
  option+a: 1";
        let remaps = parse(yaml).unwrap().remaps;
        let ctrl_option = Modifiers {
            ctrl: true,
            ..OPTION
        };
        for (from, keycode, to, to_keycode) in [
            (CTRL, 0x08, CMD, 0x08),
            (CMD, 0x08, CTRL, 0x08),
            (ctrl_option, 0x08, shift(CMD), 0x09),
            (OPTION, 0x04, NONE, 0x7B),
            (shift(OPTION), 0x04, NONE, 0x73),
            (OPTION, 0x00, NONE, 0x12),
        ] {
            let remap = remaps[find_remap(&remaps, from, keycode).unwrap()];
            assert_eq!((remap.to, remap.to_keycode), (to, to_keycode));
        }
        // An extra Shift only carries over to keys that move the cursor.
        assert!(find_remap(&remaps, shift(CTRL), 0x08).is_none());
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
            assert!(config.remaps.is_empty());
        }
    }

    #[test]
    fn rejects_mistakes() {
        for yaml in [
            "remaps:\n  h: left",
            "remaps:\n  shift+h: left",
            "remaps:\n  option+h: nope",
            "remaps:\n  option+h: super+a",
            "remaps:\n  option+h: cmd",
            "hotkeys:\n  cmd+c: focus-top\nremaps:\n  cmd+c: ctrl+c",
            "remaps:\n  option+nope: left",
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
