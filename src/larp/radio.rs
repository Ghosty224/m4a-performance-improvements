use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::hash::name_hash;
use super::memory::{allocate, game, image, read, read_all, write, write_all};
use super::{Signature, info, sound, text};
use crate::vicehook;

pub struct Radio {
    manager: u64,
    station: u64,
    hash: u32,
}

type Settings = [u32; 16];
type Construct = extern "system" fn(u64, u64) -> u64;
type Init = extern "system" fn(u64);
type RequestInit = extern "system" fn(*mut DeckRequest) -> u64;
type DeckAdd = extern "system" fn(u64, *mut DeckRequest) -> u64;
type Allocate = extern "system" fn(u64, u64) -> u64;
type Records = extern "system" fn(u32) -> u64;
type RecordFind = extern "system" fn(u64, u32, u32) -> u64;
type RecordHash = extern "system" fn(u32) -> u32;

#[repr(C, align(16))]
struct DeckRequest([u64; 40]);

pub const CHANGED: u64 = 0x978;

const MANAGER: u64 = 0x0AB5_CDF8;
const LIST: u64 = 0x40;
const COUNT: u64 = 0x840;
const WHEEL: u64 = 0x964;
const CURRENT: u64 = 0xF60;
const STATIONS_MAX: u32 = 255;

const STATION_CONSTRUCT: u64 = 0x0198_4410;
const STATION_INIT: u64 = 0x0242_ECB0;
const STATION_DECK_COUNT: u64 = 0x14;
const STATION_DECKS: u64 = 0x20;
const STATION_SETTINGS: u64 = 0x360;
const STATION_HAS_NO_MUSIC: u64 = 0x651;
const DECKS_MAX: usize = 64;

const SETTINGS_NAME: usize = 2;
const SETTINGS_ORDER: usize = 3;
const SETTINGS_SPEECH: usize = 14;
const SETTINGS_TRACKS: usize = 15;
const ORDER_STEP: u32 = 1000;

const BLOCK_SETTINGS: u64 = 0x800;
const BLOCK_MARK: u64 = 0x7f0;
const BLOCK_TRACK: u64 = 0x900;
const MARK: u64 = 0x3230_4f49_4441_5256;

const DECK_ADD: u64 = 0x0245_E150;
const DECK_REQUEST_INIT: u64 = 0x009B_2EC0;
const DECK_TITLE_COUNT: u64 = 0xb8;
const DECK_TITLES: u64 = 0xc0;
const TITLE_ID: u64 = 0x4;
const DECK_LENGTH: u64 = 0x350;
const ENDLESS: f64 = 1_000_000.0;
const REQUEST_CATEGORY: usize = 2;
const REQUEST_TRACK: usize = 3;

const ALLOCATE: u64 = 0x04D9_C140;
const RECORDS: u64 = 0x04DD_B100;
const RECORD_FIND: u64 = 0x04E7_E0F0;
const RECORD_HASH: u64 = 0x04E6_6270;
const SOUND_RECORDS: u32 = 1;
const RADIO_RECORDS: u32 = 2;
const CATEGORY_RECORD: u32 = 0x1c;
const SONG_CATEGORY: u32 = 0x2BE4_2A81;
const CHUNKS: u64 = 0x58;
const CHUNK_COUNT: u64 = 0x1c;
const CHUNK_NAMES: u64 = 0x28;
const CHUNK_NAMES_MAX: usize = 0x8_0000;
const SOUND_REFERENCE: u32 = 0x0018_0000;
const TRACK_HEADER: [u8; 8] = [0x0f, 0xaa, 0xaa, 0xaa, 0xaa, 0, 0, 0];

pub const KNOWN: [Signature; 8] = [
    (STATION_CONSTRUCT, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec]),
    (STATION_INIT, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57]),
    (DECK_ADD, [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83]),
    (DECK_REQUEST_INIT, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce]),
    (ALLOCATE, [0x48, 0x89, 0xc8, 0x48, 0x89, 0xd1, 0x48, 0x89]),
    (RECORDS, [0x48, 0x63, 0xc1, 0x48, 0x8d, 0x15, 0x96, 0x32]),
    (RECORD_FIND, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x45]),
    (RECORD_HASH, [0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x54, 0x24]),
];

static WARNED: AtomicBool = AtomicBool::new(false);

impl Radio {
    pub fn add(name: &str, title: &str) -> Option<Radio> {
        let manager = manager()?;
        let (stations, wheel) = stations(manager)?;
        let hash = name_hash(name);
        let station = match stations.iter().copied().find(|station| hash_of(*station) == Some(hash)) {
            Some(station) => keep(station, hash)?,
            None => insert(manager, &stations, wheel, hash)?,
        };
        let labelled = text::show_name(title);
        let listed = info::add(manager, hash);
        vicehook::log(&format!("station named {title:?} {labelled}, listed {listed}"));
        Some(Radio { manager, station, hash })
    }

    pub fn tuned(&self) -> bool {
        read(self.manager + CURRENT) == Some(self.station)
    }

    pub fn play(&self, volume: f32) {
        let decks = decks(self.station);
        if decks.iter().any(|deck| sound::is_ours(*deck, self.station)) {
            return;
        }
        let Some(deck) = decks.first().copied().or_else(|| add_deck(self.station)) else {
            return;
        };
        if !sound::take_over(deck, self.station, volume) && !WARNED.swap(true, Ordering::Relaxed) {
            vicehook::log(&format!("cannot play on deck {deck:#x}"));
        }
    }

    pub fn show_song(&self, title: &str, artist: &str) -> bool {
        let Some(titles) = decks(self.station).first().and_then(|deck| read::<u64>(deck + DECK_TITLES)).filter(|titles| *titles != 0) else {
            return false;
        };
        let Some(shown) = read(titles + TITLE_ID) else {
            return false;
        };
        let id = text::next_song_id(shown);
        text::show_song(id, title, artist) && write(titles + TITLE_ID, id)
    }

    pub fn show_logo(&self, pool: &Path) -> bool {
        info::show_logo(self.manager, self.hash, pool)
    }

    pub fn remove(&self) {
        if manager() != Some(self.manager) {
            return;
        }
        let heard = decks(self.station).into_iter().fold(false, |heard, deck| sound::give_back(deck, self.station) | heard);
        if heard || self.tuned() {
            vicehook::log("station playing at unload: kept for the next load");
            return;
        }
        let Some((mut stations, wheel)) = stations(self.manager) else {
            return;
        };
        let Some(at) = stations.iter().position(|station| *station == self.station) else {
            return;
        };
        stations.remove(at);
        let count = stations.len() as u32;
        stations.push(0);
        info::remove(self.manager, self.hash);
        let removed = write_all(self.manager + LIST, &stations)
            && write(self.manager + COUNT, count)
            && write(self.manager + WHEEL, if (at as u32) < wheel { wheel - 1 } else { wheel })
            && write(self.manager + CHANGED, 1u8);
        vicehook::log(&format!("station removed {removed}"));
    }
}

fn keep(station: u64, hash: u32) -> Option<u64> {
    if read(station + BLOCK_MARK) != Some(MARK) {
        vicehook::log("the station of an older ViceRadio is still there: restart the game");
        return None;
    }
    let refreshed = track_record(hash).is_some_and(|track| write_all(station + BLOCK_TRACK, &track));
    vicehook::log(&format!("station kept from the last load, track refreshed {refreshed}"));
    Some(station)
}

fn insert(manager: u64, stations: &[u64], wheel: u32, hash: u32) -> Option<u64> {
    let station = build(stations, wheel, hash)?;
    let count = stations.len() as u32;
    let inserted = write(manager + LIST + u64::from(count) * 8, stations[wheel as usize])
        && write(manager + COUNT, count + 1)
        && write(manager + LIST + u64::from(wheel) * 8, station)
        && write(manager + WHEEL, wheel + 1)
        && write(manager + CHANGED, 1u8);
    vicehook::log(&format!("station added at {wheel} as {station:#x} {inserted}"));
    Some(station)
}

fn build(stations: &[u64], wheel: u32, hash: u32) -> Option<u64> {
    let Some(mut settings) = plain_settings(&stations[1..wheel as usize]) else {
        vicehook::log("no plain wheel station to take the settings layout from: no station added");
        return None;
    };
    let Some(track) = track_record(hash) else {
        vicehook::log("the game has no sound for outside audio: no station added");
        return None;
    };
    let last = stations.iter().filter_map(|station| settings_of(*station)).map(|settings| settings[SETTINGS_ORDER]).max().unwrap_or(0);
    settings[SETTINGS_NAME] = hash;
    settings[SETTINGS_ORDER] = last + ORDER_STEP;
    settings[SETTINGS_TRACKS] = 0;
    let station = allocate(sound::BLOCK)?;
    if !write(station + BLOCK_SETTINGS, settings) || !write_all(station + BLOCK_TRACK, &track) || !write(station + BLOCK_MARK, MARK) {
        return None;
    }
    let construct: Construct = game(STATION_CONSTRUCT);
    let init: Init = game(STATION_INIT);
    construct(station, station + BLOCK_SETTINGS);
    init(station);
    write(station + STATION_HAS_NO_MUSIC, 0u8);
    sound::build_ring(station);
    Some(station)
}

fn add_deck(station: u64) -> Option<u64> {
    let records: Records = game(RECORDS);
    let find: RecordFind = game(RECORD_FIND);
    let init: RequestInit = game(DECK_REQUEST_INIT);
    let add: DeckAdd = game(DECK_ADD);
    let allocate: Allocate = game(ALLOCATE);
    let mut request = DeckRequest([0; 40]);
    init(&mut request);
    request.0[REQUEST_CATEGORY] = find(records(RADIO_RECORDS), SONG_CATEGORY, CATEGORY_RECORD);
    request.0[REQUEST_TRACK] = station + BLOCK_TRACK;
    let deck = Some(add(station, &mut request)).filter(|deck| *deck != 0)?;
    write(deck + DECK_LENGTH, ENDLESS);
    let titles = allocate(8, 8);
    if titles != 0 && read(deck + DECK_TITLES) == Some(0u64) {
        write_all(titles, &[0, text::SONG_IDS[0]]);
        write(deck + DECK_TITLES, titles);
        write_all(deck + DECK_TITLE_COUNT, &[1u32, 1]);
    }
    Some(deck)
}

fn track_record(hash: u32) -> Option<Vec<u8>> {
    let records: Records = game(RECORDS);
    let hash_of: RecordHash = game(RECORD_HASH);
    let chunk: u64 = read(records(SOUND_RECORDS) + CHUNKS)?;
    let count = (read::<u32>(chunk + CHUNK_COUNT)? as usize).min(CHUNK_NAMES_MAX);
    let names = read_all::<u64>(read(chunk + CHUNK_NAMES)?, count)?;
    let sound = SOUND_REFERENCE | names.iter().position(|name| *name as u32 == sound::OUTSIDE_AUDIO)? as u32;
    if hash_of(sound) != sound::OUTSIDE_AUDIO {
        return None;
    }
    let fields = [hash, sound, u32::MAX];
    Some(TRACK_HEADER.into_iter().chain(fields.into_iter().flat_map(u32::to_le_bytes)).collect())
}

fn plain_settings(stations: &[u64]) -> Option<Settings> {
    let current = manager().and_then(|manager| read::<u64>(manager + CURRENT));
    stations
        .iter()
        .filter(|station| Some(**station) != current)
        .filter_map(|station| settings_of(*station))
        .filter(|settings| settings[SETTINGS_SPEECH] == 0)
        .min_by_key(|settings| settings[SETTINGS_TRACKS])
}

fn stations(manager: u64) -> Option<(Vec<u64>, u32)> {
    let count: u32 = read(manager + COUNT)?;
    let wheel: u32 = read(manager + WHEEL)?;
    if !(2..=STATIONS_MAX).contains(&count) || wheel < 2 || wheel >= count {
        vicehook::log(&format!("unexpected radio list: {count} stations, {wheel} on the wheel"));
        return None;
    }
    Some((read_all(manager + LIST, count as usize)?, wheel))
}

fn decks(station: u64) -> Vec<u64> {
    let count = read::<u32>(station + STATION_DECK_COUNT).unwrap_or(0) as usize;
    read_all(station + STATION_DECKS, count.min(DECKS_MAX)).unwrap_or_default()
}

fn hash_of(station: u64) -> Option<u32> {
    settings_of(station).map(|settings| settings[SETTINGS_NAME])
}

fn settings_of(station: u64) -> Option<Settings> {
    read(read::<u64>(station + STATION_SETTINGS)?)
}

fn manager() -> Option<u64> {
    read(image(MANAGER)).filter(|manager| *manager != 0)
}
