use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::config;
use crate::library::Song;
use crate::station::Station;
use crate::stations::{self, Job};
use crate::timetable::{Clock, now};
use crate::{folder, logo};

#[derive(Debug, Clone, PartialEq)]
struct Shared {
    hash: u32,
    name: String,
    logo: u64,
    songs: u64,
    seed: u64,
    clock: Clock,
}

#[derive(Default)]
struct Friend {
    player: String,
    stations: Vec<Shared>,
    songs: HashMap<u64, Vec<Song>>,
}

struct Reader<'a>(&'a [u8]);

const MAGIC: u32 = 0x3252_4956;
const PART_MAX: usize = 8 * 1024 * 1024;
const UNPACKED_MAX: u64 = 64 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG";

static FRIEND: Mutex<Option<Friend>> = Mutex::new(None);

pub fn list() -> Vec<u8> {
    let mine = if stations::config().share { stations::mine() } else { Vec::new() };
    let shared: Vec<Shared> = mine.iter().filter_map(|station| describe(station)).collect();
    write_list(now(), &shared)
}

pub fn part(key: u64) -> Option<Vec<u8>> {
    if !stations::config().share {
        return None;
    }
    for station in stations::mine() {
        let state = station.state();
        if state.advert_plan.is_some() { continue; }
        if state.logo == Some(key) {
            return std::fs::read(logo::image_file(&folder::logos(), key)).ok();
        }
        if logo::hash(&state.pack) == key {
            return Some(state.pack.to_vec());
        }
    }
    None
}

pub fn join(list: &[u8], player: &str) -> usize {
    let Some(shared) = read_list(list, now()) else {
        return 0;
    };
    let mut friend = friend();
    let friend = friend.get_or_insert_default();
    friend.player = config::clean_name(player);
    friend.stations = shared;
    friend.show();
    friend.stations.len()
}

pub fn missing() -> Vec<u64> {
    let friend = friend();
    let Some(friend) = friend.as_ref() else {
        return Vec::new();
    };
    let logos = friend.stations.iter().map(|station| station.logo).filter(|key| !logo::image_file(&folder::logos(), *key).is_file());
    let songs = friend.stations.iter().map(|station| station.songs).filter(|key| !friend.songs.contains_key(key));
    let mut missing: Vec<u64> = songs.chain(logos).collect();
    missing.sort_unstable();
    missing.dedup();
    missing
}

pub fn add_part(key: u64, data: &[u8]) -> bool {
    let mut friend = friend();
    let Some(friend) = friend.as_mut().filter(|_| data.len() <= PART_MAX) else {
        return false;
    };
    if data.starts_with(PNG) {
        if !friend.stations.iter().any(|station| station.logo == key) || !logo::keep_shared(key, data, &folder::logos()) {
            return false;
        }
        stations::ask(Job::Logo(key));
        friend.show();
        return true;
    }
    if !friend.stations.iter().any(|station| station.songs == key) || logo::hash(data) != key {
        return false;
    }
    let Some(songs) = unpack(data) else {
        return false;
    };
    friend.songs.insert(key, songs);
    friend.show();
    true
}

pub fn leave() {
    *friend() = None;
    stations::set_friends(Vec::new());
}

pub fn pack(songs: &[Song]) -> Vec<u8> {
    let mut bytes = (songs.len() as u32).to_le_bytes().to_vec();
    for song in songs {
        bytes.extend((song.length as u32).to_le_bytes());
        write_text(&mut bytes, &song.title);
        write_text(&mut bytes, &song.artist);
    }
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = packed.write_all(&bytes);
    packed.finish().unwrap_or_default()
}

impl Friend {
    fn show(&mut self) {
        self.songs.retain(|key, _| self.stations.iter().any(|station| station.songs == *key));
        let known = stations::friends();
        let mine: Vec<String> = stations::mine().iter().map(|station| station.name()).collect();
        let taken: Vec<u32> = stations::mine().iter().map(|station| station.hash).collect();
        let shown = self.stations.iter().filter(|shared| !taken.contains(&shared.hash)).map(|shared| {
            let name = if mine.iter().any(|name| config::same(name, &shared.name)) { format!("{} ({})", shared.name, self.player) } else { shared.name.clone() };
            let station = known.iter().find(|station| station.hash == shared.hash).cloned();
            let station = station.unwrap_or_else(|| Arc::new(Station::new(shared.hash, false, &name)));
            let mut state = station.state();
            state.name = name;
            state.logo = Some(shared.logo).filter(|key| logo::image_file(&folder::logos(), *key).is_file());
            let songs = self.songs.get(&shared.songs).filter(|songs| **songs != *state.songs || state.seed != shared.seed);
            match songs {
                Some(songs) => state.set_songs(songs.clone(), shared.seed, shared.clock),
                None => state.set_clock(shared.clock),
            }
            drop(state);
            station
        });
        stations::set_friends(shown.collect());
    }
}

fn friend() -> MutexGuard<'static, Option<Friend>> {
    FRIEND.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn describe(station: &Station) -> Option<Shared> {
    let state = station.state();
    // Old co-op peers cannot interpret the commercial-break timetable.
    if state.songs.is_empty() || state.advert_plan.is_some() {
        return None;
    }
    Some(Shared { hash: station.hash, name: state.name.clone(), logo: state.logo?, songs: logo::hash(&state.pack), seed: state.seed, clock: state.clock() })
}

fn write_list(now: u64, stations: &[Shared]) -> Vec<u8> {
    let mut bytes = MAGIC.to_le_bytes().to_vec();
    bytes.extend(now.to_le_bytes());
    bytes.extend((stations.len() as u32).to_le_bytes());
    for station in stations {
        bytes.extend(station.hash.to_le_bytes());
        for value in [station.logo, station.songs, station.seed, station.clock.ahead as u64, station.clock.before as u64, station.clock.since] {
            bytes.extend(value.to_le_bytes());
        }
        write_text(&mut bytes, &station.name);
    }
    bytes
}

fn read_list(bytes: &[u8], now: u64) -> Option<Vec<Shared>> {
    let mut reader = Reader(bytes);
    if reader.u32()? != MAGIC {
        return None;
    }
    let behind = now.wrapping_sub(reader.u64()?) as i64;
    let count = reader.u32()? as usize;
    if count > stations::MAX {
        return None;
    }
    let station = |_| {
        let hash = reader.u32()?;
        let [logo, songs, seed, ahead, before, since] = [reader.u64()?, reader.u64()?, reader.u64()?, reader.u64()?, reader.u64()?, reader.u64()?];
        let clock = Clock { ahead: (ahead as i64).checked_sub(behind)?, before: (before as i64).checked_sub(behind)?, since: since.checked_add_signed(behind)? };
        let name = Some(config::clean_name(&reader.text()?)).filter(|name| !name.is_empty())?;
        Some(Shared { hash, name, logo, songs, seed, clock })
    };
    (0..count).map(station).collect()
}

fn unpack(data: &[u8]) -> Option<Vec<Song>> {
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(data).take(UNPACKED_MAX).read_to_end(&mut bytes).ok()?;
    let mut reader = Reader(&bytes);
    let count = reader.u32()?;
    (0..count).map(|_| Some(Song { length: u64::from(reader.u32()?), title: reader.text()?, artist: reader.text()?, ..Song::default() })).collect()
}

fn write_text(bytes: &mut Vec<u8>, text: &str) {
    let text = &text[..text.floor_char_boundary(usize::from(u8::MAX))];
    bytes.push(text.len() as u8);
    bytes.extend(text.as_bytes());
}

impl Reader<'_> {
    fn u32(&mut self) -> Option<u32> {
        let (value, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*value))
    }

    fn u64(&mut self) -> Option<u64> {
        let (value, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u64::from_le_bytes(*value))
    }

    fn text(&mut self) -> Option<String> {
        let (length, rest) = self.0.split_first()?;
        let (text, rest) = rest.split_at_checked(usize::from(*length))?;
        self.0 = rest;
        Some(String::from_utf8_lossy(text).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timetable::{RATE, Timetable};

    fn songs() -> Vec<Song> {
        (1..20).map(|i| Song { title: format!("Song {i}"), artist: "\u{e9}".repeat(i * 9), length: i as u64 * 7 * RATE, ..Song::default() }).collect()
    }

    #[test]
    fn a_friend_hears_the_same_moment_even_with_another_clock() {
        let host_now = 1_800_000_000 * RATE;
        let guest_now = host_now - 90 * RATE;
        let lengths: Vec<u64> = songs().iter().map(|song| song.length).collect();
        let mut host = Timetable::new(lengths.clone(), 5, Clock::default());
        host.skip(host_now - RATE, 1);
        let shared = Shared { hash: 1, name: "My Radio".into(), logo: 2, songs: 3, seed: 5, clock: host.clock };
        let received = read_list(&write_list(host_now, std::slice::from_ref(&shared)), guest_now).unwrap();
        let mut guest = Timetable::new(lengths, received[0].seed, received[0].clock);
        for later in [0, 10, 500, 5000] {
            let (host, guest) = (host.at(host_now + later * RATE).unwrap(), guest.at(guest_now + later * RATE).unwrap());
            assert_eq!((host.song, host_now - host.first.min(host_now)), (guest.song, guest_now - guest.first.min(guest_now)));
        }
        assert_eq!((received[0].name.as_str(), received[0].songs), ("My Radio", 3));
    }

    #[test]
    fn songs_arrive_as_they_were_sent() {
        let received = unpack(&pack(&songs())).unwrap();
        assert_eq!(received.len(), 19);
        assert_eq!(received[0], songs()[0]);
        assert!(received[18].artist.len() <= 255);
    }

    #[test]
    fn broken_data_is_refused() {
        let list = write_list(0, &[Shared { hash: 1, name: "A".into(), logo: 2, songs: 3, seed: 5, clock: Clock::default() }]);
        for end in 0..list.len() {
            assert_eq!(read_list(&list[..end], 0), None);
        }
        assert!(unpack(b"nonsense").is_none());
        assert!(unpack(&pack(&songs())[..20]).is_none());
    }
}
