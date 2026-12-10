use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub folders: Vec<PathBuf>,
    pub volume: f32,
    pub next: u32,
    pub back: u32,
}

const PAGE_UP: u32 = 0x21;
const PAGE_DOWN: u32 = 0x22;
const VOLUME: std::ops::RangeInclusive<f32> = -40.0..=10.0;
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

pub fn parse(text: &str) -> Config {
    let pairs: Vec<(String, String)> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with(['#', ';']))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let folders = pairs.iter().filter(|(key, value)| key == "folder" && !value.is_empty()).map(|(_, value)| PathBuf::from(value)).collect();
    let key = |name: &str, fallback: u32| pairs.iter().rev().find(|(k, _)| k == name).and_then(|(_, v)| key_code(v)).unwrap_or(fallback);
    let volume = pairs.iter().rev().find(|(k, _)| k == "volume").and_then(|(_, v)| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(*VOLUME.start(), *VOLUME.end());
    Config { folders, volume, next: key("next", PAGE_DOWN), back: key("back", PAGE_UP) }
}

fn key_code(name: &str) -> Option<u32> {
    let name = name.to_ascii_lowercase().replace([' ', '_', '-'], "");
    KEYS.iter().find(|(k, _)| *k == name).map(|(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_repeat_and_keys_default_to_page_down_and_up() {
        let c = parse("# my music\nfolder = F:\\Music\nfolder=D:\\More\n");
        assert_eq!(c.folders, vec![PathBuf::from("F:\\Music"), PathBuf::from("D:\\More")]);
        assert_eq!((c.next, c.back), (PAGE_DOWN, PAGE_UP));
    }

    #[test]
    fn the_volume_is_a_level_in_db_kept_within_limits() {
        assert_eq!(parse("").volume, 0.0);
        assert_eq!(parse("volume = -4.5").volume, -4.5);
        assert_eq!(parse("volume = 90").volume, 10.0);
        assert_eq!(parse("volume = loud").volume, 0.0);
        assert_eq!(parse("volume = nan").volume, 0.0);
    }

    #[test]
    fn keys_are_named_loosely_and_unknown_names_fall_back() {
        let c = parse("next = Page Down\nback = F9\n");
        assert_eq!((c.next, c.back), (PAGE_DOWN, 0x78));
        assert_eq!(parse("next = banana").next, PAGE_DOWN);
    }
}
