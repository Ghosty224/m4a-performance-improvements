use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::memory::{function, game, image, peek, read, read_all, write, write_all};
use super::{Signature, block, radio, text};
use crate::vicehook;

#[derive(Clone, Copy)]
pub struct Source {
    pub fill: fn(u32, u32, &mut [i16]),
}

type DeckCall = extern "system" fn(u64) -> i32;
type Single = extern "system" fn(u64) -> u64;
type SetupTag = extern "system" fn(u64, u32);
type CategoryFind = extern "system" fn(u32) -> u64;
type SoundCreate = extern "system" fn(u64, u32, u64, u64);
type SoundAttach = extern "system" fn(u64, u64, u32, u32) -> u8;
type SourceFind = extern "system" fn(u16) -> u64;
type RingBuild = extern "system" fn(u64, u64, u32, u8, u32);

#[repr(C, align(32))]
struct Setup([u8; 0x400]);

pub const OUTSIDE_AUDIO: u32 = 0xE32D_8E20;
pub const BLOCK: usize = block::SAMPLES as usize + RING_SIZE as usize;

const OUTSIDE_AUDIO_GAIN: f32 = 10.0;
const CHANNELS: u32 = 2;
const RATE: u32 = 48_000;

const MANAGER: u64 = 0x0AB5_CDF8;
const MANAGER_SOUNDS: u64 = 0xb88;
const STATION_ID: u64 = 0x8;
const STATION_BUS: u64 = 0x61c;
const NO_BUS: u32 = u32::MAX;

const DECK_VTABLE: u64 = 0x061D_A120;
const DECK_METHODS: usize = 27;
const DECK_DESTROY: usize = 0;
const DECK_PREPARE: usize = 7;
const DECK_UPDATE: usize = 11;
const DECK_CLEAR: usize = 25;
const DECK_PLAY_STATE: u64 = 0x94;
const DECK_PLAYING: u32 = 2;
const DECK_BUS: u64 = 0x9c;
const DECK_VOLUME: u64 = 0x210;
const DECK_LOCK: u64 = 0x2d0;
const DECK_CATEGORY: u64 = 0x2f0;
const DECK_TRACK: u64 = 0x2f8;
const DECK_SOUND: u64 = 0x340;
const CATEGORY_NAME: u64 = 0x8;
const TRACK_SOUND: u64 = 0xc;

const SETUP_INIT: u64 = 0x052B_3070;
const SETUP_TAG: u64 = 0x052B_3020;
const SETUP_RELEASE: u64 = 0x04DE_1380;
const SETUP_VOLUME: u64 = 0x14c;
const SETUP_CATEGORY: u64 = 0x2e0;
const SETUP_KIND: u64 = 0x308;
const SETUP_TAGS: u64 = 0x37a;
const SETUP_STATION: u64 = 0x384;
const SETUP_CONTEXT: u64 = 0x391;
const SETUP_SUBMIXES: u64 = 0x394;
const SETUP_FLAGS: u64 = 0x396;
const CONTEXT: u64 = 0x06D8_2750;
const SILENT: f32 = -100.0;
const RADIO_KIND: u32 = 2;
const RADIO_FLAG: u8 = 0x20;
const STATION_SUBMIXES: u32 = 0x5b;
const NO_SUBMIX: u8 = u8::MAX;
const CATEGORY_FIND: u64 = 0x0520_AEF0;
const BASE_CATEGORY: u32 = 0x44E2_1C90;

const SOUND_CREATE: u64 = 0x0149_E6E0;
const SOUND_FIND: u64 = 0x04DA_31B0;
const SOUND_ATTACH: u64 = 0x01AD_06B0;
const SOUND_RECORD: u64 = 0x18;
const SOUND_BUCKET: u64 = 0x7e;
const SOUND_CHILDREN: u64 = 0xb4;
const SOUND_SOURCE: u64 = 0x108;
const SOUND_SIZE: u64 = 0x260;
const NO_SOUND: u16 = u16::MAX;
const BUCKETS: u64 = 0x0AB7_3AA0;
const BUCKET_SIZE: u64 = 0x8ad0;
const BUCKET_SOUNDS: u64 = 0x8ab8;
const VOICE_KIND: u8 = 0x11;
const VOICE_SIDE: u64 = 0x1f8;

const SOURCE_FIND: u64 = 0x04DA_95F0;
const SOURCE_RING: u64 = 0x50;
const SOURCE_BLOCK_OFFSET: u64 = 0x7d;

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
const FRAME: u32 = 4;
const SAMPLE: usize = 2;

pub const KNOWN: [Signature; 13] = [
    (SETUP_INIT, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xc5, 0xfa]),
    (SETUP_TAG, [0x48, 0x63, 0x81, 0x6c, 0x03, 0x00, 0x00, 0x48]),
    (SETUP_RELEASE, [0xe9, 0x0b, 0x00, 0x00, 0x00, 0xcc, 0xcc, 0xcc]),
    (CATEGORY_FIND, [0x56, 0x31, 0xc0, 0x85, 0xc9, 0x74, 0x4b, 0x8b]),
    (SOUND_CREATE, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec]),
    (SOUND_FIND, [0x44, 0x0f, 0xb6, 0x41, 0x06, 0x44, 0x89, 0xc2]),
    (SOUND_ATTACH, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec]),
    (SOURCE_FIND, [0x66, 0x83, 0xf9, 0xff, 0x74, 0x08, 0x0f, 0xbf]),
    (LOCK, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]),
    (UNLOCK, [0x48, 0x8b, 0x01, 0xff, 0x49, 0x10, 0x75, 0x2a]),
    (RING_CONSTRUCT, [0x48, 0x89, 0xc8, 0x48, 0xc7, 0x01, 0x00, 0x00]),
    (RING_BUILD, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x7c]),
    (RING_CLEAR, [0x56, 0x48, 0x83, 0xec, 0x20, 0x80, 0x79, 0x51]),
];

static SOURCE: OnceLock<Source> = OnceLock::new();
static STREAMS: AtomicU32 = AtomicU32::new(0);
static DROPPED: AtomicBool = AtomicBool::new(false);

pub fn take_dropped() -> bool {
    DROPPED.swap(false, Ordering::SeqCst)
}

pub fn set_source(source: Source) {
    SOURCE.get_or_init(|| source);
}

pub fn take_over(station: u64) -> bool {
    let (Some(mut methods), Some(keep)) = (read_all::<u64>(image(DECK_VTABLE), DECK_METHODS), text::do_nothing()) else {
        return false;
    };
    let deck = station + block::DECK;
    if ![image(DECK_VTABLE), station + block::VTABLE].contains(&read(deck).unwrap_or(0)) {
        return false;
    }
    methods[DECK_DESTROY] = keep;
    methods[DECK_PREPARE] = prepare as *const () as u64;
    methods[DECK_UPDATE] = update as *const () as u64;
    methods[DECK_CLEAR] = clear as *const () as u64;
    write_all(station + block::VTABLE, &methods) && write(deck, station + block::VTABLE)
}

pub fn give_back(station: u64) {
    for method in [DECK_PREPARE, DECK_UPDATE, DECK_CLEAR] {
        if let Some(original) = read::<u64>(image(DECK_VTABLE) + method as u64 * 8) {
            write(station + block::VTABLE + method as u64 * 8, original);
        }
    }
}

pub fn set_volume(station: u64, volume: f32) {
    write(station + block::DECK + DECK_VOLUME, volume - OUTSIDE_AUDIO_GAIN);
}

pub fn is_heard(station: u64) -> bool {
    read::<u32>(station + STATION_BUS).is_some_and(|bus| bus != NO_BUS) || sound_of(station + block::DECK).is_some()
}

pub fn build_ring(station: u64) {
    let construct: Single = game(RING_CONSTRUCT);
    let build: RingBuild = game(RING_BUILD);
    let ring = station + block::RING;
    construct(ring);
    write(ring + RING_OWNERS, 1u32);
    build(ring, station + block::SAMPLES, RING_SIZE, 1, 1);
}

extern "system" fn prepare(deck: u64) -> i32 {
    call(deck, DECK_PREPARE)
}

extern "system" fn update(deck: u64) -> i32 {
    call(deck, DECK_UPDATE)
}

extern "system" fn clear(deck: u64) -> i32 {
    super::called_by_game(|| {
        vicehook::log("the game dropped the track of a station: it gets a new one");
        DROPPED.store(true, Ordering::SeqCst);
        write(deck + radio::DECK_TITLES, 0u64);
        let original: DeckCall = function(peek(image(DECK_VTABLE) + DECK_CLEAR as u64 * 8));
        original(deck)
    })
}

fn call(deck: u64, method: usize) -> i32 {
    super::called_by_game(|| {
        let original: DeckCall = function(peek(image(DECK_VTABLE) + method as u64 * 8));
        let station = deck - block::DECK;
        let bus: u32 = peek(station + STATION_BUS);
        if bus == NO_BUS && peek::<u32>(station + block::STREAM) == 0 {
            return original(deck);
        }
        start(deck, station, bus);
        let result = original(deck);
        let Some(sound) = sound_of(deck) else {
            write(station + block::STREAM, 0u32);
            return result;
        };
        set_sides(sound);
        play_whole_blocks(sound, station + block::RING);
        feed(station);
        result
    })
}

fn start(deck: u64, station: u64, bus: u32) {
    if bus == NO_BUS || peek::<u32>(deck + DECK_PLAY_STATE) == DECK_PLAYING || sound_of(deck).is_some() {
        return;
    }
    let Some(hash) = block::hash_of(station) else {
        return;
    };
    let Some(sound) = create(deck, station, bus) else {
        return;
    };
    let clear: Single = game(RING_CLEAR);
    let attach: SoundAttach = game(SOUND_ATTACH);
    let stream = STREAMS.fetch_add(1, Ordering::Relaxed) + 1;
    clear(station + block::RING);
    write(station + block::STREAM, stream);
    let sides = set_sides(sound);
    let attached = attach(sound, station + block::RING, CHANNELS, RATE) != 0;
    feed(station);
    vicehook::log(&format!("sound {stream} for station {hash:08x} attached {attached}, sides set {sides}"));
}

fn create(deck: u64, station: u64, bus: u32) -> Option<u64> {
    let sounds = read::<u64>(image(MANAGER)).filter(|manager| *manager != 0)? + MANAGER_SOUNDS;
    let name: u32 = read(read::<u64>(deck + DECK_TRACK)? + TRACK_SOUND)?;
    let tag: u32 = read(read::<u64>(deck + DECK_CATEGORY)? + CATEGORY_NAME)?;
    let id: u16 = read(station + STATION_ID)?;
    let context: u8 = read(image(CONTEXT))?;
    let init: Single = game(SETUP_INIT);
    let add_tag: SetupTag = game(SETUP_TAG);
    let release: Single = game(SETUP_RELEASE);
    let category: CategoryFind = game(CATEGORY_FIND);
    let create: SoundCreate = game(SOUND_CREATE);
    let mut setup = Setup([0; 0x400]);
    let setup = &raw mut setup as u64;
    locked(deck + DECK_LOCK, || {
        init(setup);
        write(setup + SETUP_VOLUME, SILENT);
        write(setup + SETUP_CATEGORY, category(BASE_CATEGORY));
        write(setup + SETUP_KIND, RADIO_KIND);
        write(setup + SETUP_STATION, id);
        write(setup + SETUP_CONTEXT, context);
        write_all(setup + SETUP_SUBMIXES, &[(bus + STATION_SUBMIXES) as u8, NO_SUBMIX]);
        write(setup + SETUP_FLAGS, read::<u8>(setup + SETUP_FLAGS).unwrap_or(0) | RADIO_FLAG);
        add_tag(setup, tag);
        create(sounds, name, deck + DECK_SOUND, setup);
        release(setup + SETUP_TAGS);
        let sound = sound_of(deck)?;
        write(deck + DECK_BUS, bus);
        Some(sound)
    })
}

fn set_sides(sound: u64) -> bool {
    let Some(sounds) = sounds_beside(sound) else {
        return false;
    };
    let Some(children) = read::<[u16; CHANNELS as usize]>(sound + SOUND_CHILDREN) else {
        return false;
    };
    children.iter().enumerate().all(|(side, child)| {
        let voice = sounds + u64::from(*child) * SOUND_SIZE;
        *child != NO_SOUND && read::<u64>(voice + SOUND_RECORD).and_then(read) == Some(VOICE_KIND)
            && (read::<u8>(voice + VOICE_SIDE) == Some(1u8 << side) || write(voice + VOICE_SIDE, 1u8 << side))
    })
}

fn sounds_beside(sound: u64) -> Option<u64> {
    let bucket: u8 = read(sound + SOUND_BUCKET)?;
    read(read::<u64>(image(BUCKETS))? + u64::from(bucket) * BUCKET_SIZE + BUCKET_SOUNDS)
}

fn play_whole_blocks(sound: u64, ring: u64) {
    let find: SourceFind = game(SOURCE_FIND);
    let source = read(sound + SOUND_SOURCE).map_or(0, |id| find(id));
    if source == 0 || read(source + SOURCE_RING) != Some(ring) {
        return;
    }
    if read(source + SOURCE_BLOCK_OFFSET).is_some_and(|offset: u8| offset != 0) {
        write(source + SOURCE_BLOCK_OFFSET, 0u8);
    }
}

fn feed(station: u64) {
    let ring = station + block::RING;
    let (Some(source), Some(hash), Some([at, held])) = (SOURCE.get(), block::hash_of(station), read::<[u32; 2]>(ring + RING_WRITE)) else {
        return;
    };
    let room = RING_SIZE.saturating_sub(held) / FRAME * FRAME;
    if room < RING_STEP || at >= RING_SIZE {
        return;
    }
    let stream = peek(station + block::STREAM);
    let to_end = room.min(RING_SIZE - at);
    for (from, size) in [(at, to_end), (0, room - to_end)] {
        let samples = (station + block::SAMPLES + u64::from(from)) as *mut i16;
        (source.fill)(hash, stream, unsafe { std::slice::from_raw_parts_mut(samples, size as usize / SAMPLE) });
    }
    locked(ring + RING_LOCK, || {
        let held = read::<u32>(ring + RING_HELD).unwrap_or(0) + room;
        write_all(ring + RING_WRITE, &[(at + room) % RING_SIZE, held])
    });
}

fn sound_of(deck: u64) -> Option<u64> {
    let find: Single = game(SOUND_FIND);
    Some(find(deck + DECK_SOUND)).filter(|sound| *sound != 0)
}

fn locked<R>(at: u64, run: impl FnOnce() -> R) -> R {
    let lock: Single = game(LOCK);
    let unlock: Single = game(UNLOCK);
    lock(at);
    let result = run();
    unlock(at);
    result
}
