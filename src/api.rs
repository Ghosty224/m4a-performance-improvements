use crate::larp;
use crate::station::{CHANNELS, RATE, Song};

#[repr(C)]
pub struct State {
    station: u32,
    song: u32,
    position_ms: u32,
    duration_ms: u32,
    source: u32,
    title: [u8; TEXT],
    artist: [u8; TEXT],
}

const VERSION: u32 = 1;
const TEXT: usize = 128;
const SOURCE_LIBRARY: u32 = 0;
const SOURCE_FED: u32 = 1;

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_version() -> u32 {
    VERSION
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_state(out: *mut State) -> i32 {
    let (Some(station), Some(out)) = (crate::station(), unsafe { out.as_mut() }) else {
        return 0;
    };
    let Some(song) = station.now_playing() else {
        return 0;
    };
    *out = State {
        station: larp::name_hash(crate::NAME),
        song: song.number,
        position_ms: to_ms(song.offset + station.live().saturating_sub(song.first)),
        duration_ms: to_ms(if song.length != 0 { song.length } else { song.frames }),
        source: if station.fed() { SOURCE_FED } else { SOURCE_LIBRARY },
        title: to_text(&song.title),
        artist: to_text(&song.artist),
    };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_read(out: *mut i16, frames: u32, cursor: *mut u64) -> u32 {
    let (Some(station), Some(cursor)) = (crate::station(), unsafe { cursor.as_mut() }) else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let samples = unsafe { std::slice::from_raw_parts_mut(out, frames as usize * CHANNELS) };
    let (next, count) = station.read(*cursor, samples);
    *cursor = next;
    count as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_skip(direction: i32) {
    if let Some(station) = crate::station().filter(|station| !station.fed()) {
        station.skip(direction);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_feed_begin() {
    if let Some(station) = crate::station() {
        station.feed_begin();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_feed_end() {
    if let Some(station) = crate::station() {
        station.feed_end();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_feed(pcm: *const i16, frames: u32) -> u32 {
    let Some(station) = crate::station().filter(|_| !pcm.is_null()) else {
        return 0;
    };
    let samples = unsafe { std::slice::from_raw_parts(pcm, frames as usize * CHANNELS) };
    if station.feed(samples) { frames } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn viceradio_feed_song(state: *const State) {
    let (Some(station), Some(state)) = (crate::station(), unsafe { state.as_ref() }) else {
        return;
    };
    station.feed_song(Song {
        number: state.song,
        title: from_text(&state.title),
        artist: from_text(&state.artist),
        offset: to_frames(state.position_ms),
        length: to_frames(state.duration_ms),
        ..Song::default()
    });
}

fn to_ms(frames: u64) -> u32 {
    u32::try_from(frames * 1000 / RATE).unwrap_or(u32::MAX)
}

fn to_frames(ms: u32) -> u64 {
    u64::from(ms) * RATE / 1000
}

fn to_text(text: &str) -> [u8; TEXT] {
    let mut end = text.len().min(TEXT - 1);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut bytes = [0; TEXT];
    bytes[..end].copy_from_slice(&text.as_bytes()[..end]);
    bytes
}

fn from_text(text: &[u8; TEXT]) -> String {
    let end = text.iter().position(|byte| *byte == 0).unwrap_or(TEXT);
    String::from_utf8_lossy(&text[..end]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_title_is_cut_between_characters_and_stays_terminated() {
        let text = to_text(&"\u{e9}".repeat(100));
        assert_eq!(from_text(&text), "\u{e9}".repeat(63));
        assert_eq!(text[TEXT - 1], 0);
    }
}
