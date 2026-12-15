use std::path::{Path, PathBuf};

use crate::keys;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub volume: f32,
    pub normalize_loudness: bool,
    pub target_lufs: f32,
    pub max_gain_db: f32,
    pub next: u32,
    pub back: u32,
    pub menu: u32,
    pub share: bool,
    pub stations: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub logo: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub adverts: bool,
    pub advert_folders: Vec<PathBuf>,
    pub advert_every_songs: usize,
    pub adverts_per_break: usize,
}

impl Default for Entry {
    fn default() -> Self {
        Self { name: String::new(), logo: None, folders: Vec::new(), adverts: false,
            advert_folders: Vec::new(), advert_every_songs: 3, adverts_per_break: 2 }
    }
}

pub struct File {
    lines: Vec<String>,
    ending: &'static str,
}

pub const MY_RADIO: &str = "My Radio";
pub const VOLUME_MIN: f32 = -40.0;
pub const VOLUME_MAX: f32 = 10.0;
pub const NAME_MAX: usize = 40;
const BOM: char = '\u{feff}';
const COMMENTS: [char; 2] = ['#', ';'];

impl Default for Config {
    fn default() -> Config {
        Config { volume: 0.0, normalize_loudness: true, target_lufs: -14.0, max_gain_db: 6.0, next: keys::PAGE_DOWN, back: keys::PAGE_UP, menu: keys::HOME, share: true, stations: Vec::new() }
    }
}

impl Config {
    pub fn has_music(&self) -> bool {
        self.stations.iter().any(|station| !station.folders.is_empty())
    }

    pub fn play(&mut self, folder: PathBuf) {
        self.station(MY_RADIO).folders.push(folder);
    }

    fn station(&mut self, name: &str) -> &mut Entry {
        let at = self.stations.iter().position(|station| same(&station.name, name)).unwrap_or_else(|| {
            let at = if same(name, MY_RADIO) { 0 } else { self.stations.len() };
            self.stations.insert(at, Entry { name: name.to_string(), ..Entry::default() });
            at
        });
        &mut self.stations[at]
    }

    fn set(&mut self, station: &str, name: &str, value: &str) -> Option<()> {
        match name {
            "folder" if !value.is_empty() => self.station(station).folders.push(PathBuf::from(value)),
            "adverts" => self.station(station).adverts = yes_or_no(value)?,
            "advert_folder" => {
                if !value.is_empty() { self.station(station).advert_folders.push(PathBuf::from(value)); }
            },
            "advert_every_songs" => self.station(station).advert_every_songs = value.parse::<usize>().ok()?.clamp(1, 20),
            "adverts_per_break" => self.station(station).adverts_per_break = value.parse::<usize>().ok()?.clamp(1, 4),
            "logo" if !value.is_empty() => self.station(station).logo = Some(PathBuf::from(value)),
            "volume" => self.volume = volume(value)?,
            "normalize_loudness" => self.normalize_loudness = yes_or_no(value)?,
            "target_lufs" => self.target_lufs = value.parse::<f32>().ok().filter(|v| v.is_finite())?.clamp(-24.0, -8.0),
            "max_gain_db" => self.max_gain_db = value.parse::<f32>().ok().filter(|v| v.is_finite())?.clamp(0.0, 12.0),
            "next" => self.next = keys::code(value)?,
            "back" => self.back = keys::code(value)?,
            "menu" => self.menu = keys::code(value)?,
            "share" => self.share = yes_or_no(value)?,
            _ => return None,
        }
        Some(())
    }
}

impl File {
    pub fn new(text: &str) -> File {
        File { lines: text.lines().map(String::from).collect(), ending: if text.contains("\r\n") { "\r\n" } else { "\n" } }
    }

    pub fn text(&self) -> String {
        self.lines.iter().flat_map(|line| [line.as_str(), self.ending]).collect()
    }

    pub fn config(&self) -> (Config, Vec<String>) {
        let mut config = Config::default();
        let mut problems = Vec::new();
        let mut station = MY_RADIO.to_string();
        for line in self.lines.iter().map(|line| line.trim_start_matches(BOM).trim()) {
            if line.is_empty() || line.starts_with(COMMENTS) {
                continue;
            }
            if let Some(name) = header(line) {
                station = name.to_string();
                config.station(name);
                continue;
            }
            if setting(line).and_then(|(name, value)| config.set(&station, &name, value)).is_none() {
                problems.push(format!("ignored \"{line}\""));
            }
        }
        (config, problems)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        let line = format!("{name} = {value}");
        if let Some(at) = self.lines.iter().rposition(|line| setting(line).is_some_and(|(known, _)| known == name)) {
            self.lines[at] = line;
            return;
        }
        let at = self.lines.iter().position(|line| header(line).is_some()).unwrap_or(self.lines.len());
        self.lines.insert(after_text(&self.lines[..at]), line);
    }

    pub fn add_station(&mut self, name: &str, folder: &Path) {
        if self.lines.last().is_some_and(|line| !line.trim().is_empty()) {
            self.lines.push(String::new());
        }
        self.lines.extend([format!("[{name}]"), folder_line(folder)]);
    }

    pub fn remove_station(&mut self, name: &str) {
        let of_station = self.of_station(name);
        let mut at = 0;
        self.lines.retain(|line| {
            let removed = of_station[at] && (header(line).is_some() || is_of_station(line));
            at += 1;
            !removed
        });
    }

    pub fn rename(&mut self, old: &str, new: &str) {
        let section = format!("[{new}]");
        let headers: Vec<usize> = (0..self.lines.len()).filter(|at| header(&self.lines[*at]).is_some_and(|name| same(name, old))).collect();
        for at in &headers {
            self.lines[*at].clone_from(&section);
        }
        if !same(old, MY_RADIO) {
            return;
        }
        let first_header = self.lines.iter().position(|line| header(line).is_some()).unwrap_or(self.lines.len());
        let (own, mut kept): (Vec<String>, Vec<String>) = self.lines.drain(..first_header).partition(|line| is_of_station(line));
        if !own.is_empty() || headers.is_empty() {
            kept.truncate(after_text(&kept));
            if !kept.is_empty() {
                kept.push(String::new());
            }
            kept.push(section);
            kept.extend(own);
            if !self.lines.is_empty() {
                kept.push(String::new());
            }
        }
        self.lines.splice(0..0, kept);
    }

    pub fn add_folder(&mut self, station: &str, folder: &Path) {
        self.insert(station, folder_line(folder));
    }

    pub fn remove_folder(&mut self, station: &str, folder: &Path) {
        self.remove(station, |name, value| name == "folder" && Path::new(value) == folder);
    }

    // Only append absent keys; never replace a user's existing values or paths.
    pub fn ensure_advert_defaults(&mut self) {
        let (config, _) = self.config();
        for entry in config.stations {
            for (key, value) in [("adverts", "no"), ("advert_folder", ""),
                ("advert_every_songs", "3"), ("adverts_per_break", "2")] {
                let present = self.lines.iter().zip(self.of_station(&entry.name)).any(|(line, inside)|
                    inside && setting(line).is_some_and(|(name, _)| name == key));
                if !present { self.insert(&entry.name, format!("{key} = {value}")); }
            }
        }
    }
    pub fn set_station_advert(&mut self, station: &str, key: &str, value: &str) {
        if !matches!(key, "adverts" | "advert_every_songs" | "adverts_per_break") { return; }
        self.remove(station, |name, _| name == key);
        self.insert(station, format!("{key} = {value}"));
    }
    pub fn add_advert_folder(&mut self, station: &str, folder: &Path) {
        if folder.as_os_str().is_empty() { return; }
        self.remove(station, |name, value| name == "advert_folder" && (value.is_empty() || Path::new(value) == folder));
        self.insert(station, format!("advert_folder = {}", folder.display()));
    }
    pub fn remove_advert_folder(&mut self, station: &str, folder: &Path) {
        self.remove(station, |name, value| name == "advert_folder" && Path::new(value) == folder);
    }
    pub fn set_logo(&mut self, station: &str, logo: Option<&Path>) {
        self.remove(station, |name, _| name == "logo");
        if let Some(logo) = logo {
            self.insert(station, format!("logo = {}", logo.display()));
        }
    }

    fn insert(&mut self, station: &str, line: String) {
        let of_station = self.of_station(station);
        let last = (0..self.lines.len()).rev().find(|at| of_station[*at] && (header(&self.lines[*at]).is_some() || is_of_station(&self.lines[*at])));
        if last.is_none() && !same(station, MY_RADIO) {
            return;
        }
        let top = self.lines.iter().position(|line| header(line).is_some()).unwrap_or(self.lines.len());
        self.lines.insert(last.map_or_else(|| after_text(&self.lines[..top]), |at| at + 1), line);
    }

    fn remove(&mut self, station: &str, matches: impl Fn(&str, &str) -> bool) {
        let of_station = self.of_station(station);
        let mut at = 0;
        self.lines.retain(|line| {
            let removed = of_station[at] && setting(line).is_some_and(|(name, value)| matches(&name, value));
            at += 1;
            !removed
        });
    }

    fn of_station(&self, name: &str) -> Vec<bool> {
        let mut inside = same(name, MY_RADIO);
        let within = |line: &String| {
            if let Some(found) = header(line) {
                inside = same(found, name);
            }
            inside
        };
        self.lines.iter().map(within).collect()
    }
}

pub fn clean_name(name: &str) -> String {
    name.chars().filter(|letter| !letter.is_control() && !"[]".contains(*letter)).take(NAME_MAX).collect::<String>().trim().to_string()
}

pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn folder_line(folder: &Path) -> String {
    format!("folder = {}", folder.display())
}

fn is_of_station(line: &str) -> bool {
    setting(line).is_some_and(|(name, _)| matches!(name.as_str(), "folder" | "logo" | "adverts" | "advert_folder" | "advert_every_songs" | "adverts_per_break"))
}

fn after_text(lines: &[String]) -> usize {
    lines.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |at| at + 1)
}

fn header(line: &str) -> Option<&str> {
    let name = line.trim_start_matches(BOM).trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    (!name.is_empty()).then_some(name)
}

fn setting(line: &str) -> Option<(String, &str)> {
    let line = line.trim_start_matches(BOM).trim();
    let (name, value) = line.split_once('=').filter(|_| !line.starts_with(COMMENTS))?;
    Some((name.trim().to_ascii_lowercase(), value.trim()))
}

fn volume(value: &str) -> Option<f32> {
    value.parse().ok().filter(|volume: &f32| volume.is_finite()).map(|volume| volume.clamp(VOLUME_MIN, VOLUME_MAX))
}

fn yes_or_no(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "yes" | "true" | "on" | "1" => Some(true),
        "no" | "false" | "off" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# my music\nfolder = F:\\Music\nvolume = -4.5\n\n[Night Drive]\n# for the night\nlogo = F:\\night.png\nfolder = F:\\Synthwave\nfolder = F:\\Wave\n";

    fn entry(name: &str, logo: Option<&str>, folders: &[&str]) -> Entry {
        Entry { name: name.into(), logo: logo.map(PathBuf::from), folders: folders.iter().map(PathBuf::from).collect(), ..Entry::default() }
    }

    fn after(change: impl FnOnce(&mut File)) -> (String, Config) {
        let mut file = File::new(TEXT);
        change(&mut file);
        let (config, problems) = file.config();
        assert!(problems.is_empty(), "{problems:?}");
        (file.text(), config)
    }

    #[test]
    fn advert_defaults_are_idempotent_and_preserve_existing_values() {
        let mut file = File::new("# keep me\r\nvolume = -2\r\nfolder = Music\r\n[Personal FM]\r\nfolder = Other\r\nadverts = yes\r\nadvert_folder = Ads\r\nadvert_every_songs = 7\r\n");
        file.ensure_advert_defaults();
        let text = file.text();
        assert!(text.contains("# keep me\r\n"));
        assert!(!text.replace("\r\n", "").contains('\n'));
        file.ensure_advert_defaults();
        assert_eq!(file.text(), text);
        let (cfg, errors) = file.config();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(cfg.stations.len(), 2);
        assert!(!cfg.stations[0].adverts);
        assert_eq!(cfg.stations[0].advert_every_songs, 3);
        assert!(cfg.stations[0].advert_folders.is_empty());
        assert!(cfg.stations[1].adverts);
        assert_eq!(cfg.stations[1].advert_every_songs, 7);
        assert_eq!(cfg.stations[1].adverts_per_break, 2);
        assert_eq!(cfg.stations[1].advert_folders, [PathBuf::from("Ads")]);
    }
    #[test]
    fn menu_advert_edits_are_station_specific_and_keep_blank_placeholder() {
        let mut file = File::new("[One]\nfolder = Music\n[Two]\nfolder = Music2\n");
        file.ensure_advert_defaults();
        file.add_advert_folder("One", Path::new("Ads"));
        file.add_advert_folder("One", Path::new("Ads"));
        file.set_station_advert("One", "adverts", "yes");
        file.set_station_advert("One", "advert_every_songs", "5");
        file.set_station_advert("One", "adverts_per_break", "3");
        let (cfg, errors) = file.config();
        assert!(errors.is_empty());
        assert_eq!(cfg.stations[0].advert_folders, [PathBuf::from("Ads")]);
        assert!(cfg.stations[0].adverts);
        assert_eq!((cfg.stations[0].advert_every_songs, cfg.stations[0].adverts_per_break), (5, 3));
        assert!(!cfg.stations[1].adverts);
        assert_eq!(cfg.stations[1].advert_every_songs, 3);
        file.remove_advert_folder("One", Path::new("Ads"));
        file.ensure_advert_defaults();
        assert!(file.config().0.stations[0].advert_folders.is_empty());
        assert_eq!(file.text().matches("advert_folder = ").count(), 2);
        file.rename("One", "Renamed");
        file.remove_station("Renamed");
        assert_eq!(file.config().0.stations.len(), 1);
        assert_eq!(file.text().matches("adverts = ").count(), 1);
    }
    #[test]
    fn adverts_are_station_specific() {
        let (config, errors) = File::new("[Personal FM]\nfolder = Music\nadverts = yes\nadvert_folder = Ads\nadvert_every_songs = 3\nadverts_per_break = 2\n[Other]\nfolder = More").config();
        assert!(errors.is_empty());
        let first = &config.stations[0];
        assert!(first.adverts);
        assert_eq!(first.advert_folders, [PathBuf::from("Ads")]);
        assert_eq!((first.advert_every_songs, first.adverts_per_break), (3, 2));
        assert!(!config.stations[1].adverts);
    }
    #[test]
    fn stations_and_settings_are_read() {
        let (text, config) = after(|_| {});
        assert_eq!(text, TEXT);
        assert_eq!(config.volume, -4.5);
        assert_eq!(config.stations, [entry("My Radio", None, &["F:\\Music"]), entry("Night Drive", Some("F:\\night.png"), &["F:\\Synthwave", "F:\\Wave"])]);
    }

    #[test]
    fn a_file_of_the_first_versions_still_works() {
        let (config, problems) = File::new("\u{feff}folder = F:\\Music\r\nfolder=D:\\More\r\nnext = Page Down\r\nBack = F9\r\n").config();
        assert!(problems.is_empty());
        assert_eq!((config.next, config.back), (keys::PAGE_DOWN, 0x78));
        assert_eq!(config.stations, [entry("My Radio", None, &["F:\\Music", "D:\\More"])]);
    }

    #[test]
    fn mistakes_are_reported_and_keep_the_defaults() {
        let (config, problems) = File::new("next = banana\nvolume = nan\nfolder =\nfolders = F:\\Music\nhello\nshare = maybe").config();
        assert_eq!(config, Config::default());
        assert_eq!(problems.len(), 6);
    }

    #[test]
    fn the_volume_stays_within_limits() {
        assert_eq!(File::new("volume = 90").config().0.volume, VOLUME_MAX);
        assert_eq!(File::new("volume = -90").config().0.volume, VOLUME_MIN);
    }

    #[test]
    fn a_setting_is_changed_in_place_or_added_before_the_stations() {
        let (text, config) = after(|file| {
            file.set("volume", "3");
            file.set("share", "no");
        });
        assert_eq!((config.volume, config.share), (3.0, false));
        assert!(text.contains("volume = 3\nshare = no\n\n[Night Drive]"));
        assert_eq!(config.stations.len(), 2);
    }

    #[test]
    fn folders_and_logos_go_to_their_station() {
        let (text, config) = after(|file| {
            file.add_folder("My Radio", Path::new("F:\\More"));
            file.add_folder("night drive", Path::new("F:\\Dusk"));
            file.remove_folder("Night Drive", Path::new("F:\\Wave"));
            file.set_logo("My Radio", Some(Path::new("F:\\me.png")));
            file.set_logo("Night Drive", None);
        });
        assert_eq!(config.stations, [entry("My Radio", Some("F:\\me.png"), &["F:\\Music", "F:\\More"]), entry("Night Drive", None, &["F:\\Synthwave", "F:\\Dusk"])]);
        assert!(text.contains("# my music") && text.contains("# for the night"));
    }

    #[test]
    fn a_station_is_added_renamed_and_removed() {
        let (_, config) = after(|file| {
            file.add_station("Piano", Path::new("F:\\Piano"));
            file.rename("Night Drive", "Dusk");
            file.rename("My Radio", "Everything");
            file.remove_station("Piano");
        });
        assert_eq!(config.volume, -4.5);
        assert_eq!(config.stations, [entry("Everything", None, &["F:\\Music"]), entry("Dusk", Some("F:\\night.png"), &["F:\\Synthwave", "F:\\Wave"])]);
        assert_eq!(after(|file| file.remove_station("My Radio")).1.stations.len(), 1);
    }

    #[test]
    fn my_radio_can_start_from_an_empty_file() {
        let mut file = File::new("");
        file.set_logo(MY_RADIO, Some(Path::new("F:\\me.png")));
        file.add_folder(MY_RADIO, Path::new("F:\\Music"));
        file.rename(MY_RADIO, "Mine");
        assert_eq!(file.config().0.stations, [entry("Mine", Some("F:\\me.png"), &["F:\\Music"])]);
        assert_eq!(clean_name("  a[b]\n c "), "ab c");
    }
}

#[cfg(test)]
mod loudness_config_tests {
    use super::*;
    #[test]
    fn reads_and_clamps_loudness_settings() {
        let (c, errors) = File::new("normalize_loudness = no\ntarget_lufs = -18\nmax_gain_db = 99").config();
        assert!(errors.is_empty());
        assert!(!c.normalize_loudness);
        assert_eq!(c.target_lufs, -18.0);
        assert_eq!(c.max_gain_db, 12.0);
        assert_eq!(Config::default().target_lufs, -14.0);
    }
}
