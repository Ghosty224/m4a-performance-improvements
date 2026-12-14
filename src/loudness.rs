//! Per-track loudness measurements, performed only by the library worker.
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant, UNIX_EPOCH};
use ebur128::{EbuR128, Mode};
use crate::{folder, library::Decoder, stations, vicehook};

const CACHE: &str = "loudness-v1.tsv";
const PEAK_LIMIT_DB: f64 = -1.0;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp { bytes: u64, modified: u128 }
#[derive(Clone, Copy, Debug)]
struct Measurement { stamp: Stamp, lufs: f64, peak: f64 }
static MEASURED: std::sync::LazyLock<RwLock<HashMap<PathBuf, Measurement>>> =
    std::sync::LazyLock::new(|| RwLock::new(HashMap::new()));

fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some(Stamp { bytes: m.len(), modified: m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos() })
}
fn parse(line: &str) -> Option<(PathBuf, Measurement)> {
    let mut p = line.splitn(5, '\t');
    let stamp = Stamp { bytes: p.next()?.parse().ok()?, modified: p.next()?.parse().ok()? };
    let lufs: f64 = p.next()?.parse().ok()?;
    let peak: f64 = p.next()?.parse().ok()?;
    let path = p.next()?;
    if path.is_empty() || !lufs.is_finite() || !peak.is_finite() || peak <= 0.0 || peak > 16.0 { return None; }
    Some((PathBuf::from(path), Measurement { stamp, lufs, peak }))
}
fn gain_db(lufs: f64, peak: f64, target: f64, max_gain: f64) -> f64 {
    (target - lufs).min(max_gain).min(PEAK_LIMIT_DB - 20.0 * peak.log10())
}
fn cached(path: &Path, current: Stamp) -> Option<Measurement> {
    MEASURED.read().ok()?.get(path).copied().filter(|m| m.stamp == current)
}
/// Called once per decoder opening, never on the game thread.
pub fn gain(path: &Path) -> f32 {
    let config = stations::config();
    if !config.normalize_loudness { return 1.0; }
    let Some(m) = stamp(path).and_then(|s| cached(path, s)) else { return 1.0; };
    let db = gain_db(m.lufs, m.peak, config.target_lufs as f64, config.max_gain_db as f64);
    vicehook::log(&format!("loudness: applying {db:+.1} dB to {}", path.display()));
    10f64.powf(db / 20.0) as f32
}
pub fn apply(samples: &mut [i16], gain: f32) {
    if gain == 1.0 { return; }
    for s in samples { *s = (*s as f32 * gain).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16; }
}

#[derive(Default)]
pub struct Analyzer { queue: VecDeque<(PathBuf, u64)> }
impl Analyzer {
    pub fn new() -> Self {
        let path = folder::data().join(CACHE);
        let entries = std::fs::read_to_string(path).unwrap_or_default();
        if let Ok(mut cache) = MEASURED.write() { *cache = entries.lines().filter_map(parse).collect(); }
        Self::default()
    }
    /// The regular library load has finished; capture a list without keeping station locks.
    pub fn refresh(&mut self) {
        self.queue.clear();
        let mut seen = HashSet::new();
        for station in stations::mine() {
            let songs = station.state().songs.clone();
            for song in songs.iter() {
                if seen.insert(song.path.clone()) { self.queue.push_back((song.path.clone(), song.length)); }
            }
        }
    }
    /// Called on idle receive timeout only. Pending library jobs or shutdown cancel the scan.
    pub fn step(&mut self, cancel: &dyn Fn() -> bool) {
        if self.queue.is_empty() || cancel() || !stations::config().normalize_loudness { return; }
        // Bound cache lookups per idle interval; never decode more than one new track.
        for _ in 0..128 {
            if cancel() { return; }
            let Some((path, length)) = self.queue.pop_front() else { return; };
            let Some(before) = stamp(&path) else { continue; };
            if cached(&path, before).is_some() { continue; }
            let result = measure(&path, length, before, cancel);
            if cancel() { self.queue.push_front((path, length)); return; }
            if let Some(m) = result.filter(|_| stamp(&path) == Some(before)) {
                if let Ok(mut cache) = MEASURED.write() { cache.insert(path.clone(), m); }
                if let Some(text) = path.to_str().filter(|s| !s.contains(['\t', '\n', '\r'])) {
                    let line = format!("{}\t{}\t{}\t{}\t{}\n", m.stamp.bytes, m.stamp.modified, m.lufs, m.peak, text);
                    let result = std::fs::OpenOptions::new().create(true).append(true).open(folder::data().join(CACHE))
                        .and_then(|mut file| file.write_all(line.as_bytes()));
                    if let Err(e) = result { vicehook::log(&format!("loudness: cache write failed: {e}")); }
                }
                vicehook::log(&format!("loudness: {:.1} LUFS, {:.1} dBTP: {}", m.lufs, 20.0*m.peak.log10(), path.display()));
            } else {
                vicehook::log(&format!("loudness: no valid measurement: {}", path.display()));
            }
            return;
        }
    }
}
fn measure(path: &Path, expected: u64, stamp: Stamp, cancel: &dyn Fn() -> bool) -> Option<Measurement> {
    let decoder = Decoder::open(path, 0)?;
    let mut meter = EbuR128::new(2, 48_000, Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM).ok()?;
    let mut frames = 0u64;
    let mut slice = Instant::now();
    for samples in decoder {
        if cancel() { return None; }
        meter.add_frames_i16(&samples).ok()?;
        frames += (samples.len()/2) as u64;
        // A modest duty cycle to limit contention on CPU-bound game builds.
        if slice.elapsed() >= Duration::from_millis(12) {
            std::thread::sleep(Duration::from_millis(8));
            slice = Instant::now();
        }
    }
    if cancel() || frames < 19_200 || (expected > 96_000 && frames + 96_000 < expected.saturating_mul(9)/10) { return None; }
    let lufs = meter.loudness_global().ok()?;
    let peak = meter.true_peak(0).ok()?.max(meter.true_peak(1).ok()?);
    if !lufs.is_finite() || !peak.is_finite() || peak <= 0.0 || peak > 16.0 { return None; }
    Some(Measurement { stamp, lufs, peak })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn attenuation_and_boost() {
        assert_eq!(gain_db(-6., 1., -14., 6.), -8.);
        assert_eq!(gain_db(-22., 0.1, -14., 6.), 6.);
        assert_eq!(gain_db(-14., 0.5, -14., 6.), 0.);
        assert!((gain_db(-24., 1., -14., 6.) + 1.).abs() < 1e-8);
    }
    #[test] fn pcm_saturates_and_unity_is_exact() {
        let mut s = [i16::MIN, -100, 0, 100, i16::MAX];
        let original = s;
        apply(&mut s, 1.); assert_eq!(s, original);
        apply(&mut s, 2.); assert_eq!(s, [i16::MIN, -200, 0, 200, i16::MAX]);
    }
    #[test] fn bad_cache_lines_are_ignored() {
        assert!(parse("10\t22\t-14\t0.8\tF:\\Music\\a.m4a").is_some());
        assert!(parse("10\t22\tNaN\t0.8\ta").is_none());
        assert!(parse("10\t22\t-14\t0\ta").is_none());
        assert!(parse("broken").is_none());
    }
}
