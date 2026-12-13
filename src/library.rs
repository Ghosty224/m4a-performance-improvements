use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use rubato::Resampler;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::station::CHANNELS;
use crate::timetable::RATE;
use crate::vicehook;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub length: u64,
}

#[derive(Default)]
pub struct Library {
    known: HashMap<PathBuf, (Stamp, Song)>,
    changed: bool,
}

type Stamp = (u64, u64);

pub struct Decoder {
    title: String,
    artist: String,
    length: u64,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track: u32,
    rate: u64,
    unwanted: usize,
    resampler: Option<rubato::FftFixedIn<f32>>,
    pending: [Vec<f32>; CHANNELS],
}

const EXTENSIONS: [&str; 3] = ["flac", "mp3", "m4a"];
const RESAMPLE_FRAMES: usize = 1024;
const RESAMPLE_PARTS: usize = 2;

pub fn scan(folders: &[PathBuf], stop: &dyn Fn() -> bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut found, mut unreadable) = (Vec::new(), Vec::new());
    let mut pending = folders.to_vec();
    while let Some(folder) = pending.pop().filter(|_| !stop()) {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            unreadable.push(folder);
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && path.is_dir())) {
                pending.push(path);
            } else if is_song(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found.dedup();
    (found, unreadable)
}

impl Library {
    pub fn load(file: &Path) -> Library {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        Library { known: text.lines().filter_map(from_line).map(|(stamp, song)| (song.path.clone(), (stamp, song))).collect(), changed: false }
    }

    pub fn save(&mut self, file: &Path) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        let text: String = self.known.values().map(|(stamp, song)| to_line(*stamp, song)).collect();
        if let Err(error) = std::fs::write(file, text) {
            vicehook::log(&format!("cannot write {}: {error}", file.display()));
        }
    }

    pub fn last_songs(&self, folders: &[PathBuf]) -> Vec<Song> {
        let mut songs: Vec<Song> = self.known.values().map(|(_, song)| song).filter(|song| song.length != 0 && folders.iter().any(|folder| song.path.starts_with(folder))).cloned().collect();
        songs.sort_by(|a, b| a.path.cmp(&b.path));
        songs
    }

    pub fn songs(&mut self, folders: &[PathBuf], stop: &AtomicBool) -> Vec<Song> {
        let stopped = || stop.load(Ordering::SeqCst);
        let (found, unreadable) = scan(folders, &stopped);
        for folder in unreadable {
            vicehook::log(&format!("cannot read folder {}", folder.display()));
        }
        let mut songs = Vec::new();
        for path in found {
            if stopped() {
                break;
            }
            let song = self.song(path);
            if song.length != 0 {
                songs.push(song);
            }
        }
        songs
    }

    fn song(&mut self, path: PathBuf) -> Song {
        let stamp = stamp(&path).unwrap_or_default();
        if let Some((_, song)) = self.known.get(&path).filter(|(known, _)| *known == stamp) {
            return song.clone();
        }
        let song = match Decoder::open(&path, 0) {
            Some(mut decoder) => Song { length: decoder.length(), title: decoder.title, artist: decoder.artist, path: path.clone() },
            None => Song { path: path.clone(), ..Song::default() },
        };
        if song.length == 0 {
            vicehook::log(&format!("cannot play {}", path.display()));
        }
        self.known.insert(path, (stamp, song.clone()));
        self.changed = true;
        song
    }
}

impl Decoder {
    pub fn open(path: &Path, from: u64) -> Option<Decoder> {
        let file = std::fs::File::open(path).ok()?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let mut probed = symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default()).ok()?;
        let track = probed.format.default_track()?.clone();
        let rate = track.codec_params.sample_rate.filter(|rate| *rate != 0)?;
        let length = track.codec_params.n_frames.unwrap_or(0);
        let decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).ok()?;
        let resampler = if u64::from(rate) == RATE {
            None
        } else {
            Some(rubato::FftFixedIn::new(rate as usize, RATE as usize, RESAMPLE_FRAMES, RESAMPLE_PARTS, CHANNELS).ok()?)
        };
        let file_tags = probed.metadata.get().and_then(|metadata| metadata.current().cloned());
        let stream_tags = probed.format.metadata().current().cloned();
        let tag = |key| [&file_tags, &stream_tags].into_iter().flatten().find_map(|tags| tag_of(tags, key));
        let title = tag(StandardTagKey::TrackTitle).or_else(|| path.file_stem().map(|name| name.to_string_lossy().into_owned())).unwrap_or_default();
        let artist = tag(StandardTagKey::Artist).unwrap_or_default();
        let rate = u64::from(rate);
        let mut decoder =
            Decoder { title, artist, length, format: probed.format, decoder, track: track.id, rate, unwanted: 0, resampler, pending: Default::default() };
        decoder.seek(from);
        Some(decoder)
    }

    fn seek(&mut self, from: u64) {
        if from == 0 {
            return;
        }
        let time = Time::new(from / RATE, (from % RATE) as f64 / RATE as f64);
        let landed = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }).map_or(0, |to| to.actual_ts);
        self.decoder.reset();
        self.unwanted = from.saturating_sub(landed * RATE / self.rate) as usize * CHANNELS;
    }

    fn length(&mut self) -> u64 {
        if self.length == 0 {
            while let Ok(packet) = self.format.next_packet() {
                self.length += if packet.track_id() == self.track { packet.dur() } else { 0 };
            }
        }
        self.length * RATE / self.rate
    }

    fn ready(&mut self) -> Option<Vec<i16>> {
        let need = self.resampler.as_ref().map_or(1, |resampler| resampler.input_frames_next());
        if self.pending[0].len() < need {
            return None;
        }
        let Some(resampler) = &mut self.resampler else {
            let [left, right] = std::mem::take(&mut self.pending);
            return Some(interleave(&left, &right));
        };
        let input = self.pending.each_mut().map(|channel| channel.drain(..need).collect::<Vec<f32>>());
        let output = resampler.process(&input, None).ok()?;
        Some(interleave(&output[0], &output[1]))
    }
}

impl Iterator for Decoder {
    type Item = Vec<i16>;

    fn next(&mut self) -> Option<Vec<i16>> {
        loop {
            if let Some(mut samples) = self.ready() {
                let unwanted = self.unwanted.min(samples.len());
                self.unwanted -= unwanted;
                samples.drain(..unwanted);
                if samples.is_empty() {
                    continue;
                }
                return Some(samples);
            }
            let packet = self.format.next_packet().ok()?;
            if packet.track_id() != self.track {
                continue;
            }
            let Ok(decoded) = self.decoder.decode(&packet) else {
                continue;
            };
            let spec = *decoded.spec();
            let channels = spec.channels.count().max(1);
            let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buffer.copy_interleaved_ref(decoded);
            for frame in buffer.samples().chunks_exact(channels) {
                self.pending[0].push(frame[0]);
                self.pending[1].push(frame[1.min(channels - 1)]);
            }
        }
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(path).ok()?;
    let modified = file.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some((file.len(), modified.as_secs()))
}

fn to_line((size, modified): Stamp, song: &Song) -> String {
    let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
    format!("{size}\t{modified}\t{}\t{}\t{}\t{}\n", song.length, song.path.display(), clean(&song.title), clean(&song.artist))
}

fn from_line(line: &str) -> Option<(Stamp, Song)> {
    let mut parts = line.split('\t');
    let mut number = || parts.next()?.parse().ok();
    let (stamp, length) = ((number()?, number()?), number()?);
    let mut text = || parts.next().map(String::from);
    Some((stamp, Song { length, path: text()?.into(), title: text()?, artist: text()? }))
}

fn is_song(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

fn tag_of(tags: &MetadataRevision, key: StandardTagKey) -> Option<String> {
    tags.tags().iter().find(|tag| tag.std_key == Some(key)).map(|tag| tag.value.to_string()).filter(|text| !text.is_empty())
}

fn interleave(left: &[f32], right: &[f32]) -> Vec<i16> {
    left.iter().zip(right).flat_map(|(left, right)| [to_i16(*left), to_i16(*right)]).collect()
}

fn to_i16(value: f32) -> i16 {
    (value * 32768.0).round() as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_remembered_with_its_length_and_tags() {
        let song = Song { path: "F:\\Music\\a.flac".into(), title: "A\tB".into(), artist: "C".into(), length: 7 };
        assert_eq!(from_line(to_line((1, 2), &song).trim_end_matches('\n')), Some(((1, 2), Song { title: "A B".into(), ..song })));
        assert_eq!(from_line("broken"), None);
    }

    #[test]
    fn the_last_songs_of_a_station_are_the_playable_ones_in_its_folders_in_scan_order() {
        let song = |path: &str, length| Song { path: path.into(), length, ..Song::default() };
        let known = [song("F:\\Music\\b.mp3", 5), song("F:\\Other\\c.mp3", 5), song("F:\\Music\\x\\a.mp3", 5), song("F:\\Music\\d.mp3", 0), song("F:\\Musical\\e.mp3", 5)];
        let library = Library { known: known.into_iter().map(|song| (song.path.clone(), ((0, 0), song))).collect(), changed: false };
        let paths: Vec<PathBuf> = library.last_songs(&["F:\\Music".into()]).into_iter().map(|song| song.path).collect();
        assert_eq!(paths, [PathBuf::from("F:\\Music\\b.mp3"), PathBuf::from("F:\\Music\\x\\a.mp3")]);
    }

    #[test]
    fn samples_keep_their_level_and_clip_instead_of_wrapping() {
        assert_eq!(interleave(&[0.5, 2.0], &[-1.0, -2.0]), [16384, i16::MIN, i16::MAX, i16::MIN]);
    }
}

#[cfg(test)]
mod m4a_format_tests {
    use super::*;
    #[test]
    fn scanner_accepts_m4a_and_existing_formats() {
        for file in ["song.m4a", "song.M4A", "song.flac", "song.MP3"] {
            assert!(is_song(Path::new(file)), "{file}");
        }
        assert!(!is_song(Path::new("song.m4p")));
        assert!(!is_song(Path::new("song.txt")));
    }
}