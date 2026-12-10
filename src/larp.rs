use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::vicehook;

pub type Fill = fn(u32, usize, &mut dyn FnMut(usize, f32, f32));

pub struct Radio {
    manager: u64,
    pub station: u64,
}

type Detour = extern "system" fn(u64, u64, u64, u64) -> u64;
type TextureFind = extern "system" fn(u64) -> u64;
type PoolLoad = extern "system" fn(*const c_char) -> u8;
type DeckCall = extern "system" fn(u64) -> i32;
type AddDeck = extern "system" fn(u64, *mut Request) -> u64;
type Attach = extern "system" fn(u64, u64, u32, u32) -> u8;
type Allocate = extern "system" fn(u64, u64) -> u64;
type Build = extern "system" fn(u64, u64, u32, u8, u32);
type Manager = extern "system" fn(u32) -> u64;
type Record = extern "system" fn(u64, u32, u32) -> u64;
type SourceOf = extern "system" fn(u16) -> u64;
type SoundSlot = extern "system" fn(u8, u16) -> u64;
type Single = extern "system" fn(u64) -> u64;
type CategoryFind = extern "system" fn(u32) -> u64;
type SoundTag = extern "system" fn(*mut SoundSetup, u32);
type SoundCreate = extern "system" fn(u64, u32, u64, *mut SoundSetup);

#[repr(C, align(16))]
struct Request([u64; 40]);

#[repr(C, align(32))]
struct SoundSetup([u8; 0x400]);

const RADIO: u64 = 0x0AB5_CDF8;
const TEXT_FIND: u64 = 0x0375_80D0;
const TEXT_PROLOGUE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78];
const TEXT_SAMPLE: u32 = 0xF399_2334;
const TEXT_SLOTS: usize = 8;
const TEXT_KEEP: u64 = 0x40;
const KEEP_CODE: [u8; 4] = [0x48, 0x89, 0xc8, 0xc3];
const TEXT_ENTRIES: u64 = 0x80;
const TEXT_STRINGS: u64 = 0x100;
const TEXT_MAX: usize = 0x100;
const OUR_TEXT_ID: u32 = 1_986_622_309;
const TEXTURE_FIND: u64 = 0x04F6_6AC0;
const TEXTURE_FIND_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x80, 0x3d];
const POOL_LOAD: u64 = 0x03BD_D340;
const POOL_LOAD_PROLOGUE: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x88, 0x02, 0x00, 0x00];
const POOL_DEVICE: u64 = 0x09C3_E068;
const POOL_PATH_MAX: usize = 0xFB;
const LOGO: u64 = 0x1566_9CF8_9FA5_E33D;
const INFO: u64 = 0x8;
const INFO_COUNT: u64 = 0x10;
const INFO_ENTRY: usize = 0x18;
const INFO_LOGO: u64 = 0x8;
const LIST: u64 = 0x40;
const COUNT: u64 = 0x840;
const WHEEL: u64 = 0x964;
const CHANGED: u64 = 0x978;
const CURRENT: u64 = 0xF60;
const STATION_CONSTRUCT: u64 = 0x0198_4410;
const STATION_INIT: u64 = 0x0242_ECB0;
const HAS_NO_MUSIC: u64 = 0x651;
const SETTINGS: usize = 0x360;
const SETTINGS_AT: u64 = 0x800;
const SETTINGS_MAX: usize = 0x400;
const NAME: usize = 8;
const ORDER: usize = 0xc;
const ORDER_STEP: u32 = 1000;
const SPEECH_COUNT: usize = 0x38;
const TRACK_COUNT: usize = 0x3c;
const ITEM_COUNT: usize = 0x14;
const ITEMS: usize = 0x20;
const MARK_AT: u64 = 0x7f0;
const MARK: u64 = 0x3230_4f49_4441_5256;
const TRACK_AT: u64 = 0x900;
const VTABLE_AT: u64 = 0xa00;
const RING_AT: u64 = 0xf00;
const DATA_AT: u64 = 0x1000;
const MEMORY: usize = DATA_AT as usize + RING_SIZE as usize;

const DECK_ADD: u64 = 0x0245_E150;
const DECK_REQUEST: u64 = 0x009B_2EC0;
const DECK_VTABLE: u64 = 0x061D_A120;
const DECK_VTABLE_SIZE: usize = 0xd8;
const DECK_PREPARE: usize = 7;
const DECK_UPDATE: usize = 11;
const DECK_TITLE_ROOM: u64 = 0xb8;
const DECK_TITLES: u64 = 0xc0;
const DECK_STATION: u64 = 0x78;
const DECK_PLAY: u64 = 0x94;
const DECK_PLAYING: u32 = 2;
const DECK_BUS: u64 = 0x9c;
const DECK_VOLUME: u64 = 0x210;
const DECK_LOCK: u64 = 0x2d0;
const DECK_CATEGORY: u64 = 0x2f0;
const DECK_RECORD: u64 = 0x2f8;
const DECK_SOUND: u64 = 0x340;
const DECK_LENGTH: u64 = 0x350;
const ENDLESS: f64 = 1_000_000.0;
const REQUEST_CATEGORY: usize = 2;
const REQUEST_TRACK: usize = 3;

const MANAGER: u64 = 0x04DD_B100;
const RECORD: u64 = 0x04E7_E0F0;
const HASH_OF: u64 = 0x04E6_6270;
const SOUNDS: u32 = 1;
const RADIO_RECORDS: u32 = 2;
const CATEGORY: u32 = 0x1c;
const SONGS: u32 = 0x2BE4_2A81;
const CHUNKS: u64 = 0x58;
const CHUNK_COUNT: u64 = 0x1c;
const CHUNK_NAMES: u64 = 0x28;
const REFERENCE: u32 = 0x0018_0000;
const REFERENCE_MAX: usize = 0x8_0000;
const OUTSIDE_AUDIO: u32 = 0xE32D_8E20;
const OUTSIDE_AUDIO_KIND: u32 = 0x21;
const OUTSIDE_AUDIO_GAIN: f32 = 10.0;
const CATEGORY_FIND: u64 = 0x0520_AEF0;
const SONG_VOLUME_CATEGORY: u32 = 0x44E2_1C90;

const STATION_ID: u64 = 0x8;
const STATION_BUS: u64 = 0x61c;
const FIRST_STATION_SUBMIX: u32 = 0x5b;
const SETUP_INIT: u64 = 0x052B_3070;
const SETUP_TAG: u64 = 0x052B_3020;
const SETUP_DONE: u64 = 0x04DE_1380;
const SETUP_CONTEXT: u64 = 0x06D8_2750;
const SOUND_CREATE: u64 = 0x0149_E6E0;
const SOUND_OWNER: u64 = 0xb88;
const SOUND_OF: u64 = 0x04DA_31B0;
const SOUND_SLOT: u64 = 0x01AD_0700;
const SOUND_ATTACH: u64 = 0x01AD_06B0;
const SOUND_RECORD: u64 = 0x18;
const SOUND_BUCKET: u64 = 0x7e;
const SOUND_INDEX: u64 = 0x110;
const SOUND_SOURCE: u64 = 0x108;
const SOURCE_OF: u64 = 0x04DA_95F0;
const SOURCE_RING: u64 = 0x50;
const SOURCE_OFFSET: u64 = 0x7d;
const SOUND_CHILDREN: u64 = 0xb4;
const SOUND_SIZE: u64 = 0x260;
const VOICE_SIDE: u64 = 0x1f8;
const VOICE_KIND: u32 = 0x11;
const BUCKETS: u64 = 0x0AB7_3AA0;
const BUCKET_SIZE: u64 = 0x8ad0;
const BUCKET_SOUNDS: u64 = 0x8ab8;
const ALLOCATE: u64 = 0x04D9_C140;
const LOCK: u64 = 0x0000_4B40;
const UNLOCK: u64 = 0x04D9_DAB0;
const RING_CONSTRUCT: u64 = 0x04EE_9870;
const RING_BUILD: u64 = 0x04EE_9AE0;
const RING_CLEAR: u64 = 0x04EE_9B80;
const RING_LOCK: u64 = 0x10;
const RING_WRITE: u64 = 0x44;
const RING_HELD: u64 = 0x48;
const RING_OWNERS: u64 = 0x58;
const RING_SIZE: u32 = 96_000;
const RING_STEP: u32 = 1024;
const RATE: u32 = 48_000;
const FRAME: u32 = 4;

const KNOWN: [(u64, [u8; 8]); 22] = [
    (CATEGORY_FIND, [0x56, 0x31, 0xc0, 0x85, 0xc9, 0x74, 0x4b, 0x8b]),
    (STATION_CONSTRUCT, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec]),
    (STATION_INIT, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57]),
    (DECK_ADD, [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83]),
    (DECK_REQUEST, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce]),
    (MANAGER, [0x48, 0x63, 0xc1, 0x48, 0x8d, 0x15, 0x96, 0x32]),
    (RECORD, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x45]),
    (HASH_OF, [0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x54, 0x24]),
    (SETUP_INIT, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xc5, 0xfa]),
    (SETUP_TAG, [0x48, 0x63, 0x81, 0x6c, 0x03, 0x00, 0x00, 0x48]),
    (SETUP_DONE, [0xe9, 0x0b, 0x00, 0x00, 0x00, 0xcc, 0xcc, 0xcc]),
    (SOUND_CREATE, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec]),
    (SOUND_OF, [0x44, 0x0f, 0xb6, 0x41, 0x06, 0x44, 0x89, 0xc2]),
    (SOUND_SLOT, [0x0f, 0xb6, 0xc9, 0x0f, 0xb7, 0xc2, 0x48, 0x8b]),
    (SOUND_ATTACH, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec]),
    (SOURCE_OF, [0x66, 0x83, 0xf9, 0xff, 0x74, 0x08, 0x0f, 0xbf]),
    (ALLOCATE, [0x48, 0x89, 0xc8, 0x48, 0x89, 0xd1, 0x48, 0x89]),
    (LOCK, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]),
    (UNLOCK, [0x48, 0x8b, 0x01, 0xff, 0x49, 0x10, 0x75, 0x2a]),
    (RING_CONSTRUCT, [0x48, 0x89, 0xc8, 0x48, 0xc7, 0x01, 0x00, 0x00]),
    (RING_BUILD, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x7c]),
    (RING_CLEAR, [0x56, 0x48, 0x83, 0xec, 0x20, 0x80, 0x79, 0x51]),
];

static BASE: AtomicU64 = AtomicU64::new(0);
static FILL: AtomicUsize = AtomicUsize::new(0);
static INFLIGHT: AtomicU32 = AtomicU32::new(0);
static STREAM: AtomicU32 = AtomicU32::new(0);
static SOUND: AtomicU32 = AtomicU32::new(0);
static TEXT_TRAMPOLINE: AtomicU64 = AtomicU64::new(0);
static TEXT_PAGE: AtomicU64 = AtomicU64::new(0);
static TEXTS: [(AtomicU32, AtomicU64); 8] = [const { (AtomicU32::new(0), AtomicU64::new(0)) }; 8];

pub fn install(base: u64, fill: Fill) -> bool {
    if let Some((at, _)) = KNOWN.iter().find(|(at, code)| !matches(base + at, code)) {
        vicehook::log(&format!("the game function at {at:#x} does not match this game build: no station"));
        return false;
    }
    BASE.store(base, Ordering::SeqCst);
    FILL.store(fill as usize, Ordering::SeqCst);
    true
}

pub fn current_station() -> u64 {
    read_u64(BASE.load(Ordering::SeqCst) + RADIO).and_then(|manager| read_u64(manager + CURRENT)).unwrap_or(0)
}

pub fn uninstall() {
    let base = BASE.load(Ordering::SeqCst);
    if TEXT_TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        restore(base + TEXT_FIND, &TEXT_PROLOGUE);
    }
    for _ in 0..100 {
        if INFLIGHT.load(Ordering::SeqCst) == 0 {
            break;
        }
        unsafe { Sleep(10) };
    }
    unsafe { Sleep(50) };
}

impl Radio {
    pub fn add(name: &str, title: &str) -> Option<Radio> {
        let base = BASE.load(Ordering::SeqCst);
        let manager = read_u64(base + RADIO).filter(|m| *m != 0)?;
        let count = read_u32(manager + COUNT)?;
        let wheel = read_u32(manager + WHEEL)?;
        if !(2..=255).contains(&count) || wheel < 2 || wheel >= count {
            vicehook::log(&format!("unexpected radio list ({count} stations, {wheel} on the wheel): no station added"));
            return None;
        }
        let mut list = vec![0u64; count as usize + 1];
        if !read(manager + LIST, &mut list) {
            return None;
        }
        let current = current_station();
        let hash = name_hash(name);
        if let Some(&station) = list[..count as usize].iter().find(|s| settings_hash(**s) == Some(hash)) {
            if read_u64(station + MARK_AT) != Some(MARK) {
                vicehook::log("the station of an older ViceRadio is still there: restart the game");
                return None;
            }
            let refreshed = track_record(hash).is_some_and(|track| write(station + TRACK_AT, &track));
            vicehook::log(&format!("station {name} kept from the last load, track refreshed {refreshed}"));
            present(manager, hash, title);
            return Some(Radio { manager, station });
        }
        let candidates: Vec<(u64, Vec<u8>)> = list[1..wheel as usize].iter().copied().filter(|s| *s != current).filter_map(|s| Some((s, settings_record(read_u64(s + SETTINGS as u64)?)?))).collect();
        let Some((template, mut settings)) = candidates.into_iter().filter(|(_, settings)| u32_at(settings, SPEECH_COUNT) == 0).min_by_key(|(_, settings)| u32_at(settings, TRACK_COUNT)) else {
            vicehook::log("no plain wheel station to take the settings layout from: no station added");
            return None;
        };
        let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), MEMORY, 0x3000, 0x04) } as u64;
        if memory == 0 {
            return None;
        }
        let (station, copy) = (memory, memory + SETTINGS_AT);
        let last = list[..count as usize].iter().filter_map(|s| read_u64(s + SETTINGS as u64)).filter_map(|at| read_u32(at + ORDER as u64)).max().unwrap_or(0);
        settings[NAME..NAME + 4].copy_from_slice(&hash.to_le_bytes());
        settings[ORDER..ORDER + 4].copy_from_slice(&(last + ORDER_STEP).to_le_bytes());
        settings.truncate(TRACK_COUNT + 4);
        settings[TRACK_COUNT..].fill(0);
        let Some(track) = track_record(hash) else {
            vicehook::log("the game has no plain outside-audio sound: no station added");
            return None;
        };
        if !write(copy, &settings) || !write(memory + TRACK_AT, &track) || !write(memory + MARK_AT, &MARK.to_le_bytes()) {
            return None;
        }
        let construct: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(base + STATION_CONSTRUCT) };
        let init: extern "system" fn(u64) = unsafe { std::mem::transmute(base + STATION_INIT) };
        construct(station, copy);
        init(station);
        write(station + HAS_NO_MUSIC, &[0]);
        build_ring(memory);
        let moved = list[wheel as usize];
        let ok = write(manager + LIST + u64::from(count) * 8, &moved.to_le_bytes())
            && write(manager + COUNT, &(count + 1).to_le_bytes())
            && write(manager + LIST + u64::from(wheel) * 8, &station.to_le_bytes())
            && write(manager + WHEEL, &(wheel + 1).to_le_bytes())
            && write(manager + CHANGED, &[1]);
        present(manager, hash, title);
        vicehook::log(&format!("station {name} built at {wheel} as {station:#x}, settings layout of {template:#x}, ok {ok}"));
        Some(Radio { manager, station })
    }

    pub fn play(&self, volume: f32) {
        let base = BASE.load(Ordering::SeqCst);
        let ours = self.station + VTABLE_AT;
        let decks = items(self.station);
        if decks.iter().any(|deck| read_u64(*deck) == Some(ours)) {
            return;
        }
        let Some(deck) = decks.first().copied().or_else(|| self.add_deck()) else {
            return;
        };
        let mut table = vec![0u64; DECK_VTABLE_SIZE / 8];
        if read_u64(deck) != Some(base + DECK_VTABLE) || !read(base + DECK_VTABLE, &mut table) {
            return;
        }
        table[DECK_PREPARE] = deck_prepare as *const () as u64;
        table[DECK_UPDATE] = deck_update as *const () as u64;
        let bytes: Vec<u8> = table.iter().flat_map(|f| f.to_le_bytes()).collect();
        let ok = write(deck + DECK_VOLUME, &(volume - OUTSIDE_AUDIO_GAIN).to_le_bytes()) && write(ours, &bytes) && write(deck, &ours.to_le_bytes());
        vicehook::log(&format!("deck {deck:#x} playing our audio, ok {ok}"));
    }

    fn add_deck(&self) -> Option<u64> {
        let base = BASE.load(Ordering::SeqCst);
        let manager: Manager = unsafe { std::mem::transmute(base + MANAGER) };
        let record: Record = unsafe { std::mem::transmute(base + RECORD) };
        let prepare: Single = unsafe { std::mem::transmute(base + DECK_REQUEST) };
        let add: AddDeck = unsafe { std::mem::transmute(base + DECK_ADD) };
        let allocate: Allocate = unsafe { std::mem::transmute(base + ALLOCATE) };
        let category = record(manager(RADIO_RECORDS), SONGS, CATEGORY);
        let mut request = Request([0; 40]);
        prepare(&raw mut request as u64);
        request.0[REQUEST_CATEGORY] = category;
        request.0[REQUEST_TRACK] = self.station + TRACK_AT;
        let deck = Some(add(self.station, &mut request)).filter(|deck| *deck != 0)?;
        write(deck + DECK_LENGTH, &ENDLESS.to_le_bytes());
        let titles = allocate(8, 8);
        if titles != 0 && read_u64(deck + DECK_TITLES) == Some(0) {
            write(titles, &[0u32.to_le_bytes(), OUR_TEXT_ID.to_le_bytes()].concat());
            write(deck + DECK_TITLES, &titles.to_le_bytes());
            write(deck + DECK_TITLE_ROOM, &[1u32.to_le_bytes(), 1u32.to_le_bytes()].concat());
        }
        Some(deck)
    }

    fn release(&self) -> bool {
        let base = BASE.load(Ordering::SeqCst);
        let mut heard = false;
        for deck in items(self.station).into_iter().filter(|deck| read_u64(*deck) == Some(self.station + VTABLE_AT)) {
            write(deck, &(base + DECK_VTABLE).to_le_bytes());
            heard |= sound_of(deck) != 0;
        }
        heard
    }

    pub fn show_logo(&self, pool: &Path) -> bool {
        let Some(entry) = settings_hash(self.station).and_then(|hash| info_entry(self.manager, hash)) else {
            return false;
        };
        if !load_texture(LOGO, pool) {
            return false;
        }
        if read_u64(entry + INFO_LOGO) == Some(LOGO) {
            return true;
        }
        write(entry + INFO_LOGO, &LOGO.to_le_bytes()) && write(self.manager + CHANGED, &[1])
    }

    pub fn remove(&self) {
        let base = BASE.load(Ordering::SeqCst);
        if read_u64(base + RADIO) != Some(self.manager) {
            return;
        }
        if self.release() || current_station() == self.station {
            vicehook::log("station playing at unload: kept for the next load");
            return;
        }
        let (Some(count), Some(wheel)) = (read_u32(self.manager + COUNT), read_u32(self.manager + WHEEL)) else {
            return;
        };
        let mut list = vec![0u64; count.min(255) as usize];
        if !read(self.manager + LIST, &mut list) {
            return;
        }
        let Some(at) = list.iter().position(|s| *s == self.station) else {
            return;
        };
        list.remove(at);
        list.push(0);
        let bytes: Vec<u8> = list.iter().flat_map(|s| s.to_le_bytes()).collect();
        withdraw_info(self.manager, settings_hash(self.station).unwrap_or(0));
        let ok = write(self.manager + LIST, &bytes)
            && write(self.manager + COUNT, &(count - 1).to_le_bytes())
            && write(self.manager + WHEEL, &(if (at as u32) < wheel { wheel - 1 } else { wheel }).to_le_bytes())
            && write(self.manager + CHANGED, &[1]);
        vicehook::log(&format!("station removed ok {ok}"));
    }
}

fn present(manager: u64, hash: u32, title: &str) {
    let text = show_text(name_hash(&format!("{OUR_TEXT_ID}N")), title);
    let info = add_info(manager, hash);
    vicehook::log(&format!("station info {info}, name {title:?} {text}"));
}

fn add_info(manager: u64, hash: u32) -> bool {
    let (Some(table), Some(count)) = (read_u64(manager + INFO), read_u32(manager + INFO_COUNT).map(|c| c & 0xffff)) else {
        return false;
    };
    let mut entries = vec![0u8; count as usize * INFO_ENTRY];
    if table == 0 || !read(table, &mut entries) {
        return false;
    }
    let label = name_hash(&format!("{OUR_TEXT_ID}N"));
    if let Some(entry) = info_entry(manager, hash) {
        return write(entry + 4, &label.to_le_bytes());
    }
    let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), entries.len() + INFO_ENTRY, 0x3000, 0x04) } as u64;
    if memory == 0 {
        return false;
    }
    let mut ours = [0u8; INFO_ENTRY];
    ours[0..4].copy_from_slice(&hash.to_le_bytes());
    ours[4..8].copy_from_slice(&label.to_le_bytes());
    entries.extend_from_slice(&ours);
    let size = (count + 1) as u16;
    write(memory, &entries) && write(manager + INFO, &memory.to_le_bytes()) && write(manager + INFO_COUNT, &[size.to_le_bytes(), size.to_le_bytes()].concat())
}

fn info_entry(manager: u64, hash: u32) -> Option<u64> {
    let table = read_u64(manager + INFO).filter(|t| *t != 0)?;
    let count = read_u32(manager + INFO_COUNT)? & 0xffff;
    (0..u64::from(count)).map(|at| table + at * INFO_ENTRY as u64).find(|entry| read_u32(*entry) == Some(hash))
}

fn load_texture(key: u64, pool: &Path) -> bool {
    let base = BASE.load(Ordering::SeqCst);
    if !matches(base + TEXTURE_FIND, &TEXTURE_FIND_PROLOGUE) || !matches(base + POOL_LOAD, &POOL_LOAD_PROLOGUE) {
        return false;
    }
    let find: TextureFind = unsafe { std::mem::transmute(base + TEXTURE_FIND) };
    if find(key) != 0 {
        return true;
    }
    let path = pool.to_str().filter(|p| p.len() < POOL_PATH_MAX && pool.is_file()).and_then(|p| CString::new(p).ok());
    let (Some(path), Some(1..)) = (path, read_u64(base + POOL_DEVICE)) else {
        return false;
    };
    let load: PoolLoad = unsafe { std::mem::transmute(base + POOL_LOAD) };
    let loaded = load(path.as_ptr());
    let found = find(key) != 0;
    vicehook::log(&format!("texture pool {} loaded {}, logo found {found}", pool.display(), loaded != 0));
    found
}

fn withdraw_info(manager: u64, hash: u32) {
    let (Some(table), Some(count)) = (read_u64(manager + INFO), read_u32(manager + INFO_COUNT).map(|c| c & 0xffff)) else {
        return;
    };
    if count == 0 || read_u32(table + u64::from(count - 1) * INFO_ENTRY as u64) != Some(hash) {
        return;
    }
    write(manager + INFO_COUNT, &((count - 1) as u16).to_le_bytes());
}

fn show_text(hash: u32, text: &str) -> bool {
    let Some(page) = text_page() else {
        return false;
    };
    let Some(slot) = TEXTS.iter().position(|(h, _)| h.load(Ordering::SeqCst) == hash).or_else(|| TEXTS.iter().position(|(h, _)| h.load(Ordering::SeqCst) == 0)) else {
        return false;
    };
    let entry = page + TEXT_ENTRIES + slot as u64 * 0x10;
    let string = page + TEXT_STRINGS + slot as u64 * TEXT_MAX as u64;
    let mut bytes: Vec<u8> = text.bytes().take(TEXT_MAX - 1).collect();
    bytes.push(0);
    if !write(string, &bytes) || !write(entry, &[page.to_le_bytes(), string.to_le_bytes()].concat()) {
        return false;
    }
    TEXTS[slot].1.store(entry, Ordering::SeqCst);
    TEXTS[slot].0.store(hash, Ordering::SeqCst);
    if TEXT_TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        return true;
    }
    let base = BASE.load(Ordering::SeqCst);
    if !inline(base + TEXT_FIND, &TEXT_PROLOGUE, text_detour as *const () as u64, &TEXT_TRAMPOLINE) {
        vicehook::log("the text lookup does not match this game build: no station name");
        return false;
    }
    true
}

fn text_page() -> Option<u64> {
    let page = TEXT_PAGE.load(Ordering::SeqCst);
    if page != 0 {
        return Some(page);
    }
    let base = BASE.load(Ordering::SeqCst);
    let find: Detour = unsafe { std::mem::transmute(base + TEXT_FIND) };
    let mut handle: [u32; 2] = [0, 0xffff_ffff];
    let sample = find(handle.as_mut_ptr() as u64, u64::from(TEXT_SAMPLE), 1, 0);
    let mut table = [0u64; TEXT_SLOTS];
    if sample == 0 || !read(read_u64(sample)?, &mut table) {
        vicehook::log("no sample text entry: no station name");
        return None;
    }
    let page = unsafe { VirtualAlloc(std::ptr::null_mut(), 0x1000, 0x3000, 0x40) } as u64;
    if page == 0 {
        return None;
    }
    table[0] = page + TEXT_KEEP;
    let vtable: Vec<u8> = table.iter().flat_map(|f| f.to_le_bytes()).collect();
    if !write(page, &vtable) || !write(page + TEXT_KEEP, &KEEP_CODE) {
        return None;
    }
    TEXT_PAGE.store(page, Ordering::SeqCst);
    Some(page)
}

fn settings_hash(station: u64) -> Option<u32> {
    read_u32(read_u64(station + SETTINGS as u64)? + NAME as u64)
}

fn settings_record(at: u64) -> Option<Vec<u8>> {
    let mut data = vec![0u8; SETTINGS_MAX];
    if at == 0 || !read(at, &mut data) {
        return None;
    }
    let length = (12..SETTINGS_MAX - 5).find(|k| data[*k] == 0x10 && data[k + 2] == 0xa0 && data[k + 3] == 0xaa && data[k + 4] == 0xaa).unwrap_or(SETTINGS_MAX);
    data.truncate(length);
    Some(data)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes)
}

fn track_record(hash: u32) -> Option<Vec<u8>> {
    let base = BASE.load(Ordering::SeqCst);
    let manager: Manager = unsafe { std::mem::transmute(base + MANAGER) };
    let hash_of: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(base + HASH_OF) };
    let chunk = read_u64(manager(SOUNDS) + CHUNKS)?;
    let count = (read_u32(chunk + CHUNK_COUNT)? as usize).min(REFERENCE_MAX);
    let mut names = vec![0u64; count];
    if !read(read_u64(chunk + CHUNK_NAMES)?, &mut names) {
        return None;
    }
    let sound = REFERENCE | names.iter().position(|name| *name as u32 == OUTSIDE_AUDIO)? as u32;
    if hash_of(sound) != OUTSIDE_AUDIO {
        return None;
    }
    let mut record = vec![0x0f, 0xaa, 0xaa, 0xaa, 0xaa, 0, 0, 0];
    record.extend([hash, sound, u32::MAX].iter().flat_map(|v| v.to_le_bytes()));
    Some(record)
}

fn build_ring(memory: u64) {
    let base = BASE.load(Ordering::SeqCst);
    let construct: Single = unsafe { std::mem::transmute(base + RING_CONSTRUCT) };
    let build: Build = unsafe { std::mem::transmute(base + RING_BUILD) };
    let ring = memory + RING_AT;
    construct(ring);
    write(ring + RING_OWNERS, &1u32.to_le_bytes());
    build(ring, memory + DATA_AT, RING_SIZE, 1, 1);
}

extern "system" fn deck_prepare(deck: u64) -> i32 {
    deck_call(deck, DECK_PREPARE)
}

extern "system" fn deck_update(deck: u64) -> i32 {
    deck_call(deck, DECK_UPDATE)
}

fn deck_call(deck: u64, slot: usize) -> i32 {
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    let base = BASE.load(Ordering::Relaxed);
    let original = read_u64(base + DECK_VTABLE + slot as u64 * 8).unwrap_or(0);
    let mut result = 0;
    if original != 0 {
        let call: DeckCall = unsafe { std::mem::transmute(original) };
        create_sound(deck);
        stream(deck);
        result = call(deck);
        stream(deck);
    }
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    result
}

fn create_sound(deck: u64) {
    let base = BASE.load(Ordering::Relaxed);
    let station = read_u64(deck + DECK_STATION).and_then(read_u64).unwrap_or(0);
    let bus = read_u32(station + STATION_BUS).unwrap_or(u32::MAX);
    if station == 0 || bus == u32::MAX || read_u32(deck + DECK_PLAY) == Some(DECK_PLAYING) || sound_of(deck) != 0 {
        return;
    }
    let owner = read_u64(base + RADIO).unwrap_or(0);
    let record = read_u64(deck + DECK_RECORD).and_then(|record| read_u32(record + 0xc));
    let category = read_u64(deck + DECK_CATEGORY).and_then(|category| read_u32(category + 8));
    let (Some(record), Some(category), Some(id), Some(context)) = (record, category, read_u32(station + STATION_ID), read_u32(base + SETUP_CONTEXT)) else {
        return;
    };
    if owner == 0 {
        return;
    }
    let lock: Single = unsafe { std::mem::transmute(base + LOCK) };
    let unlock: Single = unsafe { std::mem::transmute(base + UNLOCK) };
    let find: CategoryFind = unsafe { std::mem::transmute(base + CATEGORY_FIND) };
    let init: Single = unsafe { std::mem::transmute(base + SETUP_INIT) };
    let tag: SoundTag = unsafe { std::mem::transmute(base + SETUP_TAG) };
    let create: SoundCreate = unsafe { std::mem::transmute(base + SOUND_CREATE) };
    let done: Single = unsafe { std::mem::transmute(base + SETUP_DONE) };
    let mut setup = SoundSetup([0; 0x400]);
    let at = &raw mut setup;
    lock(deck + DECK_LOCK);
    init(at as u64);
    setup.0[0x14c..0x150].copy_from_slice(&(-100f32).to_le_bytes());
    setup.0[0x2e0..0x2e8].copy_from_slice(&find(SONG_VOLUME_CATEGORY).to_le_bytes());
    setup.0[0x308..0x30c].copy_from_slice(&2u32.to_le_bytes());
    setup.0[0x384..0x386].copy_from_slice(&(id as u16).to_le_bytes());
    setup.0[0x391] = context as u8;
    setup.0[0x394] = (bus + FIRST_STATION_SUBMIX) as u8;
    setup.0[0x395] = u8::MAX;
    setup.0[0x396] |= 0x20;
    let at = &raw mut setup;
    tag(at, category);
    create(owner + SOUND_OWNER, record, deck + DECK_SOUND, at);
    done(at as u64 + 0x37a);
    if sound_of(deck) != 0 {
        write(deck + DECK_BUS, &bus.to_le_bytes());
    }
    unlock(deck + DECK_LOCK);
}

fn stream(deck: u64) {
    let base = BASE.load(Ordering::Relaxed);
    let sound = sound_of(deck);
    let Some(memory) = read_u64(deck).map(|table| table - VTABLE_AT).filter(|memory| sound != 0 && read_u64(memory + MARK_AT) == Some(MARK)) else {
        return;
    };
    let kind = read_u64(sound + SOUND_RECORD).and_then(read_u32).unwrap_or(0) & 0xff;
    let (Some(bucket), Some(index)) = (read_u32(sound + SOUND_BUCKET).map(|b| b as u8), read_u32(sound + SOUND_INDEX).map(|i| i as u16)) else {
        return;
    };
    if kind != OUTSIDE_AUDIO_KIND || index == u16::MAX {
        return;
    }
    let ring = memory + RING_AT;
    let slot: SoundSlot = unsafe { std::mem::transmute(base + SOUND_SLOT) };
    match read_u64(slot(bucket, index)) {
        Some(0) => {
            let clear: Single = unsafe { std::mem::transmute(base + RING_CLEAR) };
            let attach: Attach = unsafe { std::mem::transmute(base + SOUND_ATTACH) };
            STREAM.fetch_add(1, Ordering::Relaxed);
            clear(ring);
            let sides = set_sides(sound, bucket);
            let attached = attach(sound, ring, 2, RATE);
            feed(ring);
            vicehook::log(&format!("sound {} attached {}, sides set {sides}", SOUND.fetch_add(1, Ordering::Relaxed) + 1, attached != 0));
        }
        Some(current) if current == ring => {
            set_sides(sound, bucket);
            fill_whole_blocks(sound, ring);
            feed(ring);
        }
        _ => {}
    }
}

fn fill_whole_blocks(sound: u64, ring: u64) {
    let find: SourceOf = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + SOURCE_OF) };
    let source = read_u32(sound + SOUND_SOURCE).map_or(0, |id| find(id as u16));
    if source == 0 || read_u64(source + SOURCE_RING) != Some(ring) {
        return;
    }
    if read_u32(source + SOURCE_OFFSET).is_some_and(|offset| offset as u8 != 0) {
        write(source + SOURCE_OFFSET, &[0]);
    }
}

fn set_sides(sound: u64, bucket: u8) -> bool {
    let buckets = read_u64(BASE.load(Ordering::Relaxed) + BUCKETS).unwrap_or(0);
    let Some(sounds) = read_u64(buckets + u64::from(bucket) * BUCKET_SIZE + BUCKET_SOUNDS) else {
        return false;
    };
    (0..2u64).all(|side| {
        let Some(child) = read_u32(sound + SOUND_CHILDREN + side * 2).map(|index| index as u16).filter(|index| *index != u16::MAX) else {
            return false;
        };
        let voice = sounds + u64::from(child) * SOUND_SIZE;
        let kind = read_u64(voice + SOUND_RECORD).and_then(read_u32).unwrap_or(0) & 0xff;
        if kind != VOICE_KIND {
            return false;
        }
        write(voice + VOICE_SIDE, &[1u8 << side]);
        true
    })
}

fn feed(ring: u64) {
    let base = BASE.load(Ordering::Relaxed);
    let (Some(held), Some(at), Some(data)) = (read_u32(ring + RING_HELD), read_u32(ring + RING_WRITE), read_u64(ring)) else {
        return;
    };
    let room = RING_SIZE.saturating_sub(held) / FRAME * FRAME;
    if room < RING_STEP || at >= RING_SIZE {
        return;
    }
    let mut samples = vec![0i16; room as usize / 2];
    let fill: Fill = unsafe { std::mem::transmute(FILL.load(Ordering::Relaxed)) };
    fill(STREAM.load(Ordering::Relaxed), room as usize / FRAME as usize, &mut |frame, left, right| {
        samples[frame * 2] = to_i16(left);
        samples[frame * 2 + 1] = to_i16(right);
    });
    let buffer = unsafe { std::slice::from_raw_parts_mut(data as *mut i16, RING_SIZE as usize / 2) };
    let next = wrap_in(buffer, at as usize / 2, &samples) as u32 * 2;
    let lock: Single = unsafe { std::mem::transmute(base + LOCK) };
    let unlock: Single = unsafe { std::mem::transmute(base + UNLOCK) };
    lock(ring + RING_LOCK);
    let held = read_u32(ring + RING_HELD).unwrap_or(0) + room;
    write(ring + RING_WRITE, &[next.to_le_bytes(), held.to_le_bytes()].concat());
    unlock(ring + RING_LOCK);
}

fn sound_of(deck: u64) -> u64 {
    let find: Single = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + SOUND_OF) };
    find(deck + DECK_SOUND)
}

fn wrap_in(buffer: &mut [i16], at: usize, samples: &[i16]) -> usize {
    let first = samples.len().min(buffer.len() - at);
    buffer[at..at + first].copy_from_slice(&samples[..first]);
    buffer[..samples.len() - first].copy_from_slice(&samples[first..]);
    (at + samples.len()) % buffer.len()
}

pub fn to_i16(value: f32) -> i16 {
    (value.clamp(-1.0, 1.0) * 32767.0) as i16
}

pub fn show_song(title: &str, artist: &str) -> bool {
    [("S", title), ("A", artist)].iter().all(|(suffix, text)| {
        let label = format!("{OUR_TEXT_ID}{suffix}");
        show_text(name_hash(&label), text) && show_text(exact_hash(&label), text)
    })
}

extern "system" fn text_detour(handle: u64, hash: u64, flag: u64, extra: u64) -> u64 {
    let hash = hash as u32;
    let ours = TEXTS.iter().position(|(h, _)| hash != 0 && h.load(Ordering::Relaxed) == hash);
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    let trampoline: Detour = unsafe { std::mem::transmute(TEXT_TRAMPOLINE.load(Ordering::Relaxed) as usize) };
    let r = match ours {
        Some(at) => {
            trampoline(handle, u64::from(TEXT_SAMPLE), 1, extra);
            TEXTS[at].1.load(Ordering::Relaxed)
        }
        None => trampoline(handle, u64::from(hash), flag, extra),
    };
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    r
}

fn items(station: u64) -> Vec<u64> {
    let count = read_u32(station + ITEM_COUNT as u64).unwrap_or(0).min(64) as usize;
    let mut list = vec![0u64; count];
    if station == 0 || !read(station + ITEMS as u64, &mut list) {
        return Vec::new();
    }
    list
}

fn inline(at: u64, prologue: &[u8], detour: u64, slot: &AtomicU64) -> bool {
    if !matches(at, prologue) {
        return false;
    }
    let trampoline = unsafe { VirtualAlloc(std::ptr::null_mut(), 64, 0x3000, 0x40) } as u64;
    if trampoline == 0 {
        return false;
    }
    let mut code = prologue.to_vec();
    code.extend_from_slice(&jump(at + prologue.len() as u64));
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), trampoline as *mut u8, code.len()) };
    let mut patch = jump(detour).to_vec();
    patch.resize(prologue.len(), 0x90);
    slot.store(trampoline, Ordering::SeqCst);
    if !patch_code(at, &patch) {
        slot.store(0, Ordering::SeqCst);
        return false;
    }
    true
}

fn matches(at: u64, code: &[u8]) -> bool {
    let mut found = vec![0u8; code.len()];
    read(at, &mut found) && found == code
}

fn restore(at: u64, prologue: &[u8]) {
    patch_code(at, prologue);
}

fn jump(to: u64) -> [u8; 14] {
    let mut code = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&to.to_le_bytes());
    code
}

fn patch_code(at: u64, bytes: &[u8]) -> bool {
    let mut old = 0u32;
    unsafe {
        if VirtualProtect(at as *mut c_void, bytes.len(), 0x40, &mut old) == 0 {
            return false;
        }
        (at as *mut u16).write_volatile(0xFEEB);
        std::ptr::copy_nonoverlapping(bytes[2..].as_ptr(), (at + 2) as *mut u8, bytes.len() - 2);
        (at as *mut u16).write_volatile(u16::from_le_bytes([bytes[0], bytes[1]]));
        VirtualProtect(at as *mut c_void, bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, bytes.len());
    }
    true
}

fn write(at: u64, bytes: &[u8]) -> bool {
    let mut done = 0usize;
    unsafe { WriteProcessMemory(GetCurrentProcess(), at as *mut c_void, bytes.as_ptr().cast(), bytes.len(), &mut done) != 0 && done == bytes.len() }
}

fn read<T: Copy>(at: u64, out: &mut [T]) -> bool {
    let size = std::mem::size_of_val(out);
    let mut done = 0usize;
    unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, out.as_mut_ptr().cast(), size, &mut done) != 0 && done == size }
}

fn read_u64(at: u64) -> Option<u64> {
    let mut v = [0u64; 1];
    read(at, &mut v).then_some(v[0])
}

fn read_u32(at: u64) -> Option<u32> {
    let mut v = [0u32; 1];
    read(at, &mut v).then_some(v[0])
}

pub fn name_hash(text: &str) -> u32 {
    exact_hash(&text.to_ascii_lowercase())
}

fn exact_hash(text: &str) -> u32 {
    let mut hash = 0u32;
    for byte in text.bytes() {
        hash = hash.wrapping_add(u32::from(byte));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualProtect(at: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn ReadProcessMemory(process: *mut c_void, at: *const c_void, out: *mut c_void, size: usize, done: *mut usize) -> i32;
    fn WriteProcessMemory(process: *mut c_void, at: *mut c_void, data: *const c_void, size: usize, done: *mut usize) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn FlushInstructionCache(process: *mut c_void, at: *const c_void, size: usize) -> i32;
    fn Sleep(ms: u32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joaat_matches_the_game_hash() {
        assert_eq!(name_hash("adder"), 0xB779A091);
    }

    #[test]
    fn audio_wraps_at_the_end_of_the_ring() {
        let mut ring = [0i16; 8];
        assert_eq!(wrap_in(&mut ring, 6, &[1, 2, 3, 4]), 2);
        assert_eq!(ring, [3, 4, 0, 0, 0, 0, 1, 2]);
        assert_eq!(wrap_in(&mut ring, 2, &[5; 6]), 0);
        assert_eq!(ring, [3, 4, 5, 5, 5, 5, 5, 5]);
    }
}
