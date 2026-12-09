use crate::config::{self, Config, Modifiers, Remap};
use crate::display::Target;
use std::sync::OnceLock;

/// What a matched hotkey should do. Executed on the worker thread, never on the
/// event-tap thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Focus(Target),
    MoveWindow(Target),
}

/// Set once at startup, before the event tap runs.
static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn set_config(config: Config) {
    let _ = CONFIG.set(config);
}

/// Get a remap by the index `resolve_remap` returned.
pub fn remap(index: usize) -> Option<Remap> {
    CONFIG.get()?.remaps.get(index).copied()
}

/// Map a key-down to the index of its remap, if it has one.
pub fn resolve_remap(keycode: usize, modifiers: Modifiers) -> Option<usize> {
    config::find_remap(&CONFIG.get()?.remaps, modifiers, keycode)
}

/// Map a key-down to an action, if it is one of the configured hotkeys.
///
/// Modifier state is read from the event's flags rather than tracked across
/// separate key-up/key-down events. That means it works with either the left or
/// right Cmd/Shift, and - unlike a hand-maintained flag - it can never get stuck
/// "on" if a key-release is ever missed (e.g. while the tap was briefly
/// disabled).
pub fn resolve(keycode: i64, modifiers: Modifiers) -> Option<Action> {
    let keycode = usize::try_from(keycode).ok()?;
    let action = config::find_hotkey(&CONFIG.get()?.hotkeys, modifiers, keycode)?.action;
    crate::debug!("hotkey: {action:?}");
    Some(action)
}
