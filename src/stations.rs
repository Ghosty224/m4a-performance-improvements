use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use crate::config::{self, Config, Entry, File, MY_RADIO};
use crate::library::Library;
use crate::station::Station;
use crate::timetable::{Clock, RATE, now};
use crate::{folder, larp, library, logo, share, vicehook};

pub enum Job {
    Load,
    Save,
    Count(PathBuf),
    Logo(u64),
}

#[derive(Default)]
struct Memory {
    player: String,
    clocks: Vec<(String, i64)>,
}

pub const MAX: usize = 100;
const CONFIG: &str = "viceradio.ini";
const SONGS: &str = "songs.tsv";
const MEMORY: &str = "memory.tsv";
const PLAYER: &str = "player";
const CLOCK: &str = "clock";
const STOP_CHECK: Duration = Duration::from_millis(200);

static MINE: RwLock<Vec<Arc<Station>>> = RwLock::new(Vec::new());
static FRIENDS: RwLock<Vec<Arc<Station>>> = RwLock::new(Vec::new());
static CONFIG_NOW: RwLock<Option<Arc<Config>>> = RwLock::new(None);
static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
static CHANGES: AtomicU32 = AtomicU32::new(1);
static SHARED_CHANGES: AtomicU32 = AtomicU32::new(1);
static WAITING: AtomicU32 = AtomicU32::new(0);
static LOADED: AtomicBool = AtomicBool::new(false);
static COUNTED: Mutex<Option<(PathBuf, usize)>> = Mutex::new(None);

pub fn start() -> Receiver<Job> {
    let (sender, receiver) = channel();
    JOBS.get_or_init(|| sender);
    ask(Job::Load);
    receiver
}

pub fn run(jobs: &Receiver<Job>, stop: &AtomicBool) {
    for folder in [folder::data(), folder::logos()] {
        let _ = std::fs::create_dir_all(folder);
    }
    let mut library = Library::load(&folder::data().join(SONGS));
    let mut loudness = crate::loudness::Analyzer::new();
    let mut memory = Memory::load(&folder::data().join(MEMORY));
    while !stop.load(Ordering::SeqCst) {
        let job = match jobs.recv_timeout(STOP_CHECK) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                loudness.step(&|| stop.load(Ordering::SeqCst) || WAITING.load(Ordering::SeqCst) != 0);
                continue;
            },
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match job {
            Job::Load => {
                load(&mut library, &memory, stop);
                if !stop.load(Ordering::SeqCst) { loudness.refresh(); }
            },
            Job::Save => memory.save(),
            Job::Count(path) => count(path, stop),
            Job::Logo(key) => {
                logo::make_pool(&folder::logos(), key);
            }
        }
        WAITING.fetch_sub(1, Ordering::SeqCst);
    }
    library.save(&folder::data().join(SONGS));
}

pub fn ask(job: Job) {
    if let Some(jobs) = JOBS.get() {
        WAITING.fetch_add(1, Ordering::SeqCst);
        let _ = jobs.send(job);
    }
}

pub fn loaded() -> bool {
    LOADED.load(Ordering::SeqCst)
}

pub fn busy() -> bool {
    WAITING.load(Ordering::SeqCst) != 0
}

pub fn edit(change: impl FnOnce(&mut File)) {
    if write_config(change) {
        ask(Job::Load);
    }
}

pub fn set(name: &str, value: &str) {
    write_config(|file| file.set(name, value));
    changed();
}

fn write_config(change: impl FnOnce(&mut File)) -> bool {
    let path = folder::plugin().join(CONFIG);
    let mut file = File::new(&std::fs::read_to_string(&path).unwrap_or_default());
    change(&mut file);
    let part = path.with_extension("part");
    if let Err(error) = std::fs::write(&part, file.text()).and_then(|()| std::fs::rename(&part, &path)) {
        vicehook::log(&format!("cannot write {}: {error}", path.display()));
        vicehook::notify(&format!("ViceRadio cannot write {CONFIG}"));
        return false;
    }
    keep_config(read_config().0);
    true
}

pub fn rename(old: &str, new: &str) {
    if let Some(station) = mine().into_iter().find(|station| station.name() == old) {
        station.state().name = new.to_string();
    }
    edit(|file| {
        write_default(file);
        file.rename(old, new);
    });
    ask(Job::Save);
}

pub fn add(name: &str, folder: &Path) {
    let default_plays = mine().iter().any(|station| config::same(&station.name(), MY_RADIO) && !station.state().songs.is_empty());
    edit(|file| {
        if default_plays {
            write_default(file);
        }
        file.add_station(name, folder);
    });
}

pub fn add_folder(station: &str, folder: &Path) {
    edit(|file| {
        write_default(file);
        file.add_folder(station, folder);
    });
}

pub fn all() -> Vec<Arc<Station>> {
    let friends = FRIENDS.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    mine().into_iter().chain(friends.iter().cloned()).take(MAX).collect()
}

pub fn mine() -> Vec<Arc<Station>> {
    MINE.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

pub fn find(hash: u32) -> Option<Arc<Station>> {
    all().into_iter().find(|station| station.hash == hash)
}

pub fn set_friends(friends: Vec<Arc<Station>>) {
    *FRIENDS.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = friends;
    CHANGES.fetch_add(1, Ordering::SeqCst);
}

pub fn friends() -> Vec<Arc<Station>> {
    FRIENDS.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

pub fn changes() -> u32 {
    CHANGES.load(Ordering::SeqCst)
}

pub fn shared_changes() -> u32 {
    SHARED_CHANGES.load(Ordering::SeqCst)
}

pub fn changed() {
    SHARED_CHANGES.fetch_add(1, Ordering::SeqCst);
    CHANGES.fetch_add(1, Ordering::SeqCst);
}

pub fn skip(station: &Station, direction: i32) {
    if !station.mine {
        return;
    }
    station.skip(direction);
    changed();
    ask(Job::Save);
}

pub fn config() -> Arc<Config> {
    CONFIG_NOW.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone().unwrap_or_default()
}

pub fn counted(folder: &Path) -> Option<usize> {
    let counted = COUNTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    counted.as_ref().filter(|(known, _)| known == folder).map(|(_, songs)| *songs)
}

pub fn windows_music() -> PathBuf {
    std::env::var("USERPROFILE").map(|home| PathBuf::from(home).join("Music")).unwrap_or_default()
}

fn write_default(file: &mut File) {
    if !file.config().0.has_music() {
        file.add_folder(MY_RADIO, &windows_music());
    }
}

fn count(folder: PathBuf, stop: &AtomicBool) {
    let given_up = || stop.load(Ordering::SeqCst) || WAITING.load(Ordering::SeqCst) > 1;
    let songs = library::scan(std::slice::from_ref(&folder), &given_up).0.len();
    if !given_up() {
        *COUNTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((folder, songs));
    }
}

fn load(library: &mut Library, memory: &Memory, stop: &AtomicBool) {
    let (config, problems) = read_config();
    for problem in problems {
        vicehook::log(&format!("{CONFIG}: {problem}"));
    }
    if config.stations.len() > MAX {
        vicehook::log(&format!("{CONFIG}: {} stations, only the first {MAX} are used", config.stations.len()));
    }
    keep_config(config.clone());
    let before = mine();
    let entries: Vec<&Entry> = config.stations.iter().take(MAX).collect();
    let mut stations = Vec::new();
    for entry in &entries {
        let station = before.iter().find(|station| station.name() == entry.name).cloned();
        let station = station.unwrap_or_else(|| Arc::new(Station::new(larp::name_hash(&format!("{}{}", memory.player, entry.name)), true, &entry.name)));
        set_logo(&station, entry);
        if station.state().songs.is_empty() {
            set_songs(&station, entry, library.last_songs(&entry.folders), memory);
        }
        stations.push(station);
    }
    keep(stations.clone());
    for (station, entry) in stations.iter().zip(&entries) {
        let songs = library.songs(&entry.folders, stop);
        if stop.load(Ordering::SeqCst) {
            return;
        }
        set_songs(station, entry, songs, memory);
    }
    keep(stations);
    library.save(&folder::data().join(SONGS));
}

fn set_logo(station: &Station, entry: &Entry) {
    let logo = logo::prepare(entry.logo.as_deref(), &folder::logos());
    if let Some(key) = logo {
        logo::make_pool(&folder::logos(), key);
    }
    station.state().logo = logo;
}

fn set_songs(station: &Station, entry: &Entry, songs: Vec<library::Song>, memory: &Memory) {
    let mut state = station.state();
    if *state.songs == songs {
        return;
    }
    vicehook::log(&format!("\"{}\": {} songs in {} folders", entry.name, songs.len(), entry.folders.len()));
    state.pack = Arc::new(share::pack(&songs));
    let clock = if state.songs.is_empty() { memory.clock(&entry.name) } else { state.clock() };
    state.set_songs(songs, u64::from(station.hash), clock);
}

fn keep(stations: Vec<Arc<Station>>) {
    *MINE.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = stations;
    LOADED.store(true, Ordering::SeqCst);
    changed();
}

fn keep_config(config: Config) {
    *CONFIG_NOW.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(config));
}

fn read_config() -> (Config, Vec<String>) {
    let text = std::fs::read_to_string(folder::plugin().join(CONFIG)).unwrap_or_default();
    let (mut config, problems) = File::new(&text).config();
    if !config.has_music() {
        config.play(windows_music());
    }
    (config, problems)
}

impl Memory {
    fn load(file: &Path) -> Memory {
        let mut memory = Memory::default();
        for line in std::fs::read_to_string(file).unwrap_or_default().lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                [PLAYER, player] => memory.player = player.to_string(),
                [CLOCK, ahead, name] => memory.clocks.extend(ahead.parse().map(|ahead| (name.to_string(), ahead))),
                _ => {}
            }
        }
        if memory.player.is_empty() {
            let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
            memory.player = format!("{:016x}", logo::hash(format!("{time}{}", std::process::id()).as_bytes()));
            memory.write();
        }
        memory
    }

    fn save(&mut self) {
        for station in mine() {
            let state = station.state();
            let ahead = state.clock().ahead;
            self.clocks.retain(|(name, _)| *name != state.name);
            if ahead != 0 {
                self.clocks.push((state.name.clone(), ahead));
            }
        }
        self.write();
    }

    fn write(&self) {
        let clocks = self.clocks.iter().map(|(name, ahead)| format!("{CLOCK}\t{ahead}\t{name}\n"));
        let text: String = std::iter::once(format!("{PLAYER}\t{}\n", self.player)).chain(clocks).collect();
        let _ = std::fs::write(folder::data().join(MEMORY), text);
    }

    fn clock(&self, name: &str) -> Clock {
        let ahead = self.clocks.iter().find(|(known, _)| known == name).map_or(0, |(_, ahead)| *ahead);
        Clock { ahead, before: ahead, since: now().saturating_sub(RATE) }
    }
}
