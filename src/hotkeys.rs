use crate::display::Target;

/// What a matched hotkey should do. Executed on the worker thread, never on the
/// event-tap thread.
pub enum Action {
    Focus(Target),
    MoveWindow(Target),
}

// macOS virtual key codes (layout-independent, from Carbon's `Events.h`).
const KEY_H: i64 = 0x04; // 4
const KEY_L: i64 = 0x25; // 37
const KEY_J: i64 = 0x26; // 38
const KEY_K: i64 = 0x28; // 40
const KEY_LEFT: i64 = 0x7B; // 123
const KEY_RIGHT: i64 = 0x7C; // 124
const KEY_DOWN: i64 = 0x7D; // 125
const KEY_UP: i64 = 0x7E; // 126

/// A key rewritten to another key, e.g. Option+H -> Left.
#[derive(Clone, Copy)]
pub struct Remap {
    /// Index into `REMAPS`, so the tap can remember which remaps are held down.
    pub slot: usize,
    pub to_keycode: i64,
    /// The character macOS attaches to the target key (arrow keys use the
    /// private-use "function key" code points, e.g. NSLeftArrowFunctionKey).
    pub to_char: u16,
}

/// Option+H/J/K/L -> vim-style arrows: (source keycode, target keycode, char).
pub const REMAPS: [(i64, i64, u16); 4] = [
    (KEY_H, KEY_LEFT, 0xF702),
    (KEY_L, KEY_RIGHT, 0xF703),
    (KEY_J, KEY_DOWN, 0xF701),
    (KEY_K, KEY_UP, 0xF700),
];

/// Look up the remap for a source keycode, ignoring modifiers.
pub fn remap_for(keycode: i64) -> Option<Remap> {
    REMAPS
        .iter()
        .position(|(from, _, _)| *from == keycode)
        .map(|slot| Remap {
            slot,
            to_keycode: REMAPS[slot].1,
            to_char: REMAPS[slot].2,
        })
}

/// Map a key-down to a key remap, if it is one.
///
/// Only fires for Option without Cmd/Ctrl, so Cmd+J/K (our window hotkeys) and
/// system shortcuts like Cmd+Option+H ("Hide Others") are left alone. Shift is
/// allowed and kept, so Option+Shift+H becomes Shift+Left (extend selection).
pub fn resolve_remap(keycode: i64, option: bool, cmd: bool, ctrl: bool) -> Option<Remap> {
    if !option || cmd || ctrl {
        return None;
    }
    remap_for(keycode)
}

/// Map a key-down to an action, if it is one of our hotkeys.
///
/// Modifier state is read from the event's flags rather than tracked across
/// separate key-up/key-down events. That means it works with either the left or
/// right Cmd/Shift, and - unlike a hand-maintained flag - it can never get stuck
/// "on" if a key-release is ever missed (e.g. while the tap was briefly
/// disabled).
pub fn resolve(keycode: i64, cmd: bool, shift: bool) -> Option<Action> {
    if !cmd {
        return None;
    }

    match (keycode, shift) {
        (KEY_K, true) => {
            crate::debug!("Cmd+Shift+K");
            Some(Action::MoveWindow(Target::Top))
        }
        (KEY_K, false) => {
            crate::debug!("Cmd+K");
            Some(Action::Focus(Target::Top))
        }
        (KEY_J, true) => {
            crate::debug!("Cmd+Shift+J");
            Some(Action::MoveWindow(Target::Bottom))
        }
        (KEY_J, false) => {
            crate::debug!("Cmd+J");
            Some(Action::Focus(Target::Bottom))
        }
        _ => None,
    }
}
