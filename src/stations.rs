use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use crate::config::{self, Config, Entry, File, MY_RADIO};
use crate::library::Library;
use crate::station::Station;
use crate::timetable::{AdvertPlan, Clock, RATE, now};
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
static CONFIG_WRITE: Mutex<()> = Mutex::new(());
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
    // Run migration once on the library worker before processing the first load.
    // An existing file is not rewritten if all station keys are already present.
    save_config(|file| write_default(file), false);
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
    save_config(change, true)
}
fn save_config(change: impl FnOnce(&mut File), notify: bool) -> bool {
    let _guard = CONFIG_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = folder::plugin().join(CONFIG);
    let original = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            vicehook::log(&format!("cannot read {}: {error}", path.display()));
            if notify { vicehook::notify(&format!("ViceRadio cannot read {CONFIG}")); }
            return false;
        }
    };
    let mut file = File::new(&original);
    let before = file.text();
    change(&mut file);
    file.ensure_advert_defaults();
    let after = file.text();
    if after != before {
        let part = path.with_extension("part");
        if let Err(error) = std::fs::write(&part, after).and_then(|()| std::fs::rename(&part, &path)) {
            vicehook::log(&format!("cannot write {}: {error}", path.display()));
            if notify { vicehook::notify(&format!("ViceRadio cannot write {CONFIG}")); }
            return false;
        }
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
            let music = library.last_songs(&entry.folders);
            let ads = if entry.adverts { library.last_songs(&entry.advert_folders) } else { Vec::new() };
            set_songs(&station, entry, music, ads, memory);
        }
        stations.push(station);
    }
    keep(stations.clone());
    for (station, entry) in stations.iter().zip(&entries) {
        let songs = library.songs(&entry.folders, stop);
        let ads = if entry.adverts && !songs.is_empty() && !stop.load(Ordering::SeqCst) {
            library.songs(&entry.advert_folders, stop)
        } else { Vec::new() };
        if stop.load(Ordering::SeqCst) {
            return;
        }
        set_songs(station, entry, songs, ads, memory);
    }
    keep(stations);
    library.save(&folder::data().join(SONGS));
}

fn set_logo(station: &Station, entry: &Entry) {
    let logo = logo::prepare(entry.logo.as_deref(), &folder::logos());
    if let Some(key) = logo {
        if logo::make_pool(&folder::logos(), key).is_none() {
            vicehook::log(&format!("VISE_COMPAT: logo pool generation failed for {} ({key:016x})", entry.name));
        }
    } else {
        vicehook::log(&format!("VISE_COMPAT: logo preparation failed for {}", entry.name));
    }
    station.state().logo = logo;
}

fn set_songs(station: &Station, entry: &Entry, mut songs: Vec<library::Song>, mut ads: Vec<library::Song>, memory: &Memory) {
    // An advert directory should be separate from every music directory. Exclude
    // overlapping paths from the music list so ads never play as shuffled songs.
    let ad_paths: std::collections::HashSet<_> = ads.iter().map(|a| a.path.clone()).collect();
    songs.retain(|s| !ad_paths.contains(&s.path) && !entry.advert_folders.iter().any(|f| s.path.starts_with(f)));
    ads.retain(|a| a.length > 0);
    ads.sort_by(|a, b| a.path.cmp(&b.path));
    ads.dedup_by(|a, b| a.path == b.path);
    // Keep the generated schedule bounded, especially for tiny music libraries.
    ads.truncate(256);
    let music_count = songs.len();
    let plan = if entry.adverts && music_count != 0 && !ads.is_empty() {
        let every = if entry.advert_every_songs == 0 { 3 } else { entry.advert_every_songs };
        let per_break = if entry.adverts_per_break == 0 { 2 } else { entry.adverts_per_break };
        vicehook::log(&format!("commercial breaks: {}: {} ads, about every {} songs (up to {} ads)", entry.name, ads.len(), every, per_break));
        for ad in &mut ads { ad.artist = "Commercial break".into(); }
        songs.extend(ads);
        Some(AdvertPlan { music: music_count, every, per_break })
    } else {
        if entry.adverts { vicehook::log(&format!("commercial breaks: {}: no usable adverts or music; skipping breaks", entry.name)); }
        None
    };
    let mut state = station.state();
    if *state.songs == songs && state.advert_plan == plan {
        return;
    }
    vicehook::log(&format!("\"{}\": {} songs in {} folders", entry.name, songs.len(), entry.folders.len()));
    state.pack = Arc::new(share::pack(&songs));
    let clock = if state.songs.is_empty() { memory.clock(&entry.name) } else { state.clock() };
    state.set_programme(songs, u64::from(station.hash), clock, plan);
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
