use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub folders: Vec<PathBuf>,
    pub volume: f32,
    pub next: u32,
    pub back: u32,
}

const VOLUME_MIN: f32 = -40.0;
const VOLUME_MAX: f32 = 10.0;
const PAGE_UP: u32 = 0x21;
const PAGE_DOWN: u32 = 0x22;
const KEYS: [(&str, u32); 12] = [
    ("pageup", PAGE_UP),
    ("pagedown", PAGE_DOWN),
    ("home", 0x24),
    ("end", 0x23),
    ("insert", 0x2D),
    ("delete", 0x2E),
    ("f5", 0x74),
    ("f6", 0x75),
    ("f7", 0x76),
    ("f8", 0x77),
    ("f9", 0x78),
    ("f10", 0x79),
];

pub fn parse(text: &str) -> (Config, Vec<String>) {
    let mut config = Config { folders: Vec::new(), volume: 0.0, next: PAGE_DOWN, back: PAGE_UP };
    let mut problems = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if !set(&mut config, line) {
            problems.push(format!("ignored \"{line}\""));
        }
    }
    (config, problems)
}

fn set(config: &mut Config, line: &str) -> bool {
    let Some((name, value)) = line.split_once('=').map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim())) else {
        return false;
    };
    match name.as_str() {
        "folder" if !value.is_empty() => config.folders.push(PathBuf::from(value)),
        "volume" => return volume(value).map(|volume| config.volume = volume).is_some(),
        "next" => return key(value).map(|key| config.next = key).is_some(),
        "back" => return key(value).map(|key| config.back = key).is_some(),
        _ => return false,
    }
    true
}

fn volume(value: &str) -> Option<f32> {
    value.parse().ok().filter(|volume: &f32| volume.is_finite()).map(|volume| volume.clamp(VOLUME_MIN, VOLUME_MAX))
}

fn key(value: &str) -> Option<u32> {
    let value = value.to_ascii_lowercase().replace([' ', '_', '-'], "");
    KEYS.iter().find(|(name, _)| *name == value).map(|(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_read_and_folders_repeat() {
        let (config, problems) = parse("\u{feff}# my music\nfolder = F:\\Music\nfolder=D:\\More\n\nvolume = -4.5\nnext = Page Down\nBack = F9\n");
        assert_eq!(config, Config { folders: vec![PathBuf::from("F:\\Music"), PathBuf::from("D:\\More")], volume: -4.5, next: PAGE_DOWN, back: 0x78 });
        assert!(problems.is_empty());
    }

    #[test]
    fn mistakes_are_reported_and_keep_the_defaults() {
        let (config, problems) = parse("next = banana\nvolume = nan\nfolder =\nfolders = F:\\Music\nhello");
        assert_eq!(config, parse("").0);
        assert_eq!(problems.len(), 5);
    }

    #[test]
    fn the_volume_stays_within_limits() {
        assert_eq!(parse("volume = 90").0.volume, VOLUME_MAX);
        assert_eq!(parse("volume = -90").0.volume, VOLUME_MIN);
    }
}
