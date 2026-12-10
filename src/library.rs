use std::path::{Path, PathBuf};

use rubato::Resampler;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;

use crate::station::{CHANNELS, RATE};
use crate::vicehook;

pub struct Playlist {
    paths: Vec<PathBuf>,
    order: Vec<usize>,
    at: usize,
    seed: u64,
}

pub struct Decoder {
    pub title: String,
    pub artist: String,
    pub length: u64,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track: u32,
    resampler: Option<rubato::FftFixedIn<f32>>,
    pending: [Vec<f32>; CHANNELS],
}

const EXTENSIONS: [&str; 2] = ["flac", "mp3"];
const RESAMPLE_FRAMES: usize = 1024;
const RESAMPLE_PARTS: usize = 2;

pub fn scan(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = folders.to_vec();
    while let Some(folder) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            vicehook::log(&format!("cannot read folder {}", folder.display()));
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                pending.push(path);
            } else if is_song(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

impl Playlist {
    pub fn new(paths: Vec<PathBuf>, seed: u64) -> Playlist {
        let mut playlist = Playlist { paths, order: Vec::new(), at: 0, seed: seed | 1 };
        playlist.shuffle();
        playlist
    }

    pub fn back(&mut self, songs: usize) {
        self.at = self.at.saturating_sub(songs);
    }

    fn shuffle(&mut self) {
        self.order = (0..self.paths.len()).collect();
        for i in (1..self.order.len()).rev() {
            let j = (self.random() % (i as u64 + 1)) as usize;
            self.order.swap(i, j);
        }
        self.at = 0;
    }

    fn random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }
}

impl Iterator for Playlist {
    type Item = PathBuf;

    fn next(&mut self) -> Option<PathBuf> {
        if self.at >= self.order.len() {
            let last = self.order.last().copied();
            self.shuffle();
            if self.order.len() > 1 && self.order.first().copied() == last {
                self.order.swap(0, 1);
            }
        }
        let index = *self.order.get(self.at)?;
        self.at += 1;
        self.paths.get(index).cloned()
    }
}

impl Decoder {
    pub fn open(path: &Path) -> Option<Decoder> {
        let file = std::fs::File::open(path).ok()?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let mut probed = symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default()).ok()?;
        let track = probed.format.default_track()?.clone();
        let rate = track.codec_params.sample_rate.filter(|rate| *rate != 0)?;
        let length = track.codec_params.n_frames.map_or(0, |frames| frames * RATE / u64::from(rate));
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
        Some(Decoder { title, artist, length, format: probed.format, decoder, track: track.id, resampler, pending: Default::default() })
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
            if let Some(samples) = self.ready() {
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
    fn a_playlist_plays_every_song_once_before_repeating() {
        let paths: Vec<PathBuf> = (0..5).map(|i| PathBuf::from(format!("{i}.flac"))).collect();
        let mut playlist = Playlist::new(paths, 42);
        let mut first: Vec<PathBuf> = (0..5).map(|_| playlist.next().unwrap()).collect();
        first.sort();
        assert_eq!(first, playlist.paths);
    }

    #[test]
    fn going_back_replays_the_song_or_the_one_before() {
        let paths: Vec<PathBuf> = (0..5).map(|i| PathBuf::from(format!("{i}.flac"))).collect();
        let mut playlist = Playlist::new(paths, 7);
        let a = playlist.next().unwrap();
        let b = playlist.next().unwrap();
        playlist.back(1);
        assert_eq!(playlist.next().unwrap(), b);
        playlist.back(2);
        assert_eq!(playlist.next().unwrap(), a);
    }

    #[test]
    fn samples_keep_their_level_and_clip_instead_of_wrapping() {
        assert_eq!(interleave(&[0.5, 2.0], &[-1.0, -2.0]), [16384, i16::MIN, i16::MAX, i16::MIN]);
    }
}
