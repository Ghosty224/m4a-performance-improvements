mod api;
mod canvas;
mod config;
mod folder;
mod keys;
mod larp;
mod library;
mod loudness;
mod logo;
mod menu;
mod picker;
mod player;
mod share;
mod station;
mod stations;
mod timetable;
mod vicehook;

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use keys::Keyboard;
use larp::{Listing, Radio, Source};
use menu::Menu;
use station::Station;

#[derive(Default)]
struct Shown {
    songs: HashMap<u32, String>,
    next: usize,
    changes: u32,
    tuned: Option<u32>,
    settled_at: Option<Instant>,
    metadata_checked_at: Option<Instant>,
}

const RETRY: Duration = Duration::from_secs(1);
const STOP_CHECKS: u32 = 500;
const STOP_CHECK: Duration = Duration::from_millis(10);
const DLL_PROCESS_DETACH: u32 = 0;
const DLL_PROCESS_ATTACH: u32 = 1;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static WORKERS: AtomicU32 = AtomicU32::new(0);
static RADIO: Mutex<Option<Radio>> = Mutex::new(None);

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
    folder::set_module(module);
    if vicehook::register(module, run) && !vicehook::on_keys(keys::on_key) {
        vicehook::log("this ViceHook has no key events: the menu and the skip keys need ViceHook 0.3.2 or later");
    }
}

fn unload(module: *mut c_void) {
    vicehook::off_keys(keys::on_key);
    if let Some(radio) = RADIO.try_lock().ok().and_then(|mut radio| radio.take()) {
        radio.leave();
    }
    larp::uninstall();
    player::wake();
    for _ in 0..STOP_CHECKS {
        if WORKERS.load(Ordering::SeqCst) == 0 {
            break;
        }
        std::thread::sleep(STOP_CHECK);
    }
    std::thread::sleep(5 * STOP_CHECK);
    vicehook::unregister(module);
}

extern "C" fn run() {
    let Some(base) = vicehook::game_base() else {
        vicehook::log("no game base from ViceHook: not started");
        return;
    };
    if !larp::install(base, Source { fill }) {
        return;
    }
    let jobs = stations::start();
    work(move || stations::run(&jobs, &SHUTDOWN));
    work(|| player::run(&SHUTDOWN));
    let mut keyboard = Keyboard::default();
    let mut menu = Menu::default();
    let mut shown = Shown::default();
    let mut last_shown: Option<Instant> = None;
    vicehook::log("ViceRadio Enhanced v2.0.3 VISE compatibility hotfix: adverts, loudness and performance enabled");
    while !SHUTDOWN.load(Ordering::SeqCst) {
        vicehook::wait(0);
        keyboard.update();
        menu.update(&keyboard);
        // Keep input and menu drawing frame-driven; station bookkeeping need not be.
        let key_pressed = !keyboard.pressed().is_empty();
        if key_pressed || last_shown.is_none_or(|at| at.elapsed() >= Duration::from_millis(100)) {
            let Ok(mut radio) = RADIO.lock() else {
                continue;
            };
            shown.update(radio.get_or_insert_default());
            last_shown = Some(Instant::now());
        }
        if !menu.is_open() && key_pressed {
            skip_songs(&keyboard, shown.tuned);
        }
    }
}

impl Shown {
    fn update(&mut self, radio: &mut Radio) {
        let changes = stations::changes();
        if !stations::loaded() {
            return;
        }
        let stations: Vec<_> = stations::all().into_iter().filter(|station| !station.state().songs.is_empty()).collect();
        if changes != self.changes {
            self.changes = changes;
            radio.show(stations.iter().map(|station| listing(station)).collect(), stations::config().volume);
            self.settled_at = None;
        }
        if radio.show_next_logo(&folder::logos()) {
            self.settled_at = None;
        }
        if !radio.settled() && self.settled_at.is_none_or(|at| at.elapsed() >= RETRY) {
            self.settled_at = Some(Instant::now());
            radio.settle();
        }
        // Check occasionally, not per frame, and never touch the audio stream.
        if self.metadata_checked_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(2)) {
            self.metadata_checked_at = Some(Instant::now());
            radio.verify_metadata();
        }
        let tuned = radio.tuned();
        if tuned != self.tuned {
            self.tuned = tuned;
            vicehook::log(&tuned.map_or("tuned out".into(), |hash| format!("tuned in to station {hash:08x}")));
        }
        if let Some(station) = stations.iter().find(|station| Some(station.hash) == tuned) {
            station.want();
            self.show_song(radio, station, true);
        }
        self.next = (self.next + 1) % stations.len().max(1);
        if let Some(station) = stations.get(self.next).filter(|station| Some(station.hash) != tuned) {
            self.show_song(radio, station, false);
        }
    }

    fn show_song(&mut self, radio: &Radio, station: &Station, heard: bool) {
        let mut state = station.state();
        let Some(slot) = state.playing(timetable::now()) else {
            return;
        };
        let Some(song) = state.songs.get(slot.song) else {
            return;
        };
        let name = menu::song_name(song);
        if self.songs.get(&station.hash) == Some(&name) || !radio.show_song(station.hash, &song.title, &song.artist) {
            return;
        }
        // Keep native wheel metadata, but suppress the extra ViceHook song toast.
        let _ = heard;
        self.songs.insert(station.hash, name);
    }
}

fn fill(hash: u32, stream: u32, samples: &mut [i16]) {
    let Some(station) = stations::find(hash) else {
        samples.fill(0);
        return;
    };
    station.want();
    station.fill(stream, samples);
}

fn skip_songs(keyboard: &Keyboard, tuned: Option<u32>) {
    let Some(station) = tuned.filter(|_| !keyboard.pressed().is_empty()).and_then(stations::find) else {
        return;
    };
    let config = stations::config();
    for key in keyboard.pressed() {
        if *key == config.next {
            stations::skip(&station, 1);
        }
        if *key == config.back {
            stations::skip(&station, -1);
        }
    }
}

fn listing(station: &Station) -> Listing {
    let state = station.state();
    Listing { hash: station.hash, name: state.name.clone(), logo: state.logo }
}

fn work(run: impl FnOnce() + Send + 'static) {
    WORKERS.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        run();
        WORKERS.fetch_sub(1, Ordering::SeqCst);
    });
}
