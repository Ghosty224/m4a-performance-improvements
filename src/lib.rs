mod api;
mod config;
mod larp;
mod library;
mod station;
mod vicehook;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use config::Config;
use larp::Radio;
use station::{Song, Station};

const NAME: &str = "VICERADIO";
const TITLE: &str = "ViceRadio";
const CONFIG_FILE: &str = "viceradio.ini";
const LOGO_FILE: &str = "viceradio.ttpf";
const RETRY: Duration = Duration::from_secs(5);
const KEYS_MAX: usize = 64;
const DLL_PROCESS_DETACH: u32 = 0;
const DLL_PROCESS_ATTACH: u32 = 1;

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static STATION: OnceLock<Arc<Station>> = OnceLock::new();
static RADIO: Mutex<Option<Radio>> = Mutex::new(None);
static KEYS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, process_ending: *mut c_void) -> i32 {
    match reason {
        DLL_PROCESS_ATTACH => load(module),
        DLL_PROCESS_DETACH => {
            SHUTDOWN.store(true, Ordering::SeqCst);
            if process_ending.is_null() {
                unload(module);
            }
        }
        _ => {}
    }
    1
}

fn load(module: *mut c_void) {
    MODULE.store(module, Ordering::SeqCst);
    if vicehook::register(module, run) && !vicehook::on_keys(on_key) {
        vicehook::log("this ViceHook has no key events: the skip keys need ViceHook 0.3.2 or later");
    }
}

fn unload(module: *mut c_void) {
    vicehook::off_keys(on_key);
    if let Some(radio) = RADIO.try_lock().ok().and_then(|mut radio| radio.take()) {
        radio.remove();
    }
    larp::uninstall();
    if let Some(station) = station() {
        station.stop();
    }
    vicehook::unregister(module);
}

extern "C" fn run() {
    let Some(base) = vicehook::game_base() else {
        vicehook::log("no game base from ViceHook: not started");
        return;
    };
    let config = load_config();
    let songs = library::scan(&config.folders);
    vicehook::log(&format!("{} songs in {} folders", songs.len(), config.folders.len()));
    let station = Arc::clone(STATION.get_or_init(|| Station::start(songs)));
    if !larp::install(base, fill) {
        return;
    }
    let logo = plugin_folder().map(|folder| folder.join(LOGO_FILE)).unwrap_or_default();
    let mut shown = Song::default();
    let mut was_tuned = false;
    let mut retried: Option<Instant> = None;
    while !SHUTDOWN.load(Ordering::SeqCst) {
        vicehook::wait(0);
        let Ok(mut radio) = RADIO.lock() else {
            continue;
        };
        let retry = retried.is_none_or(|at| at.elapsed() >= RETRY);
        if retry {
            retried = Some(Instant::now());
        }
        if radio.is_none() && retry {
            *radio = Radio::add(NAME, TITLE);
        }
        let Some(radio) = radio.as_ref() else {
            continue;
        };
        if retry {
            radio.show_logo(&logo);
        }
        radio.play(config.volume);
        let tuned = radio.tuned();
        if tuned != was_tuned {
            was_tuned = tuned;
            vicehook::log(if tuned { "tuned in" } else { "tuned out" });
        }
        skip_songs(&station, &config, tuned);
        if let Some(song) = station.now_playing().filter(|song| (song.number, &song.title) != (shown.number, &shown.title)) {
            radio.show_song(&song.title, &song.artist);
            if tuned {
                vicehook::notify(&describe(&song));
            }
            shown = song;
        }
    }
}

fn fill(stream: u32, samples: &mut [i16]) {
    if let Some(station) = station() {
        station.fill(stream, samples);
    }
}

fn skip_songs(station: &Station, config: &Config, tuned: bool) {
    let keys = std::mem::take(&mut *KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    if !tuned || station.fed() {
        return;
    }
    for key in keys {
        if key == config.next {
            station.skip(1);
        }
        if key == config.back {
            station.skip(-1);
        }
    }
}

extern "C" fn on_key(key: u32, _repeats: u16, _scan: u8, _extended: i32, _alt: i32, was_down: i32, up_now: i32) {
    if up_now != 0 || was_down != 0 {
        return;
    }
    if let Ok(mut keys) = KEYS.lock()
        && keys.len() < KEYS_MAX
    {
        keys.push(key);
    }
}

fn load_config() -> Config {
    let text = plugin_folder().and_then(|folder| std::fs::read_to_string(folder.join(CONFIG_FILE)).ok()).unwrap_or_default();
    let (mut config, problems) = config::parse(&text);
    for problem in problems {
        vicehook::log(&format!("{CONFIG_FILE}: {problem}"));
    }
    if config.folders.is_empty() {
        let music = std::env::var("USERPROFILE").map(|home| PathBuf::from(home).join("Music")).unwrap_or_default();
        vicehook::log(&format!("no folder in {CONFIG_FILE}: playing {}", music.display()));
        config.folders.push(music);
    }
    config
}

fn plugin_folder() -> Option<PathBuf> {
    let mut path = vec![0u16; 1024];
    let length = unsafe { GetModuleFileNameW(MODULE.load(Ordering::SeqCst), path.as_mut_ptr(), path.len() as u32) } as usize;
    if length == 0 || length >= path.len() {
        return None;
    }
    PathBuf::from(String::from_utf16_lossy(&path[..length])).parent().map(PathBuf::from)
}

fn describe(song: &Song) -> String {
    if song.artist.is_empty() {
        return song.title.clone();
    }
    format!("{} - {}", song.artist, song.title)
}

fn station() -> Option<&'static Arc<Station>> {
    STATION.get()
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
}
