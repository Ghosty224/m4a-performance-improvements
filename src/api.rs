use std::ffi::{CStr, c_char};

use crate::station::CHANNELS;
use crate::{share, stations};

const VERSION: u32 = 2;

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_version() -> u32 {
    VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_changes() -> u32 {
    stations::shared_changes()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_list(out: *mut u8, size: u32) -> u32 {
    unsafe { give(&share::list(), out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_part(key: u64, out: *mut u8, size: u32) -> u32 {
    share::part(key).map_or(0, |part| unsafe { give(&part, out, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_read(station: u32, out: *mut i16, frames: u32, cursor: *mut u64) -> u32 {
    let (Some(station), Some(cursor)) = (stations::find(station).filter(|station| station.mine), unsafe { cursor.as_mut() }) else {
        return 0;
    };
    if out.is_null() || !stations::config().share {
        return 0;
    }
    station.want();
    let samples = unsafe { std::slice::from_raw_parts_mut(out, frames as usize * CHANNELS) };
    let (next, count) = station.read(*cursor, samples);
    *cursor = next;
    count as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_join(list: *const u8, size: u32, player: *const c_char) -> u32 {
    if list.is_null() || player.is_null() {
        return 0;
    }
    let (list, player) = unsafe { (std::slice::from_raw_parts(list, size as usize), CStr::from_ptr(player)) };
    share::join(list, &player.to_string_lossy()) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_missing(out: *mut u64, max: u32) -> u32 {
    unsafe { give(&share::missing(), out, max) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_add_part(key: u64, data: *const u8, size: u32) -> i32 {
    if data.is_null() {
        return 0;
    }
    i32::from(share::add_part(key, unsafe { std::slice::from_raw_parts(data, size as usize) }))
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_leave() {
    share::leave();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_wanted(out: *mut u32, max: u32) -> u32 {
    let wanted: Vec<u32> = stations::friends().iter().filter(|station| station.wanted()).map(|station| station.hash).collect();
    unsafe { give(&wanted, out, max) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_feed(station: u32, pcm: *const i16, frames: u32) -> u32 {
    let Some(station) = stations::find(station).filter(|_| !pcm.is_null()) else {
        return 0;
    };
    let samples = unsafe { std::slice::from_raw_parts(pcm, frames as usize * CHANNELS) };
    if station.feed(samples) { frames } else { 0 }
}

unsafe fn give<T: Copy>(values: &[T], out: *mut T, max: u32) -> u32 {
    if !out.is_null() && values.len() <= max as usize {
        unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len()) };
    }
    values.len() as u32
}
