//! Our own Core Graphics event tap.
//!
//! We drive the `CGEventTap` directly instead of relying on a crate like `rdev`
//! for one crucial reason: macOS *disables* an event tap whose callback takes
//! too long to return, and it does so silently. When that happens the only way
//! to recover - short of restarting the process - is to notice the
//! `kCGEventTapDisabledBy*` notifications macOS delivers an call
//! `CGEventTapEnable` again. `rdev::grab` neither exposes the tap handle nor
//! handles those notifications, so once the tap was disabled the hotkeys stayed
//! dead until a restart. See `tap_callback` for the recovery logic.
//!
//! We also keep the tap callback itself trivial: it only reads the keycode and
//! modifier flags and hands any matched hotkey to a worker thread. All the slow
//! window work (Accessibility round-trips to other apps, the resize `sleep`)
//! runs off the tap thread, so the callback returns in microseconds and macOS
//! has no reason to time the tap out in the first place.

use crate::config::{Modifiers, Remap, KEYCODE_COUNT};
use crate::hotkeys::{self, Action};
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;

// --- Minimal Core Graphics / Core Foundation FFI ---

type CFMachPortRef = *const c_void;
type CFRunLoopSourceRef = *const c_void;
type CFRunLoopRef = *const c_void;
type CFRunLoopMode = *const c_void;
type CFAllocatorRef = *const c_void;
type CGEventRef = *const c_void;
type CGEventTapProxy = *const c_void;

type TapCallback = unsafe extern "C" fn(
    proxy: CGEventTapProxy,
    etype: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

// CGEventType values (the type is repr(u32) in Core Graphics). The two
// "tap disabled" values are delivered to the callback regardless of the event
// mask we register for.
const ET_KEY_DOWN: u32 = 10;
const ET_KEY_UP: u32 = 11;
const ET_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const ET_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
const ET_NULL: u32 = 0;

// CGEventField: autorepeat marker and virtual keycode of a keyboard event.
const KEYBOARD_EVENT_AUTOREPEAT: u32 = 8;
const KEYBOARD_EVENT_KEYCODE: u32 = 9;

// CGEventFlags: device-independent modifier bits.
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_OPTION: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;
const FLAG_NUMERIC_PAD: u64 = 0x0020_0000;
const FLAG_SECONDARY_FN: u64 = 0x0080_0000;

// CGEventTapLocation::HID / Placement::HeadInsert / Options::Default.
const TAP_LOCATION_HID: u32 = 0;
const TAP_PLACEMENT_HEAD_INSERT: u32 = 0;
const TAP_OPTION_DEFAULT: u32 = 0;

// clippy::duplicated_attributes fires on the two #[link]s sharing
// `kind = "framework"`, but linking two distinct frameworks this way is correct.
#[allow(non_snake_case, non_upper_case_globals, clippy::duplicated_attributes)]
#[link(name = "CoreGraphics", kind = "framework")]
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: TapCallback,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventSetType(event: CGEventRef, etype: u32);
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventKeyboardSetUnicodeString(event: CGEventRef, length: usize, string: *const u16);

    fn CFMachPortCreateRunLoopSource(
        allocator: CFAllocatorRef,
        port: CFMachPortRef,
        order: i64,
    ) -> CFRunLoopSourceRef;
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFRunLoopMode);
    fn CFRunLoopRun();

    static kCFRunLoopCommonModes: CFRunLoopMode;
}

/// The live tap handle, so the callback can re-enable it when macOS disables it.
static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Hands matched hotkeys to the worker thread. Only the tap thread ever sends,
/// but the `Mutex` lets us keep the `Sender` in a global without an extra
/// crate for a `Sync` channel.
static ACTIONS: OnceLock<Mutex<Sender<Action>>> = OnceLock::new();

/// The remap each source key (by keycode) is currently held down with, as its
/// index + 1, or 0 for none. Lets the key-up be rewritten even if the modifier
/// was released first, so the app never sees "Left down, H up" and a stuck Left.
static REMAP_HELD: [AtomicUsize; KEYCODE_COUNT] = [const { AtomicUsize::new(0) }; KEYCODE_COUNT];

/// Flags that come with the key itself rather than a held modifier. Some apps
/// check them.
fn key_flags(keycode: usize) -> u64 {
    match keycode {
        // Arrow keys.
        0x7B..=0x7E => FLAG_NUMERIC_PAD | FLAG_SECONDARY_FN,
        // F1-F12, Home, End, Page Up, Page Down, Forward Delete.
        0x60..=0x65 | 0x67 | 0x6D | 0x6F | 0x73..=0x7A => FLAG_SECONDARY_FN,
        _ => 0,
    }
}

/// Replace the remap's source modifiers with its target ones. Anything else,
/// e.g. Caps Lock or an extra Shift, is kept. Each modifier also has
/// device-dependent left/right bits (NX_DEVICEL*KEYMASK / NX_DEVICER*KEYMASK),
/// changed along with the main one so no app still sees the source modifier.
fn remap_flags(flags: u64, remap: Remap) -> u64 {
    let (from, to) = (remap.from, remap.to);
    let mut flags = flags & !key_flags(remap.keycode) | key_flags(remap.to_keycode);
    for (from, to, mask, device_left, device_right) in [
        (from.shift, to.shift, FLAG_SHIFT, 0x02, 0x04),
        (from.ctrl, to.ctrl, FLAG_CONTROL, 0x01, 0x2000),
        (from.option, to.option, FLAG_OPTION, 0x20, 0x40),
        (from.cmd, to.cmd, FLAG_COMMAND, 0x08, 0x10),
    ] {
        if to && flags & mask == 0 {
            flags |= mask | device_left;
        } else if from && !to {
            flags &= !(mask | device_left | device_right);
        }
    }
    flags
}

/// Turn a keyboard event into the remap's target key, in place.
unsafe fn apply_remap(event: CGEventRef, remap: Remap) {
    CGEventSetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE, remap.to_keycode as i64);
    CGEventSetFlags(event, remap_flags(CGEventGetFlags(event), remap));
    // Arrow keys carry a private-use "function key" character, e.g.
    // NSLeftArrowFunctionKey. For other keys macOS works out the character from
    // the new keycode and flags, which respects the keyboard layout.
    let arrow: u16 = match remap.to_keycode {
        0x7B => 0xF702, // Left
        0x7C => 0xF703, // Right
        0x7D => 0xF701, // Down
        0x7E => 0xF700, // Up
        _ => return,
    };
    CGEventKeyboardSetUnicodeString(event, 1, &arrow);
}

/// The remap stored in a `REMAP_HELD` slot.
fn held_remap(slot: usize) -> Option<Remap> {
    hotkeys::remap(slot.checked_sub(1)?)
}

fn held_slot(keycode: i64) -> Option<&'static AtomicUsize> {
    REMAP_HELD.get(usize::try_from(keycode).ok()?)
}

/// Never blocks: a failed send (worker gone) just drops the action. The tap
/// thread must return promptly or macOS will disable the tap.
fn dispatch(action: Action) {
    if let Some(tx) = ACTIONS.get() {
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(action);
        }
    }
}

unsafe extern "C" fn tap_callback(
    _proxy: CGEventTapProxy,
    etype: u32,
    event: CGEventRef,
    _user_info: *mut c_void,
) -> CGEventRef {
    match etype {
        ET_TAP_DISABLED_BY_TIMEOUT | ET_TAP_DISABLED_BY_USER_INPUT => {
            // macOS disabled our tap. Turn it back on so the hotkeys keep
            // working without an app restart - this is the whole point of
            // running our own tap.
            let tap = TAP.load(Ordering::SeqCst);
            if !tap.is_null() {
                CGEventTapEnable(tap as CFMachPortRef, true);
            }
            crate::debug!("event tap disabled (type {:#x}); re-enabled", etype);
        }
        ET_KEY_DOWN => {
            let keycode = CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE);
            let flags = CGEventGetFlags(event);
            let modifiers = Modifiers {
                cmd: flags & FLAG_COMMAND != 0,
                ctrl: flags & FLAG_CONTROL != 0,
                option: flags & FLAG_OPTION != 0,
                shift: flags & FLAG_SHIFT != 0,
            };

            if let Some(action) = hotkeys::resolve(keycode, modifiers) {
                dispatch(action);
                // Swallow the event so the keystroke doesn't also reach the
                // focused app.
                CGEventSetType(event, ET_NULL);
            } else if let Some(held) = held_slot(keycode) {
                // Only a fresh press decides whether the key is remapped. Repeats
                // keep that choice even if the modifiers changed since, so the app
                // always sees matching key-down and key-up events.
                if CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) == 0 {
                    let index = hotkeys::resolve_remap(keycode as usize, modifiers);
                    held.store(index.map_or(0, |i| i + 1), Ordering::Relaxed);
                }
                if let Some(remap) = held_remap(held.load(Ordering::Relaxed)) {
                    apply_remap(event, remap);
                }
            }
        }
        ET_KEY_UP => {
            let keycode = CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE);
            if let Some(held) = held_slot(keycode) {
                if let Some(remap) = held_remap(held.swap(0, Ordering::Relaxed)) {
                    apply_remap(event, remap);
                }
            }
        }
        _ => {}
    }
    event
}

/// Install the event tap and run the current thread's run loop forever.
pub fn run() {
    // Worker thread: runs the (potentially slow) window operations off the tap
    // thread. An unbounded channel means the tap callback never blocks.
    let (tx, rx) = mpsc::channel::<Action>();
    thread::spawn(move || {
        for action in rx {
            // A panic in one window operation must NOT kill the worker: the tap
            // would stay healthy and keep swallowing our hotkeys while nothing
            // ever ran again - silently reproducing the very "stops working
            // until restart" bug this whole module exists to prevent. Catch it
            // and keep serving the next action.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match action {
                Action::Focus(target) => crate::display::focus_display(target),
                Action::MoveWindow(target) => crate::display::move_window_to_display(target),
            }));
            if outcome.is_err() {
                crate::debug!("window operation panicked; worker continuing");
            }
        }
    });
    let _ = ACTIONS.set(Mutex::new(tx));

    unsafe {
        let tap = CGEventTapCreate(
            TAP_LOCATION_HID,
            TAP_PLACEMENT_HEAD_INSERT,
            TAP_OPTION_DEFAULT,
            (1u64 << ET_KEY_DOWN) | (1u64 << ET_KEY_UP),
            tap_callback,
            std::ptr::null_mut(),
        );
        if tap.is_null() {
            eprintln!(
                "Could not create the event tap. Grant this app Accessibility \
                permission in System Settings > Privacy & Security > \
                Accessibility, then relaunch."
            );
            return;
        }
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            eprintln!("Could not create a run loop source for the event tap.");
            return;
        }

        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        // Publish the tap handle only once we're committed to running the loop,
        // so the callback can re-enable it. The callback can't fire before
        // CFRunLooopRun, so this ordering is safe.
        TAP.store(tap as *mut c_void, Ordering::SeqCst);
        CGEventTapEnable(tap, true);
        CFRunLoopRun();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT_CTRL: u64 = FLAG_CONTROL | 0x01;
    const RIGHT_CTRL: u64 = FLAG_CONTROL | 0x2000;
    const LEFT_CMD: u64 = FLAG_COMMAND | 0x08;
    const RIGHT_CMD: u64 = FLAG_COMMAND | 0x10;
    const LEFT_SHIFT: u64 = FLAG_SHIFT | 0x02;
    const ARROW: u64 = FLAG_NUMERIC_PAD | FLAG_SECONDARY_FN;

    #[test]
    fn remapped_flags() {
        let none = Modifiers::default();
        let ctrl = Modifiers { ctrl: true, ..none };
        let cmd = Modifiers { cmd: true, ..none };
        let cmd_shift = Modifiers { shift: true, ..cmd };
        let (c, left, home) = (0x08, 0x7B, 0x73);
        for (from, keycode, to, to_keycode, before, after) in [
            (ctrl, c, cmd, c, LEFT_CTRL, LEFT_CMD),
            (ctrl, c, cmd, c, RIGHT_CTRL, LEFT_CMD),
            (cmd, c, ctrl, c, RIGHT_CMD, LEFT_CTRL),
            // A modifier on both sides stays as it was pressed.
            (cmd, c, cmd_shift, c, RIGHT_CMD, RIGHT_CMD | LEFT_SHIFT),
            (cmd_shift, c, cmd, c, RIGHT_CMD | LEFT_SHIFT, RIGHT_CMD),
            // Flags that belong to the key follow the key.
            (
                cmd,
                c,
                none,
                left,
                LEFT_CMD | LEFT_SHIFT,
                LEFT_SHIFT | ARROW,
            ),
            (cmd, left, none, home, LEFT_CMD | ARROW, FLAG_SECONDARY_FN),
            (cmd, left, ctrl, c, LEFT_CMD | ARROW, LEFT_CTRL),
        ] {
            let remap = Remap {
                from,
                keycode,
                to,
                to_keycode,
            };
            assert_eq!(remap_flags(before, remap), after, "{remap:?}");
        }
    }
}
