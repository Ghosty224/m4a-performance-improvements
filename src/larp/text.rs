use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::hash::name_hash;
use super::memory::{allocate_code, function, game, hook, image, patch_code, read, read_all, write_all};
use crate::vicehook;

type Find = extern "system" fn(u64, u64, u64, u64) -> u64;

struct Slot {
    hash: AtomicU32,
    entry: AtomicU64,
}

const FIRST_ID: u32 = 1_986_622_000;
const FIND: u64 = 0x0375_80D0;
const FIND_PROLOGUE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78];
const SAMPLE: u32 = 0xF399_2334;
const NO_HANDLE: [u32; 2] = [0, 0xffff_ffff];
const VTABLE_SLOTS: usize = 8;
const KEEP_AT: u64 = 0x40;
const KEEP_CODE: [u8; 4] = [0x48, 0x89, 0xc8, 0xc3];
const ENTRIES_AT: u64 = 0x1000;
const ENTRY: u64 = 0x10;
const STRINGS_AT: u64 = ENTRIES_AT + SLOTS_MAX as u64 * ENTRY;
const STRING: usize = 0x100;
const SLOTS_MAX: usize = 4096;
const SIZE: usize = STRINGS_AT as usize + SLOTS_MAX * STRING;

static TRAMPOLINE: AtomicU64 = AtomicU64::new(0);
static TEXTS: AtomicU64 = AtomicU64::new(0);
static SLOTS: [Slot; SLOTS_MAX] = [const { Slot { hash: AtomicU32::new(0), entry: AtomicU64::new(0) } }; SLOTS_MAX];

pub fn show_song(id: u32, title: &str, artist: &str) -> bool {
    show(name_hash(&format!("{id}S")), title) && show(name_hash(&format!("{id}A")), artist)
}

pub fn next_song_id(station: u32, shown: u32) -> u32 {
    let id = FIRST_ID + 2 * station;
    if shown == id { id + 1 } else { id }
}

pub fn show_name(station: u32, name: &str) -> bool {
    show(name_label(station), name)
}

pub fn name_label(station: u32) -> u32 {
    name_hash(&format!("{}N", FIRST_ID + 2 * station))
}

pub fn do_nothing() -> Option<u64> {
    texts().map(|texts| texts + KEEP_AT)
}

pub fn unhook() {
    if TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        patch_code(image(FIND), &FIND_PROLOGUE);
    }
}

fn show(hash: u32, text: &str) -> bool {
    let Some(texts) = texts() else {
        return false;
    };
    let Some((at, _)) = probe(hash) else {
        return false;
    };
    let entry = texts + ENTRIES_AT + at as u64 * ENTRY;
    let string = texts + STRINGS_AT + (at * STRING) as u64;
    let mut bytes = text.as_bytes()[..text.floor_char_boundary(STRING - 1)].to_vec();
    bytes.push(0);
    if !write_all(string, &bytes) || !write_all(entry, &[texts, string]) {
        return false;
    }
    SLOTS[at].entry.store(entry, Ordering::SeqCst);
    SLOTS[at].hash.store(hash, Ordering::SeqCst);
    if TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        return true;
    }
    if !hook(image(FIND), &FIND_PROLOGUE, find as *const () as u64, &TRAMPOLINE) {
        vicehook::log("the text lookup does not match this game build: no station name");
        return false;
    }
    true
}

extern "system" fn find(handle: u64, hash: u64, flag: u64, extra: u64) -> u64 {
    super::called_by_game(|| {
        let original: Find = function(TRAMPOLINE.load(Ordering::Relaxed));
        let Some((at, true)) = probe(hash as u32) else {
            return original(handle, u64::from(hash as u32), flag, extra);
        };
        original(handle, u64::from(SAMPLE), 1, extra);
        SLOTS[at].entry.load(Ordering::Relaxed)
    })
}

fn probe(hash: u32) -> Option<(usize, bool)> {
    (0..SLOTS_MAX).map(|step| (hash as usize + step) % SLOTS_MAX).find_map(|at| match SLOTS[at].hash.load(Ordering::Acquire) {
        0 => Some((at, false)),
        known => (known == hash).then_some((at, true)),
    })
}

fn texts() -> Option<u64> {
    let texts = TEXTS.load(Ordering::SeqCst);
    if texts != 0 {
        return Some(texts);
    }
    let find: Find = game(FIND);
    let mut handle = NO_HANDLE;
    let sample = find(handle.as_mut_ptr() as u64, u64::from(SAMPLE), 1, 0);
    let Some(mut vtable) = read::<u64>(sample).and_then(|table| read_all::<u64>(table, VTABLE_SLOTS)) else {
        vicehook::log("no sample text entry: no station name");
        return None;
    };
    let texts = allocate_code(SIZE)?;
    vtable[0] = texts + KEEP_AT;
    if !write_all(texts, &vtable) || !write_all(texts + KEEP_AT, &KEEP_CODE) {
        return None;
    }
    TEXTS.store(texts, Ordering::SeqCst);
    Some(texts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_songs_in_a_row_never_share_a_label_nor_do_two_stations() {
        for station in 0..300 {
            let first = next_song_id(station, 0);
            let second = next_song_id(station, first);
            assert_ne!(first, second);
            assert_eq!(next_song_id(station, second), first);
            assert!(second < next_song_id(station + 1, 0));
        }
    }
}
