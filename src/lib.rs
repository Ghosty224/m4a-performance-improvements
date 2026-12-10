mod config;
mod larp;
mod station;
mod vicehook;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use station::{Playlist, Song, Station};

#[repr(C)]
pub struct State {
    pub station: u32,
    pub song: u32,
    pub position_ms: u32,
    pub duration_ms: u32,
    pub source: u32,
    pub title: [u8; TEXT],
    pub artist: [u8; TEXT],
}

const VERSION: u32 = 1;
const TEXT: usize = 128;
const NAME: &str = "VICERADIO";
const TITLE: &str = "ViceRadio";
const CONFIG_FILE: &str = "viceradio.ini";
const LOGO_FILE: &str = "viceradio.ttpf";
const EVERY: Duration = Duration::from_secs(5);
const SOURCE_LIBRARY: u32 = 0;
const SOURCE_FED: u32 = 1;
const DLL_PROCESS_DETACH: u32 = 0;
const DLL_PROCESS_ATTACH: u32 = 1;

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static STATION: OnceLock<Arc<Station>> = OnceLock::new();
static RADIO: Mutex<Option<larp::Radio>> = Mutex::new(None);
static KEYS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32 {
    match reason {
        DLL_PROCESS_ATTACH => {
            MODULE.store(module, Ordering::SeqCst);
            if vicehook::register(module, script_main) && !vicehook::on_keys(on_key) {
                vicehook::log("this ViceHook has no key events: the skip keys need ViceHook 0.3.2 or later");
            }
        }
        DLL_PROCESS_DETACH => {
            SHUTDOWN.store(true, Ordering::SeqCst);
            if reserved.is_null() {
                vicehook::off_keys(on_key);
                if let Some(radio) = RADIO.try_lock().ok().and_then(|mut r| r.take()) {
                    radio.remove();
                }
                larp::uninstall();
                if let Some(station) = STATION.get() {
                    station.stop();
                }
                vicehook::unregister(module);
            }
        }
        _ => {}
    }
    1
}

extern "C" fn script_main() {
    let Some(base) = vicehook::game_base() else {
        vicehook::log("no game base from ViceHook: not started");
        return;
    };
    let config = load_config();
    let paths = Playlist::scan(&config.folders);
    vicehook::log(&format!("{} songs in {} folders", paths.len(), config.folders.len()));
    let station = Arc::clone(STATION.get_or_init(|| Station::start(paths)));
    if !larp::install(base, fill) {
        return;
    }
    let logo_file = plugin_dir().map(|d| d.join(LOGO_FILE)).unwrap_or_default();
    let mut song = 0;
    let mut last_try: Option<Instant> = None;
    let mut last_log = Instant::now();
    while !SHUTDOWN.load(Ordering::SeqCst) {
        vicehook::wait(0);
        larp::tick();
        let Ok(mut radio) = RADIO.lock() else {
            continue;
        };
        if radio.is_none() && last_try.is_none_or(|at| at.elapsed() >= EVERY) {
            last_try = Some(Instant::now());
            *radio = larp::Radio::add(NAME, TITLE);
        }
        let Some(ours) = radio.as_ref() else {
            continue;
        };
        let blocks = larp::follow(ours.station);
        let tuned = larp::current_station() == ours.station;
        let keys = std::mem::take(&mut *KEYS.lock().unwrap_or_else(|e| e.into_inner()));
        if tuned && !station.fed() {
            for key in keys {
                if key == config.next {
                    station.skip(1);
                }
                if key == config.back {
                    station.skip(-1);
                }
            }
        }
        let playing = station.now_playing();
        if let Some(now) = playing.as_ref().filter(|now| now.number != song) {
            song = now.number;
            larp::show_song(&now.title, &now.artist);
            if tuned {
                vicehook::notify(&describe(now));
            }
        }
        if last_log.elapsed() >= EVERY {
            last_log = Instant::now();
            let logo = ours.show_logo(&logo_file);
            vicehook::log(&format!("tuned {tuned}, logo {logo}, {blocks} blocks followed, {} outputs replaced, playing {}", larp::replaced(), playing.as_ref().map(describe).unwrap_or_default()));
            if tuned && blocks == 0 {
                vicehook::log(&larp::describe(ours.station));
            }
        }
    }
}

fn fill(stream: u32, frames: usize, put: &mut dyn FnMut(usize, f32, f32)) {
    if let Some(station) = STATION.get() {
        station.fill(stream, frames, put);
    }
}

extern "C" fn on_key(key: u32, _repeats: u16, _scan: u8, _extended: i32, _alt: i32, was_down: i32, up_now: i32) {
    if up_now != 0 || was_down != 0 {
        return;
    }
    if let Ok(mut keys) = KEYS.lock() {
        if keys.len() < 64 {
            keys.push(key);
        }
    }
}

fn load_config() -> config::Config {
    let path = plugin_dir().map(|d| d.join(CONFIG_FILE));
    let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let mut config = config::parse(&text);
    if config.folders.is_empty() {
        let music = std::env::var("USERPROFILE").map(|home| PathBuf::from(home).join("Music")).unwrap_or_default();
        vicehook::log(&format!("no folder in {CONFIG_FILE}: playing {}", music.display()));
        config.folders.push(music);
    }
    config
}

fn describe(song: &Song) -> String {
    if song.artist.is_empty() {
        return song.title.clone();
    }
    format!("{} - {}", song.artist, song.title)
}

fn plugin_dir() -> Option<PathBuf> {
    let module = MODULE.load(Ordering::SeqCst);
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(buf.get(..len)?));
    path.parent().map(PathBuf::from)
}

fn copy_text(out: &mut [u8; TEXT], text: &str) {
    let mut end = text.len().min(TEXT - 1);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    out.fill(0);
    out[..end].copy_from_slice(&text.as_bytes()[..end]);
}

fn read_text(text: &[u8; TEXT]) -> String {
    let end = text.iter().position(|b| *b == 0).unwrap_or(TEXT);
    String::from_utf8_lossy(&text[..end]).into_owned()
}

fn ms(frames: u64) -> u32 {
    (frames * 1000 / station::RATE).min(u64::from(u32::MAX)) as u32
}

fn frames(ms: u32) -> u64 {
    u64::from(ms) * station::RATE / 1000
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_version() -> u32 {
    VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_state(out: *mut State) -> i32 {
    let (Some(station), Some(out)) = (STATION.get(), unsafe { out.as_mut() }) else {
        return 0;
    };
    let Some(song) = station.now_playing() else {
        return 0;
    };
    out.station = larp::name_hash(NAME);
    out.song = song.number;
    out.position_ms = ms(station.live().saturating_sub(song.first));
    out.duration_ms = ms(if song.length != 0 { song.length } else { song.frames });
    out.source = if station.fed() { SOURCE_FED } else { SOURCE_LIBRARY };
    copy_text(&mut out.title, &song.title);
    copy_text(&mut out.artist, &song.artist);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_read(out: *mut i16, frames: u32, cursor: *mut u64) -> u32 {
    let Some(station) = STATION.get() else {
        return 0;
    };
    if out.is_null() || cursor.is_null() {
        return 0;
    }
    let samples = unsafe { std::slice::from_raw_parts_mut(out, frames as usize * 2) };
    let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    let (next, count) = station.read(unsafe { cursor.read() }, frames as usize, |frame, left, right| {
        samples[frame * 2] = to_i16(left);
        samples[frame * 2 + 1] = to_i16(right);
    });
    unsafe { cursor.write(next) };
    count as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_feed_begin() {
    if let Some(station) = STATION.get() {
        station.feed_begin();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_feed_end() {
    if let Some(station) = STATION.get() {
        station.feed_end();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_feed(pcm: *const i16, frames: u32) -> u32 {
    let Some(station) = STATION.get().filter(|s| s.fed()) else {
        return 0;
    };
    if pcm.is_null() {
        return 0;
    }
    station.feed(unsafe { std::slice::from_raw_parts(pcm, frames as usize * 2) });
    frames
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_feed_song(state: *const State) {
    let (Some(station), Some(state)) = (STATION.get().filter(|s| s.fed()), unsafe { state.as_ref() }) else {
        return;
    };
    station.feed_song(Song { number: state.song, title: read_text(&state.title), artist: read_text(&state.artist), length: frames(state.duration_ms), ..Song::default() });
}

#[unsafe(no_mangle)]
pub extern "C" fn viceradio_skip(direction: i32) {
    if let Some(station) = STATION.get().filter(|s| !s.fed()) {
        station.skip(direction);
    }
}
