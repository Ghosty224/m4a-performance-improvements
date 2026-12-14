use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::Thread;
use std::time::Duration;

use crate::library::Decoder;
use crate::station::{CHANNELS, Station};
use crate::timetable::{RATE, Slot, now};
use crate::{stations, vicehook};

struct Open {
    song: usize,
    first: u64,
    at: u64,
    decoder: Decoder,
    gain: f32,
}

const BUSY: Duration = Duration::from_millis(10);
const IDLE: Duration = Duration::from_millis(500);
const MISSING: u64 = 2 * RATE;
const REACH: u64 = 5 * RATE;

static THREAD: OnceLock<Thread> = OnceLock::new();

pub fn run(stop: &AtomicBool) {
    THREAD.get_or_init(std::thread::current);
    let mut open = HashMap::new();
    while !stop.load(Ordering::SeqCst) {
        let wanted: Vec<_> = stations::all().into_iter().filter(|station| station.mine && station.wanted()).collect();
        open.retain(|hash, _| wanted.iter().any(|station| station.hash == *hash));
        let worked = wanted.iter().filter(|station| decode(station, &mut open)).count();
        if worked == 0 {
            std::thread::park_timeout(if wanted.is_empty() { IDLE } else { BUSY });
        }
    }
}

pub fn wake() {
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

fn decode(station: &Station, open: &mut HashMap<u32, Open>) -> bool {
    let live = now();
    let Some((at, slot)) = station.state().next_to_decode(live) else {
        return false;
    };
    let samples = next_samples(station, open, at, slot);
    let mut state = station.state();
    if state.next_to_decode(live) != Some((at, slot)) {
        return true;
    }
    let Some(mut samples) = samples else {
        open.remove(&station.hash);
        if slot.end - at > MISSING {
            vicehook::log(&format!("\"{}\" ended early: playing the next song", state.songs[slot.song].path.display()));
            state.pass_over(at);
            return true;
        }
        state.audio.silence_until(slot.end);
        return true;
    };
    samples.truncate((slot.end - at) as usize * CHANNELS);
    state.audio.push(&samples, now());
    true
}

fn next_samples(station: &Station, open: &mut HashMap<u32, Open>, at: u64, slot: Slot) -> Option<Vec<i16>> {
    let follows = |open: &Open| (open.song, open.first) == (slot.song, slot.first) && open.at <= at && at - open.at < REACH;
    if !open.get(&station.hash).is_some_and(follows) {
        let path = station.state().songs.get(slot.song)?.path.clone();
        let decoder = Decoder::open(&path, at - slot.first)?;
        let gain = crate::loudness::gain(&path);
        open.insert(station.hash, Open { song: slot.song, first: slot.first, at, decoder, gain });
    }
    let open = open.get_mut(&station.hash)?;
    loop {
        let mut samples = open.decoder.next()?;
        let from = open.at;
        open.at += (samples.len() / CHANNELS) as u64;
        if open.at > at {
            samples.drain(..(at - from) as usize * CHANNELS);
            crate::loudness::apply(&mut samples, open.gain);
            return Some(samples);
        }
    }
}
