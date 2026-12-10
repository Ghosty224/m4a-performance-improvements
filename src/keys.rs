use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Keyboard {
    pressed: Vec<u32>,
    down: Vec<u32>,
    held: Option<(u32, Instant)>,
}

pub const BACKSPACE: u32 = 0x08;
pub const ENTER: u32 = 0x0D;
pub const SHIFT: u32 = 0x10;
pub const CONTROL: u32 = 0x11;
pub const ALT: u32 = 0x12;
pub const ESCAPE: u32 = 0x1B;
pub const PAGE_UP: u32 = 0x21;
pub const PAGE_DOWN: u32 = 0x22;
pub const HOME: u32 = 0x24;
pub const LEFT: u32 = 0x25;
pub const UP: u32 = 0x26;
pub const RIGHT: u32 = 0x27;
pub const DOWN: u32 = 0x28;

const CAPS_LOCK: u32 = 0x14;
const NAMES: [(&str, u32); 19] = [
    ("PageUp", PAGE_UP),
    ("PageDown", PAGE_DOWN),
    ("Home", HOME),
    ("End", 0x23),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Pause", 0x13),
    ("F1", 0x70),
    ("F2", 0x71),
    ("F3", 0x72),
    ("F4", 0x73),
    ("F5", 0x74),
    ("F6", 0x75),
    ("F7", 0x76),
    ("F8", 0x77),
    ("F9", 0x78),
    ("F10", 0x79),
    ("F11", 0x7A),
    ("F12", 0x7B),
];
const PAD: [(u32, u32); 6] = [(0xCB, UP), (0xCC, DOWN), (0xCD, LEFT), (0xCE, RIGHT), (0xC3, ENTER), (0xC4, ESCAPE)];
const SIDES: [(u32, u32); 6] = [(0xA0, SHIFT), (0xA1, SHIFT), (0xA2, CONTROL), (0xA3, CONTROL), (0xA4, ALT), (0xA5, ALT)];
const TYPED: [(u32, u32); 6] = [(0x20, 0x20), (0x30, 0x5A), (0x60, 0x6F), (0xBA, 0xC0), (0xDB, 0xDF), (0xE2, 0xE2)];
const REPEATED: [u32; 5] = [UP, DOWN, LEFT, RIGHT, BACKSPACE];
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(60);
const EVENTS_MAX: usize = 64;
const NO_STATE_CHANGE: u32 = 4;

static EVENTS: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());

pub extern "C" fn on_key(key: u32, _repeats: u16, _scan: u8, _extended: i32, _alt: i32, was_down: i32, up_now: i32) {
    if up_now == 0 && was_down != 0 {
        return;
    }
    let mut events = EVENTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if events.len() < EVENTS_MAX {
        events.push((key, up_now == 0));
    }
}

impl Keyboard {
    pub fn update(&mut self) {
        let events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        if !game_in_front() {
            *self = Keyboard::default();
            return;
        }
        self.apply(&events, Instant::now());
    }

    pub fn any_down(&self) -> bool {
        !self.down.is_empty()
    }

    pub fn pressed(&self) -> &[u32] {
        &self.pressed
    }

    pub fn typed(&self) -> String {
        if [CONTROL, ALT].iter().filter(|key| self.down.contains(key)).count() == 1 {
            return String::new();
        }
        let state = self.state();
        let layout = unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut())) };
        let typed = self.pressed.iter().filter(|key| TYPED.iter().any(|(from, to)| (from..=to).contains(key)));
        let letters = |key: &u32| {
            let mut letters = [0u16; 4];
            let count = unsafe { ToUnicodeEx(*key, MapVirtualKeyW(*key, 0), state.as_ptr(), letters.as_mut_ptr(), letters.len() as i32, NO_STATE_CHANGE, layout) };
            String::from_utf16_lossy(&letters[..count.clamp(0, 4) as usize])
        };
        typed.map(letters).collect()
    }

    fn apply(&mut self, events: &[(u32, bool)], now: Instant) {
        self.pressed.clear();
        for (key, down) in events {
            let key = plain(*key);
            self.down.retain(|held| *held != key);
            if !down {
                self.held = self.held.filter(|(held, _)| *held != key);
                continue;
            }
            self.down.push(key);
            self.pressed.push(key);
            self.held = REPEATED.contains(&key).then_some((key, now + REPEAT_AFTER));
        }
        if let Some((key, at)) = self.held
            && now >= at
        {
            self.pressed.push(key);
            self.held = Some((key, now + REPEAT_EVERY));
        }
    }

    fn state(&self) -> [u8; 256] {
        let mut state = [0; 256];
        for key in [SHIFT, CONTROL, ALT] {
            state[key as usize] = if self.down.contains(&key) { 0x80 } else { 0 };
        }
        state[CAPS_LOCK as usize] = (unsafe { GetKeyState(CAPS_LOCK as i32) } & 1) as u8;
        state
    }
}

pub fn code(name: &str) -> Option<u32> {
    let name = name.replace([' ', '_', '-'], "");
    NAMES.iter().find(|(known, _)| known.eq_ignore_ascii_case(&name)).map(|(_, code)| *code)
}

pub fn name(code: u32) -> Option<&'static str> {
    NAMES.iter().find(|(_, known)| *known == code).map(|(name, _)| *name)
}

fn game_in_front() -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}

fn plain(key: u32) -> u32 {
    PAD.iter().chain(&SIDES).find(|(other, _)| *other == key).map_or(key, |(_, key)| *key)
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetKeyState(key: i32) -> i16;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, process: *mut u32) -> u32;
    fn GetKeyboardLayout(thread: u32) -> *mut c_void;
    fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    fn ToUnicodeEx(key: u32, scan: u32, state: *const u8, out: *mut u16, size: i32, flags: u32, layout: *mut c_void) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_arrow_repeats_after_a_moment_and_the_pad_moves_too() {
        let start = Instant::now();
        let mut keyboard = Keyboard::default();
        keyboard.apply(&[(0xCC, true)], start);
        assert_eq!(keyboard.pressed(), [DOWN]);
        keyboard.apply(&[], start + REPEAT_EVERY);
        assert!(keyboard.pressed().is_empty());
        keyboard.apply(&[], start + REPEAT_AFTER);
        assert_eq!(keyboard.pressed(), [DOWN]);
        keyboard.apply(&[(0xCC, false)], start + 2 * REPEAT_AFTER);
        assert!(keyboard.pressed().is_empty());
    }

    #[test]
    fn key_names_are_read_back() {
        for (name, key) in NAMES {
            assert_eq!((code(name), self::name(key)), (Some(key), Some(name)));
        }
        assert_eq!(code("page down"), Some(PAGE_DOWN));
    }
}
