use std::ffi::{CString, c_char};
use std::path::Path;

use super::memory::{allocate, game, image, matches, read, read_all, write, write_all};
use super::radio::CHANGED;
use super::text;
use crate::vicehook;

type TextureFind = extern "system" fn(u64) -> u64;
type PoolLoad = extern "system" fn(*const c_char) -> u8;

const TABLE: u64 = 0x8;
const COUNT: u64 = 0x10;
const ENTRY: usize = 0x18;
const ENTRY_LABEL: u64 = 0x4;
const ENTRY_LOGO: u64 = 0x8;
const LOGO: u64 = 0x1566_9CF8_9FA5_E33D;

const TEXTURE_FIND: u64 = 0x04F6_6AC0;
const TEXTURE_FIND_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x80, 0x3d];
const POOL_LOAD: u64 = 0x03BD_D340;
const POOL_LOAD_PROLOGUE: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x88, 0x02, 0x00, 0x00];
const POOL_DEVICE: u64 = 0x09C3_E068;
const POOL_PATH_MAX: usize = 0xFB;

pub fn add(manager: u64, station: u32) -> bool {
    if let Some(entry) = entry_of(manager, station) {
        return write(entry + ENTRY_LABEL, text::name_label());
    }
    let Some((table, count)) = table(manager) else {
        return false;
    };
    let Some(entries) = read_all::<u8>(table, count * ENTRY) else {
        return false;
    };
    let Some(ours) = allocate(entries.len() + ENTRY) else {
        return false;
    };
    let size = (count + 1) as u16;
    write_all(ours, &entries)
        && write_all(ours + entries.len() as u64, &[station, text::name_label()])
        && write(manager + TABLE, ours)
        && write_all(manager + COUNT, &[size, size])
}

pub fn remove(manager: u64, station: u32) {
    let Some((table, count)) = table(manager).filter(|(_, count)| *count > 0) else {
        return;
    };
    if read(table + ((count - 1) * ENTRY) as u64) == Some(station) {
        write(manager + COUNT, (count - 1) as u16);
    }
}

pub fn show_logo(manager: u64, station: u32, pool: &Path) -> bool {
    let Some(entry) = entry_of(manager, station) else {
        return false;
    };
    if !load_logo(pool) {
        return false;
    }
    if read(entry + ENTRY_LOGO) == Some(LOGO) {
        return true;
    }
    write(entry + ENTRY_LOGO, LOGO) && write(manager + CHANGED, 1u8)
}

fn load_logo(pool: &Path) -> bool {
    if !matches(image(TEXTURE_FIND), &TEXTURE_FIND_PROLOGUE) || !matches(image(POOL_LOAD), &POOL_LOAD_PROLOGUE) {
        return false;
    }
    let find: TextureFind = game(TEXTURE_FIND);
    if find(LOGO) != 0 {
        return true;
    }
    let path = pool.to_str().filter(|path| path.len() < POOL_PATH_MAX && pool.is_file()).and_then(|path| CString::new(path).ok());
    let (Some(path), Some(1u64..)) = (path, read(image(POOL_DEVICE))) else {
        return false;
    };
    let load: PoolLoad = game(POOL_LOAD);
    let loaded = load(path.as_ptr()) != 0;
    let found = find(LOGO) != 0;
    vicehook::log(&format!("logo {} loaded {loaded}, found {found}", pool.display()));
    found
}

fn entry_of(manager: u64, station: u32) -> Option<u64> {
    let (table, count) = table(manager)?;
    (0..count).map(|at| table + (at * ENTRY) as u64).find(|entry| read(*entry) == Some(station))
}

fn table(manager: u64) -> Option<(u64, usize)> {
    let table = read(manager + TABLE).filter(|table| *table != 0u64)?;
    Some((table, usize::from(read::<u16>(manager + COUNT)?)))
}
