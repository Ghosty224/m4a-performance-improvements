use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::vicehook;

pub type Fill = fn(u32, usize, &mut dyn FnMut(usize, f32, f32));

pub struct Radio {
    manager: u64,
    pub station: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Track {
    read: Read,
    length: Option<u64>,
    seen: u32,
}

#[derive(Default)]
struct Reads {
    map: HashMap<u64, (Read, u64)>,
    count: u64,
}

type Read = (u64, u64, u64);
type ApuEnqueue = extern "system" fn(*mut c_void, *mut u8, *mut u32) -> i32;
type QueueEnqueue = extern "system" fn(u64, u64) -> u64;
type Detour = extern "system" fn(u64, u64, u64, u64) -> u64;
type TextureFind = extern "system" fn(u64) -> u64;
type PoolLoad = extern "system" fn(*const c_char) -> u8;
type StorageHelper = extern "system" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

const RADIO: u64 = 0x0AB5_CDF8;
const IAT_APU_ENQUEUE: u64 = 0x0679_4158;
const APU_CONNECT_INPUT: u64 = 0x09AE_9890;
const STORAGE_HELPER: u64 = 0x028C_9960;
const STORAGE_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00];
const VOICE_UPDATE: u64 = 0x04E6_4710;
const VOICE_PROLOGUE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x58];


const TEXT_FIND: u64 = 0x0375_80D0;
const TEXT_PROLOGUE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78];
const TEXT_SAMPLE: u32 = 0xF399_2334;
const TEXT_SLOTS: usize = 8;
const TEXT_KEEP: u64 = 0x40;
const KEEP_CODE: [u8; 4] = [0x48, 0x89, 0xc8, 0xc3];
const TEXT_ENTRIES: u64 = 0x80;
const TEXT_STRINGS: u64 = 0x100;
const TEXT_MAX: usize = 0x100;
const CURRENT_ITEM: u64 = 0x0510_3000;
const TRACK_TEXT_ID: u64 = 0x0246_2C30;
const TRACK_TEXT_PROLOGUE: [u8; 17] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8b, 0x01, 0x48, 0x89, 0xce, 0xff, 0x90, 0x88, 0x00, 0x00, 0x00];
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
const SETTINGS: usize = 0x360;
const SETTINGS_AT: u64 = 0x800;
const HANDOVER: u64 = 0xF00;
const HANDOVER_MAX: u64 = 0x20000;
const SETTINGS_MAX: usize = 0x400;
const NAME: usize = 8;
const ORDER: usize = 0xc;
const ORDER_STEP: u32 = 1000;
const SPEECH_COUNT: usize = 0x38;
const TRACK_COUNT: usize = 0x3c;
const ITEM_COUNT: usize = 0x14;
const ITEMS: usize = 0x20;
const ITEM_PLAYER: u64 = 0x318;
const PLAYER_SLOT: u64 = 0x48;
const SLOT_ENTRY: u64 = 0x8;
const ENTRY_HEADER: u64 = 0x30;

const VOICE_APU_STREAM: usize = 0x5b58;
const VOICE_CURRENT: usize = 0xf4;
const VOICE_BLOCKS: usize = 0x10;
const BLOCK_DESCRIPTOR: usize = 0x60;
const DESCRIPTOR_CURSOR: usize = 0x10;

const QUEUE_ENQUEUE_SLOT: u64 = 0x18;
const REQUEST_DEST: usize = 1;
const REQUEST_SIZE: usize = 3;
const REQUEST_FILE: usize = 4;
const REQUEST_OFFSET: usize = 5;
const MIN_HEADER: u64 = 0x6000;
const MIN_READ: u32 = 0x1000;
const BLOCK_SIZE: u64 = 0x80000;
const TRACK_SPAN: u64 = 0x4000_0000;
const READS_KEPT: usize = 0x4000;
const TRACK_HEADER: usize = 0x400;
const TRACK_MAGIC: &[u8] = b"ADAT";
const TRACK_INDEXED: u16 = 0x1;
const TRACK_TAGGED: u16 = 0x20;
const TRACK_DATA: u64 = 0x55;

const ACTIVATE: u32 = 1;
const PROCESS: u32 = 3;
const ACTIVATE_CHANNELS: usize = 24;
const PROCESS_OUTPUT_LENGTH: usize = 0x34;
const PROCESS_OUTPUT: usize = 0x38;
const CONNECT_FRAMES: u64 = 0x10;
const CONNECT_OPTIONS: u64 = 0x14;
const DEINTERLEAVED_OUTPUT: u32 = 4;
const STREAMS: usize = 256;
const MAX_OUTPUT: usize = 0x8000;
const SENTINEL: u32 = 0x7FC0_DEAD;
const FRESH_FOR: u32 = 300;
const STARTS_KEPT_FOR: u32 = 5000;

static BASE: AtomicU64 = AtomicU64::new(0);
static FILL: AtomicUsize = AtomicUsize::new(0);
static INFLIGHT: AtomicU32 = AtomicU32::new(0);
static TICK: AtomicU32 = AtomicU32::new(1);
static EPOCH: OnceLock<Instant> = OnceLock::new();
static APU_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static STORAGE_TRAMPOLINE: AtomicU64 = AtomicU64::new(0);
static VOICE_TRAMPOLINE: AtomicU64 = AtomicU64::new(0);
static WRAPPER: AtomicU64 = AtomicU64::new(0);
static QUEUE_SLOT: AtomicU64 = AtomicU64::new(0);
static QUEUE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static CHUNK: AtomicU32 = AtomicU32::new(960);
static OPTIONS: AtomicU32 = AtomicU32::new(0);
static TAGS: [AtomicU32; STREAMS] = [const { AtomicU32::new(0) }; STREAMS];
static CHANNELS: [AtomicU32; STREAMS] = [const { AtomicU32::new(2) }; STREAMS];
static UNKNOWN: AtomicU64 = AtomicU64::new(0);
static FIRST: OnceLock<()> = OnceLock::new();
static READS: Mutex<Option<Reads>> = Mutex::new(None);
static RANGES: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
static STARTS: Mutex<Vec<(u64, Track)>> = Mutex::new(Vec::new());
static TEXT_TRAMPOLINE: AtomicU64 = AtomicU64::new(0);
static TEXT_PAGE: AtomicU64 = AtomicU64::new(0);
static TRACK_TRAMPOLINE: AtomicU64 = AtomicU64::new(0);
static OUR_ITEMS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static TEXTS: [(AtomicU32, AtomicU64); 8] = [const { (AtomicU32::new(0), AtomicU64::new(0)) }; 8];

pub fn install(base: u64, fill: Fill) -> bool {
    BASE.store(base, Ordering::SeqCst);
    FILL.store(fill as usize, Ordering::SeqCst);
    let frames = read_u32(base + APU_CONNECT_INPUT + CONNECT_FRAMES).unwrap_or(0);
    let options = read_u32(base + APU_CONNECT_INPUT + CONNECT_OPTIONS).unwrap_or(0);
    if frames != 0 {
        CHUNK.store(frames, Ordering::SeqCst);
    }
    OPTIONS.store(options, Ordering::SeqCst);
    vicehook::log(&format!("audio connection: {frames} frames per output, options {options:#x}"));
    let Some(apu) = read_u64(base + IAT_APU_ENQUEUE).filter(|a| *a != 0) else {
        vicehook::log("the audio decoder import is missing: nothing hooked");
        return false;
    };
    if !inline(base + STORAGE_HELPER, &STORAGE_PROLOGUE, storage_detour as *const () as u64, &STORAGE_TRAMPOLINE) {
        vicehook::log("the storage helper does not match this game build: nothing hooked");
        return false;
    }
    if !inline(base + VOICE_UPDATE, &VOICE_PROLOGUE, voice_detour as *const () as u64, &VOICE_TRAMPOLINE) {
        vicehook::log("the voice update does not match this game build: nothing hooked");
        uninstall();
        return false;
    }
    if !inline(base + TRACK_TEXT_ID, &TRACK_TEXT_PROLOGUE, track_text_detour as *const () as u64, &TRACK_TRAMPOLINE) {
        vicehook::log("the track text lookup does not match this game build: no song titles");
    }
    APU_ORIGINAL.store(apu, Ordering::SeqCst);
    if !put(base + IAT_APU_ENQUEUE, apu_detour as *const () as u64) {
        APU_ORIGINAL.store(0, Ordering::SeqCst);
        uninstall();
        return false;
    }
    true
}

pub fn tick() {
    let epoch = *EPOCH.get_or_init(Instant::now);
    TICK.store(epoch.elapsed().as_millis() as u32 + 1, Ordering::SeqCst);
    let wrapper = WRAPPER.swap(0, Ordering::SeqCst);
    if wrapper != 0 && QUEUE_SLOT.load(Ordering::SeqCst) == 0 {
        hook_queue(wrapper);
    }
}

pub fn follow(station: u64) {
    let Ok(guard) = READS.lock() else {
        return;
    };
    let Some(reads) = guard.as_ref() else {
        return;
    };
    let tick = TICK.load(Ordering::SeqCst);
    let Ok(mut kept) = STARTS.lock() else {
        return;
    };
    let headers: Vec<u64> = items(station).into_iter().filter_map(header_of).collect();
    for &header in &headers {
        let known = kept.iter().position(|(at, _)| *at == header);
        let start = reads.map.get(&header).map(|(read, _)| *read);
        match (known, start) {
            (Some(at), Some(read)) if kept[at].1.read != read => kept[at].1 = Track { read, length: None, seen: tick },
            (None, Some(read)) => kept.push((header, Track { read, length: None, seen: tick })),
            _ => {}
        }
        let Some((_, track)) = kept.iter_mut().find(|(at, _)| *at == header) else {
            if UNKNOWN.swap(header, Ordering::SeqCst) != header {
                vicehook::log(&format!("track header {header:#x} was not seen being read: its audio is not replaced"));
            }
            continue;
        };
        track.seen = tick;
        let mut bytes = vec![0u8; TRACK_HEADER.min(track.read.2 as usize)];
        let length = if read(header, &mut bytes) { track_length(&bytes) } else { None };
        if length.is_some() && length != track.length {
            track.length = length;
            vicehook::log(&format!("track at {:#x}, {:#x} bytes", track.read.1, length.unwrap_or(0)));
        }
    }
    kept.retain(|(_, track)| track.seen + STARTS_KEPT_FOR >= tick);
    let ranges: Vec<(u64, u64)> = reads.map.iter().filter(|(_, (read, _))| kept.iter().any(|(_, track)| track.holds(*read))).map(|(dest, (read, _))| (*dest, dest + read.2.max(BLOCK_SIZE))).collect();
    drop(kept);
    drop(guard);
    let current: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(BASE.load(Ordering::SeqCst) + CURRENT_ITEM) };
    let ours: Vec<u64> = items(station).into_iter().chain([current(station)]).collect();
    for (slot, item) in OUR_ITEMS.iter().zip(ours.into_iter().chain(std::iter::repeat(0))) {
        slot.store(item, Ordering::SeqCst);
    }
    if let Ok(mut r) = RANGES.lock() {
        *r = ranges;
    }
}

pub fn current_station() -> u64 {
    read_u64(BASE.load(Ordering::SeqCst) + RADIO).and_then(|manager| read_u64(manager + CURRENT)).unwrap_or(0)
}

pub fn uninstall() {
    let base = BASE.load(Ordering::SeqCst);
    if STORAGE_TRAMPOLINE.swap(0, Ordering::SeqCst) != 0 {
        restore(base + STORAGE_HELPER, &STORAGE_PROLOGUE);
    }
    if VOICE_TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        restore(base + VOICE_UPDATE, &VOICE_PROLOGUE);
    }
    if TEXT_TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        restore(base + TEXT_FIND, &TEXT_PROLOGUE);
    }
    if TRACK_TRAMPOLINE.load(Ordering::SeqCst) != 0 {
        restore(base + TRACK_TEXT_ID, &TRACK_TEXT_PROLOGUE);
    }
    let slot = QUEUE_SLOT.swap(0, Ordering::SeqCst);
    if slot != 0 {
        put(slot, QUEUE_ORIGINAL.load(Ordering::SeqCst));
    }
    let apu = APU_ORIGINAL.load(Ordering::SeqCst);
    if apu != 0 {
        put(base + IAT_APU_ENQUEUE, apu);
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
            vicehook::log(&format!("station {name} kept from the last load, {} track headers handed over", take_over(station)));
            present(manager, hash, title);
            return Some(Radio { manager, station });
        }
        let candidates: Vec<(u64, Vec<u8>)> = list[1..wheel as usize].iter().copied().filter(|s| *s != current).filter_map(|s| Some((s, settings_record(read_u64(s + SETTINGS as u64)?)?))).collect();
        let Some((template, mut settings)) = candidates.into_iter().max_by_key(|(_, settings)| (u32_at(settings, SPEECH_COUNT) == 0, u32_at(settings, TRACK_COUNT))) else {
            vicehook::log("no idle wheel station to take track lists from: no station added");
            return None;
        };
        let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), 0x1000, 0x3000, 0x04) } as u64;
        if memory == 0 {
            return None;
        }
        let (station, copy) = (memory, memory + SETTINGS_AT);
        let last = list[..count as usize].iter().filter_map(|s| read_u64(s + SETTINGS as u64)).filter_map(|at| read_u32(at + ORDER as u64)).max().unwrap_or(0);
        settings[NAME..NAME + 4].copy_from_slice(&hash.to_le_bytes());
        settings[ORDER..ORDER + 4].copy_from_slice(&(last + ORDER_STEP).to_le_bytes());
        if !write(copy, &settings) {
            return None;
        }
        let construct: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(base + STATION_CONSTRUCT) };
        let init: extern "system" fn(u64) = unsafe { std::mem::transmute(base + STATION_INIT) };
        construct(station, copy);
        init(station);
        let moved = list[wheel as usize];
        let ok = write(manager + LIST + u64::from(count) * 8, &moved.to_le_bytes())
            && write(manager + COUNT, &(count + 1).to_le_bytes())
            && write(manager + LIST + u64::from(wheel) * 8, &station.to_le_bytes())
            && write(manager + WHEEL, &(wheel + 1).to_le_bytes())
            && write(manager + CHANGED, &[1]);
        present(manager, hash, title);
        vicehook::log(&format!("station {name} built at {wheel} as {station:#x}, track lists of {template:#x} ({} lists, {} speech refs), ok {ok}", u32_at(&settings, TRACK_COUNT), u32_at(&settings, SPEECH_COUNT)));
        Some(Radio { manager, station })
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
        if current_station() == self.station {
            hand_over(self.station);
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

fn hand_over(station: u64) {
    let Some(data) = READS.lock().ok().and_then(|r| r.as_ref().map(Reads::packed)) else {
        return;
    };
    let size = data.len() * 8;
    let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), size, 0x3000, 0x04) } as u64;
    if memory == 0 {
        return;
    }
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
    if !write(memory, &bytes) || !write(station + HANDOVER, &memory.to_le_bytes()) {
        unsafe { VirtualFree(memory as *mut c_void, 0, 0x8000) };
    }
}

fn take_over(station: u64) -> usize {
    let Some(memory) = read_u64(station + HANDOVER).filter(|m| *m != 0) else {
        return 0;
    };
    write(station + HANDOVER, &0u64.to_le_bytes());
    let count = read_u64(memory).unwrap_or(0).min(HANDOVER_MAX) as usize;
    let mut data = vec![0u64; count * 4];
    let read_ok = read(memory + 8, &mut data);
    unsafe { VirtualFree(memory as *mut c_void, 0, 0x8000) };
    let Ok(mut reads) = READS.lock() else {
        return 0;
    };
    if !read_ok {
        return 0;
    }
    let map = &mut reads.get_or_insert_default().map;
    for entry in data.chunks_exact(4) {
        map.entry(entry[0]).or_insert(((entry[1], entry[2], entry[3]), 0));
    }
    count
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

extern "system" fn apu_detour(handle: *mut c_void, command: *mut u8, total: *mut u32) -> i32 {
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    let rc = apu_inner(handle, command, total);
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    rc
}

fn apu_inner(handle: *mut c_void, command: *mut u8, total: *mut u32) -> i32 {
    let original: ApuEnqueue = unsafe { std::mem::transmute(APU_ORIGINAL.load(Ordering::Relaxed) as usize) };
    if command.is_null() {
        return original(handle, command, total);
    }
    let field = |at: usize| unsafe { command.add(at).cast::<u32>().read_unaligned() };
    let (kind, stream) = (field(0), field(4) as usize);
    if stream >= STREAMS {
        return original(handle, command, total);
    }
    if kind == ACTIVATE {
        CHANNELS[stream].store(field(ACTIVATE_CHANNELS), Ordering::Relaxed);
    }
    if kind != PROCESS || !ours(stream) {
        return original(handle, command, total);
    }
    let room = field(PROCESS_OUTPUT_LENGTH) as usize / 4;
    let out = unsafe { command.add(PROCESS_OUTPUT).cast::<*mut u32>().read_unaligned() };
    if out.is_null() || room == 0 || room > MAX_OUTPUT {
        return original(handle, command, total);
    }
    let samples = unsafe { std::slice::from_raw_parts_mut(out, room) };
    samples.fill(SENTINEL);
    let rc = original(handle, command, total);
    let channels = CHANNELS[stream].load(Ordering::Relaxed).clamp(1, 2) as usize;
    let chunk = CHUNK.load(Ordering::Relaxed) as usize;
    let split = channels == 2 && OPTIONS.load(Ordering::Relaxed) & DEINTERLEAVED_OUTPUT != 0 && room >= 2 * chunk;
    let written = samples.iter().position(|s| *s == SENTINEL).unwrap_or(room);
    let frames = if split { written.min(chunk) } else { written / channels };
    FIRST.get_or_init(|| vicehook::log(&format!("first replaced output: stream {stream}, {channels} channels, {frames} frames, room {room}, split {split}")));
    let fill: Fill = unsafe { std::mem::transmute(FILL.load(Ordering::Relaxed)) };
    fill(stream as u32, frames, &mut |frame, left, right| {
        let mut set = |at: usize, value: f32| {
            if let Some(s) = samples.get_mut(at) {
                *s = value.to_bits();
            }
        };
        match (split, channels) {
            (true, _) => {
                set(frame, left);
                set(chunk + frame, right);
            }
            (false, 2) => {
                set(frame * 2, left);
                set(frame * 2 + 1, right);
            }
            _ => set(frame, (left + right) * 0.5),
        }
    });
    samples.iter_mut().filter(|s| **s == SENTINEL).for_each(|s| *s = 0);
    rc
}

fn ours(stream: usize) -> bool {
    let tag = TAGS[stream].load(Ordering::Relaxed);
    tag != 0 && tag + FRESH_FOR >= TICK.load(Ordering::Relaxed)
}

pub fn show_song(title: &str, artist: &str) -> bool {
    [("S", title), ("A", artist)].iter().all(|(suffix, text)| {
        let label = format!("{OUR_TEXT_ID}{suffix}");
        show_text(name_hash(&label), text) && show_text(exact_hash(&label), text)
    })
}

extern "system" fn track_text_detour(item: u64, a: u64, b: u64, c: u64) -> u64 {
    if item != 0 && OUR_ITEMS.iter().any(|i| i.load(Ordering::Relaxed) == item) {
        return u64::from(OUR_TEXT_ID);
    }
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    let trampoline: Detour = unsafe { std::mem::transmute(TRACK_TRAMPOLINE.load(Ordering::Relaxed) as usize) };
    let r = trampoline(item, a, b, c);
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    r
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

extern "system" fn voice_detour(voice: u64, a: u64, b: u64, c: u64) -> u64 {
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    tag_voice(voice);
    let trampoline: Detour = unsafe { std::mem::transmute(VOICE_TRAMPOLINE.load(Ordering::Relaxed) as usize) };
    let r = trampoline(voice, a, b, c);
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    r
}

fn tag_voice(voice: u64) {
    if voice == 0 {
        return;
    }
    let at = |offset: usize| (voice as usize + offset) as *const u8;
    let stream = unsafe { at(VOICE_APU_STREAM).cast::<u32>().read_unaligned() } as usize;
    let current = unsafe { at(VOICE_CURRENT).cast::<i32>().read_unaligned() };
    if stream >= STREAMS || !(0..2).contains(&current) {
        return;
    }
    let cursor = unsafe { at(VOICE_BLOCKS + current as usize * BLOCK_DESCRIPTOR + DESCRIPTOR_CURSOR).cast::<u64>().read_unaligned() };
    let Ok(ranges) = RANGES.try_lock() else {
        return;
    };
    let mine = ranges.iter().any(|(from, to)| cursor >= *from && cursor < *to);
    TAGS[stream].store(if mine { TICK.load(Ordering::Relaxed) } else { 0 }, Ordering::Relaxed);
}

extern "system" fn storage_detour(wrapper: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> u64 {
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    WRAPPER.store(wrapper, Ordering::SeqCst);
    let trampoline: StorageHelper = unsafe { std::mem::transmute(STORAGE_TRAMPOLINE.load(Ordering::Relaxed) as usize) };
    let r = trampoline(wrapper, a, b, c, d, e, f, g);
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    r
}

extern "system" fn queue_detour(queue: u64, request: u64) -> u64 {
    INFLIGHT.fetch_add(1, Ordering::SeqCst);
    let mut fields = [0u64; 6];
    if read(request, &mut fields) {
        let (dest, size) = (fields[REQUEST_DEST], fields[REQUEST_SIZE] as u32);
        let read_at = (fields[REQUEST_FILE], fields[REQUEST_OFFSET], u64::from(size));
        if let (true, Ok(mut table)) = (size >= MIN_READ, READS.lock()) {
            let reads = table.get_or_insert_default();
            reads.add(dest, read_at);
            let trimmed = RANGES.lock().is_ok_and(|ranges| reads.prune(&ranges));
            drop(table);
            if trimmed {
                vicehook::log("read table trimmed, audio still playing kept");
            }
        }
    }
    let original: QueueEnqueue = unsafe { std::mem::transmute(QUEUE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    let r = original(queue, request);
    INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    r
}

fn hook_queue(wrapper: u64) {
    let Some(vtable) = read_u64(wrapper + 0x18).and_then(read_u64) else {
        return;
    };
    let slot = vtable + QUEUE_ENQUEUE_SLOT;
    let Some(original) = read_u64(slot).filter(|f| *f != 0) else {
        return;
    };
    QUEUE_ORIGINAL.store(original, Ordering::SeqCst);
    if put(slot, queue_detour as *const () as u64) {
        QUEUE_SLOT.store(slot, Ordering::SeqCst);
    }
    let base = BASE.load(Ordering::SeqCst);
    if STORAGE_TRAMPOLINE.swap(0, Ordering::SeqCst) != 0 {
        restore(base + STORAGE_HELPER, &STORAGE_PROLOGUE);
    }
    vicehook::log(&format!("storage queue hooked {}", QUEUE_SLOT.load(Ordering::SeqCst) != 0));
}

fn items(station: u64) -> Vec<u64> {
    let count = read_u32(station + ITEM_COUNT as u64).unwrap_or(0).min(64) as usize;
    let mut list = vec![0u64; count];
    if station == 0 || !read(station + ITEMS as u64, &mut list) {
        return Vec::new();
    }
    list
}

fn header_of(item: u64) -> Option<u64> {
    let player = read_u64(item + ITEM_PLAYER).filter(|p| *p != 0)?;
    let slot = read_u64(player + PLAYER_SLOT).filter(|s| *s != 0)?;
    let entry = read_u64(slot + SLOT_ENTRY).filter(|e| *e != 0)?;
    read_u64(entry + ENTRY_HEADER)
}

impl Track {
    fn holds(&self, read: Read) -> bool {
        let (file, header, header_size) = self.read;
        let (other, offset, size) = read;
        if file != other || offset <= header {
            return false;
        }
        let at = offset - header;
        match self.length {
            Some(length) => at < length,
            None => size <= BLOCK_SIZE && at < TRACK_SPAN && at % BLOCK_SIZE < header_size.max(MIN_HEADER),
        }
    }
}

impl Reads {
    fn add(&mut self, dest: u64, read: Read) {
        self.count += 1;
        self.map.insert(dest, (read, self.count));
    }

    fn prune(&mut self, playing: &[(u64, u64)]) -> bool {
        if self.map.len() <= READS_KEPT {
            return false;
        }
        let recent = self.count.saturating_sub(READS_KEPT as u64 / 2);
        self.map.retain(|dest, (_, number)| *number > recent || playing.iter().any(|(from, _)| from == dest));
        true
    }

    fn packed(&self) -> Vec<u64> {
        std::iter::once(self.map.len() as u64).chain(self.map.iter().flat_map(|(dest, ((file, offset, size), _))| [*dest, *file, *offset, *size])).collect()
    }
}

fn track_length(header: &[u8]) -> Option<u64> {
    let word = |at: usize| header.get(at..at + 2).and_then(|b| b.try_into().ok()).map(u16::from_le_bytes);
    let long = |at: usize| header.get(at..at + 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
    if !header.starts_with(TRACK_MAGIC) {
        return None;
    }
    let flags = word(6)?;
    let count = u32_at(header, 8) as usize;
    if count > header.len() {
        return None;
    }
    let index = if flags & TRACK_INDEXED != 0 { 2 * count } else { 0 };
    let tags = if flags & TRACK_TAGGED != 0 { 4 + 4 * count } else { 0 };
    let ids = 16 + index + tags;
    let chunks: usize = (0..count).map(|i| (u32_at(header, ids + 4 * i) >> 29) as usize).sum();
    (0..chunks).map_while(|i| long(ids + 4 * count + 8 * i)).find(|chunk| chunk >> 56 == TRACK_DATA).map(|chunk| (chunk & 0xfff_ffff) + (chunk >> 28 & 0xfff_ffff))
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

fn put(at: u64, value: u64) -> bool {
    let mut old = 0u32;
    unsafe {
        if VirtualProtect(at as *mut c_void, 8, 0x04, &mut old) == 0 {
            return false;
        }
        (at as *mut u64).write_volatile(value);
        VirtualProtect(at as *mut c_void, 8, old, &mut old);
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
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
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

    fn track(read: Read, length: Option<u64>) -> Track {
        Track { read, length, seen: 0 }
    }

    #[test]
    fn a_block_belongs_to_the_track_its_header_starts() {
        let start = track((7, 0x1000_0000, 0x6000), None);
        assert!(start.holds((7, 0x1000_0000 + 0x3e0, BLOCK_SIZE)));
        assert!(start.holds((7, 0x1000_0000 + 3 * BLOCK_SIZE + 0x700, BLOCK_SIZE)));
        assert!(!start.holds((8, 0x1000_0000 + 0x3e0, BLOCK_SIZE)));
        assert!(!start.holds((7, 0x1000_0000 + 0x7000, BLOCK_SIZE)));
        assert!(!start.holds((7, 0x0FFF_0000, BLOCK_SIZE)));
        let long = track((7, 0x1000_0000, 0x9000), None);
        assert!(long.holds((7, 0x1000_0000 + 2 * BLOCK_SIZE + 0x8800, BLOCK_SIZE)));
    }

    #[test]
    fn a_track_of_known_length_holds_blocks_of_any_size_up_to_its_end() {
        let start = track((7, 0x1000_0000, 0x6000), Some(0x35_a000));
        assert!(start.holds((7, 0x1000_0000 + 0x70 + 0x1b_9000, 0x1a_0000)));
        assert!(start.holds((7, 0x1000_0000 + 0x70 + 0x1_e000, 0x1_e000)));
        assert!(!start.holds((7, 0x1000_0000 + 0x35_a000, BLOCK_SIZE)));
        assert!(!start.holds((7, 0x1000_0000, 0x6000)));
    }

    #[test]
    fn a_track_header_tells_the_length_of_its_file() {
        let chunk = |kind: u64, size: u64, at: u64| (kind << 56 | size << 28 | at).to_le_bytes();
        let mut header = b"ADAT".to_vec();
        header.extend([1, 0, 0x25, 0xff, 2, 0, 0, 0, 0x40, 0, 0, 0, 0, 0, 3, 0]);
        header.extend([0u8; 12]);
        header.extend(0x6000_0000u32.to_le_bytes());
        header.extend(0x1d47_162bu32.to_le_bytes());
        header.extend([chunk(0x48, 0x1c, 0x44), chunk(0x55, 0x4_0800, 0x60), chunk(0xa3, 4, 0x40)].concat());
        assert_eq!(track_length(&header), Some(0x4_0860));
        assert_eq!(track_length(&header[..0x30]), None);
        assert_eq!(track_length(&[0; 0x40]), None);
    }

    #[test]
    fn a_full_read_table_keeps_the_audio_still_playing() {
        let mut reads = Reads::default();
        reads.add(1, (7, 0x100, BLOCK_SIZE));
        for dest in 0..4 * READS_KEPT as u64 {
            reads.add(0x1000 + dest, (9, dest, 0x1000));
            reads.prune(&[(1, 1 + BLOCK_SIZE)]);
        }
        assert_eq!(reads.map.get(&1).map(|r| r.0), Some((7, 0x100, BLOCK_SIZE)));
        assert!(reads.map.contains_key(&(0x1000 + 4 * READS_KEPT as u64 - 1)));
        assert!(reads.map.len() <= READS_KEPT + 1);
    }
}
