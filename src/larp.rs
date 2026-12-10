use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::vicehook;

pub type Fill = fn(u32, usize, &mut dyn FnMut(usize, f32, f32));

pub struct Radio {
    manager: u64,
    pub station: u64,
}

type Read = (u64, u64, u64);
type ApuEnqueue = extern "system" fn(*mut c_void, *mut u8, *mut u32) -> i32;
type QueueEnqueue = extern "system" fn(u64, u64) -> u64;
type Detour = extern "system" fn(u64, u64, u64, u64) -> u64;
type StorageHelper = extern "system" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

const RADIO: u64 = 0x0AB5_CDF8;
const IAT_APU_ENQUEUE: u64 = 0x0679_4158;
const APU_CONNECT_INPUT: u64 = 0x09AE_9890;
const STORAGE_HELPER: u64 = 0x028C_9960;
const STORAGE_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00];
const VOICE_UPDATE: u64 = 0x04E6_4710;
const VOICE_PROLOGUE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x58];


const LIST: u64 = 0x40;
const COUNT: u64 = 0x840;
const WHEEL: u64 = 0x964;
const CHANGED: u64 = 0x978;
const CURRENT: u64 = 0xF60;
const STATION_SIZE: usize = 0x660;
const SETTINGS: usize = 0x360;
const SETTINGS_AT: u64 = 0x800;
const HANDOVER: u64 = 0xF00;
const SETTINGS_MAX: usize = 0x400;
const NAME: usize = 8;
const ORDER: usize = 0xc;
const ORDER_STEP: u32 = 1000;
const SPEECH_COUNT: usize = 0x38;
const TRACK_COUNT: usize = 0x3c;
const ITEM_COUNT: usize = 0x14;
const ITEMS: usize = 0x20;
const ITEMS_END: usize = 0x120;
const HISTORY: usize = 0x1c8;
const POSITION: usize = 0x3a0;
const NO_POSITION: u64 = 0xBFF0_0000_0000_0000;
const SELF: [(usize, usize); 4] = [(0, 0), (0x18, 0x20), (0x190, 0x198), (0x268, 0x270)];
const FRESH: [(usize, usize); 7] = [(0x120, 0x158), (0x168, 0x188), (0x198, 0x260), (0x270, 0x340), (0x350, 0x360), (0x390, 0x3a8), (0x3e8, 0x600)];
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
const READS_KEPT: usize = 0x10000;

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
static REPLACED: AtomicU32 = AtomicU32::new(0);
static FIRST: OnceLock<()> = OnceLock::new();
static READS: Mutex<Option<HashMap<u64, Read>>> = Mutex::new(None);
static RANGES: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
static STARTS: Mutex<Vec<(u64, Read, u32)>> = Mutex::new(Vec::new());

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
    let Some(storage) = inline(base + STORAGE_HELPER, &STORAGE_PROLOGUE, storage_detour as *const () as u64) else {
        vicehook::log("the storage helper does not match this game build: nothing hooked");
        return false;
    };
    STORAGE_TRAMPOLINE.store(storage, Ordering::SeqCst);
    let Some(voice) = inline(base + VOICE_UPDATE, &VOICE_PROLOGUE, voice_detour as *const () as u64) else {
        vicehook::log("the voice update does not match this game build: nothing hooked");
        uninstall();
        return false;
    };
    VOICE_TRAMPOLINE.store(voice, Ordering::SeqCst);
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

pub fn follow(station: u64) -> usize {
    let Ok(guard) = READS.lock() else {
        return 0;
    };
    let Some(reads) = guard.as_ref() else {
        return 0;
    };
    let tick = TICK.load(Ordering::SeqCst);
    let Ok(mut kept) = STARTS.lock() else {
        return 0;
    };
    let seen: Vec<(u64, Read)> = items(station)
        .into_iter()
        .filter_map(header_of)
        .filter_map(|h| reads.get(&h).copied().or_else(|| kept.iter().find(|k| k.0 == h).map(|k| k.1)).map(|start| (h, start)))
        .collect();
    kept.retain(|(h, _, at)| !seen.iter().any(|s| s.0 == *h) && at + STARTS_KEPT_FOR >= tick);
    kept.extend(seen.into_iter().map(|(h, start)| (h, start, tick)));
    let starts: Vec<Read> = kept.iter().map(|k| k.1).collect();
    drop(kept);
    let ranges: Vec<(u64, u64)> = reads.iter().filter(|(_, read)| starts.iter().any(|start| in_track(*start, **read))).map(|(dest, _)| (*dest, dest + BLOCK_SIZE)).collect();
    drop(guard);
    let found = ranges.len();
    if let Ok(mut r) = RANGES.lock() {
        *r = ranges;
    }
    found
}

pub fn describe(station: u64) -> String {
    let reads = READS.lock().ok().and_then(|r| r.clone()).unwrap_or_default();
    let items: Vec<String> = items(station)
        .into_iter()
        .map(|item| match header_of(item) {
            Some(h) => format!("{item:#x} header {h:#x} {:x?}", reads.get(&h)),
            None => format!("{item:#x} no stream"),
        })
        .collect();
    format!("{} reads seen; items {items:?}", reads.len())
}

pub fn replaced() -> u32 {
    REPLACED.swap(0, Ordering::Relaxed)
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
    pub fn add(name: &str) -> Option<Radio> {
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
            return Some(Radio { manager, station });
        }
        let candidates: Vec<(u64, [u8; STATION_SIZE], Vec<u8>)> = list[1..wheel as usize].iter().copied().filter(|s| *s != current).filter_map(|s| {
            let object = station_object(s)?;
            Some((s, object, settings_record(u64_at(&object, SETTINGS))?))
        }).collect();
        let Some((template, mut object, mut settings)) = candidates.into_iter().max_by_key(|(_, _, settings)| (u32_at(settings, SPEECH_COUNT) == 0, u32_at(settings, TRACK_COUNT))) else {
            vicehook::log("no idle wheel station to copy: no station added");
            return None;
        };
        let Some(fresh) = list[wheel as usize..count as usize].iter().copied().filter_map(station_object).find(is_fresh) else {
            vicehook::log("no unplayed station to take a fresh state from: no station added");
            return None;
        };
        let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), 0x1000, 0x3000, 0x04) } as u64;
        if memory == 0 {
            return None;
        }
        let (station, copy) = (memory, memory + SETTINGS_AT);
        for (from, to) in FRESH {
            object[from..to].copy_from_slice(&fresh[from..to]);
        }
        object[ITEM_COUNT..ITEM_COUNT + 4].fill(0);
        object[ITEMS..ITEMS_END].fill(0);
        for (at, to) in SELF {
            object[at..at + 8].copy_from_slice(&(station + to as u64).to_le_bytes());
        }
        object[SETTINGS..SETTINGS + 8].copy_from_slice(&copy.to_le_bytes());
        let last = list[..count as usize].iter().filter_map(|s| read_u64(s + SETTINGS as u64)).filter_map(|at| read_u32(at + ORDER as u64)).max().unwrap_or(0);
        settings[NAME..NAME + 4].copy_from_slice(&hash.to_le_bytes());
        settings[ORDER..ORDER + 4].copy_from_slice(&(last + ORDER_STEP).to_le_bytes());
        if !write(copy, &settings) || !write(station, &object) {
            return None;
        }
        let moved = list[wheel as usize];
        let ok = write(manager + LIST + u64::from(count) * 8, &moved.to_le_bytes())
            && write(manager + COUNT, &(count + 1).to_le_bytes())
            && write(manager + LIST + u64::from(wheel) * 8, &station.to_le_bytes())
            && write(manager + WHEEL, &(wheel + 1).to_le_bytes())
            && write(manager + CHANGED, &[1]);
        vicehook::log(&format!("station {name} added at {wheel} as {station:#x}, a copy of {template:#x} ({} tracks, {} speech refs), ok {ok}", u32_at(&settings, TRACK_COUNT), u32_at(&settings, SPEECH_COUNT)));
        Some(Radio { manager, station })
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
        let ok = write(self.manager + LIST, &bytes)
            && write(self.manager + COUNT, &(count - 1).to_le_bytes())
            && write(self.manager + WHEEL, &(if (at as u32) < wheel { wheel - 1 } else { wheel }).to_le_bytes())
            && write(self.manager + CHANGED, &[1]);
        vicehook::log(&format!("station removed ok {ok}"));
    }
}

fn hand_over(station: u64) {
    let Some(reads) = READS.lock().ok().and_then(|r| r.clone()) else {
        return;
    };
    let mut data: Vec<u64> = vec![reads.len() as u64];
    data.extend(reads.iter().flat_map(|(dest, (file, offset, size))| [*dest, *file, *offset, *size]));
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
    let count = read_u64(memory).unwrap_or(0).min(READS_KEPT as u64) as usize;
    let mut data = vec![0u64; count * 4];
    let read_ok = read(memory + 8, &mut data);
    unsafe { VirtualFree(memory as *mut c_void, 0, 0x8000) };
    let Ok(mut reads) = READS.lock() else {
        return 0;
    };
    if !read_ok {
        return 0;
    }
    let map = reads.get_or_insert_with(HashMap::new);
    for entry in data.chunks_exact(4) {
        map.entry(entry[0]).or_insert((entry[1], entry[2], entry[3]));
    }
    count
}

fn settings_hash(station: u64) -> Option<u32> {
    read_u32(read_u64(station + SETTINGS as u64)? + NAME as u64)
}

fn station_object(station: u64) -> Option<[u8; STATION_SIZE]> {
    let mut object = [0u8; STATION_SIZE];
    if station == 0 || !read(station, &mut object) {
        return None;
    }
    SELF.iter().all(|(at, to)| u64_at(&object, *at) == station + *to as u64).then_some(object)
}

fn is_fresh(object: &[u8; STATION_SIZE]) -> bool {
    u64_at(object, HISTORY) == 0 && u64_at(object, POSITION) == NO_POSITION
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

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    bytes.get(at..at + 8).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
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
    REPLACED.fetch_add(1, Ordering::Relaxed);
    rc
}

fn ours(stream: usize) -> bool {
    let tag = TAGS[stream].load(Ordering::Relaxed);
    tag != 0 && tag + FRESH_FOR >= TICK.load(Ordering::Relaxed)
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
            let map = table.get_or_insert_with(HashMap::new);
            if map.len() > READS_KEPT {
                map.clear();
            }
            map.insert(dest, read_at);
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

fn in_track(start: Read, read: Read) -> bool {
    let (file, header, header_size) = start;
    let (other, offset, size) = read;
    file == other && size <= BLOCK_SIZE && offset > header && offset - header < TRACK_SPAN && (offset - header) % BLOCK_SIZE < header_size.max(MIN_HEADER)
}

fn inline(at: u64, prologue: &[u8], detour: u64) -> Option<u64> {
    let mut found = vec![0u8; prologue.len()];
    if !read(at, &mut found) || found != prologue {
        return None;
    }
    let trampoline = unsafe { VirtualAlloc(std::ptr::null_mut(), 64, 0x3000, 0x40) } as u64;
    if trampoline == 0 {
        return None;
    }
    let mut code = prologue.to_vec();
    code.extend_from_slice(&jump(at + prologue.len() as u64));
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), trampoline as *mut u8, code.len()) };
    let mut patch = jump(detour).to_vec();
    patch.resize(prologue.len(), 0x90);
    patch_code(at, &patch).then_some(trampoline)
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
    let mut hash = 0u32;
    for byte in text.to_ascii_lowercase().bytes() {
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

    #[test]
    fn a_block_belongs_to_the_track_its_header_starts() {
        let start = (7, 0x1000_0000, 0x6000);
        assert!(in_track(start, (7, 0x1000_0000 + 0x3e0, BLOCK_SIZE)));
        assert!(in_track(start, (7, 0x1000_0000 + 3 * BLOCK_SIZE + 0x700, BLOCK_SIZE)));
        assert!(!in_track(start, (8, 0x1000_0000 + 0x3e0, BLOCK_SIZE)));
        assert!(!in_track(start, (7, 0x1000_0000 + 0x7000, BLOCK_SIZE)));
        assert!(!in_track(start, (7, 0x0FFF_0000, BLOCK_SIZE)));
        let long = (7, 0x1000_0000, 0x9000);
        assert!(in_track(long, (7, 0x1000_0000 + 2 * BLOCK_SIZE + 0x8800, BLOCK_SIZE)));
    }
}
