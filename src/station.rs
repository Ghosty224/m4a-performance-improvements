use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey};
use symphonia::core::probe::Hint;

pub const RATE: u64 = 48_000;
pub const CHANNELS: usize = 2;

const AHEAD: u64 = 8 * RATE;
const BEHIND: u64 = 8 * RATE;
const RESTART_AFTER: u64 = 5 * RATE;
const DRIFT: u64 = RATE;
const FEED_DELAY: u64 = RATE / 4;
const READ_FROM: u64 = RATE / 5;
const IDLE: Duration = Duration::from_millis(1500);
const EXTENSIONS: [&str; 2] = ["flac", "mp3"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub number: u32,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub first: u64,
    pub offset: u64,
    pub frames: u64,
    pub length: u64,
}

#[derive(Default)]
pub struct Timeline {
    start: u64,
    samples: VecDeque<f32>,
    songs: VecDeque<Song>,
    cursors: Vec<(u32, u64, Instant)>,
}

pub struct Playlist {
    paths: Vec<PathBuf>,
    order: Vec<usize>,
    at: usize,
    seed: u64,
}

pub struct Station {
    pub timeline: Mutex<Timeline>,
    epoch: Instant,
    skip: AtomicI32,
    stop: AtomicBool,
    fed: AtomicBool,
    finished: AtomicBool,
}

impl Station {
    pub fn start(paths: Vec<PathBuf>) -> Arc<Station> {
        let station = Arc::new(Station { timeline: Mutex::new(Timeline::default()), epoch: Instant::now(), skip: AtomicI32::new(0), stop: AtomicBool::new(false), fed: AtomicBool::new(false), finished: AtomicBool::new(false) });
        let worker = Arc::clone(&station);
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0) ^ std::process::id() as u64;
        std::thread::spawn(move || {
            worker.run(Playlist::new(paths, seed));
            worker.finished.store(true, Ordering::SeqCst);
        });
        station
    }

    pub fn live(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64 * RATE / 1_000_000
    }

    pub fn skip(&self, direction: i32) {
        self.skip.store(direction.signum(), Ordering::SeqCst);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        for _ in 0..200 {
            if self.finished.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    pub fn now_playing(&self) -> Option<Song> {
        let live = self.live();
        let timeline = self.timeline.lock().ok()?;
        timeline.songs.iter().rev().find(|s| s.first <= live).cloned()
    }

    pub fn fed(&self) -> bool {
        self.fed.load(Ordering::SeqCst)
    }

    pub fn feed_begin(&self) {
        self.switch(true);
    }

    pub fn feed_end(&self) {
        self.switch(false);
    }

    pub fn feed(&self, pcm: &[i16]) -> bool {
        let chunk: Vec<f32> = pcm.iter().map(|s| f32::from(*s) / 32768.0).collect();
        let live = self.live();
        let Ok(mut timeline) = self.timeline.lock() else {
            return false;
        };
        self.fed() && timeline.feed(&chunk, live)
    }

    pub fn feed_song(&self, mut song: Song) {
        let live = self.live();
        let Ok(mut timeline) = self.timeline.lock() else {
            return;
        };
        if !self.fed() {
            return;
        }
        let end = timeline.end();
        song.first = if end > live { end } else { live + FEED_DELAY };
        timeline.begin(song);
    }

    pub fn read(&self, cursor: u64, frames: usize, put: impl FnMut(usize, f32, f32)) -> (u64, usize) {
        let live = self.live();
        let Ok(timeline) = self.timeline.lock() else {
            return (cursor, 0);
        };
        timeline.read(cursor, live, frames, put)
    }

    pub fn fill(&self, voice: u32, frames: usize, put: impl FnMut(usize, f32, f32)) {
        let live = self.live();
        let Ok(mut timeline) = self.timeline.lock() else {
            return;
        };
        timeline.fill(voice, live, frames, put);
    }

    fn switch(&self, fed: bool) {
        let live = self.live();
        let Ok(mut timeline) = self.timeline.lock() else {
            return;
        };
        if self.fed.swap(fed, Ordering::SeqCst) == fed {
            return;
        }
        self.skip.store(0, Ordering::SeqCst);
        timeline.cut(live);
        timeline.songs.clear();
    }

    fn write(&self, change: impl FnOnce(&mut Timeline)) -> bool {
        let Ok(mut timeline) = self.timeline.lock() else {
            return false;
        };
        if self.fed() {
            return false;
        }
        change(&mut timeline);
        true
    }

    fn run(&self, mut playlist: Playlist) {
        if playlist.is_empty() {
            crate::vicehook::log("no music found in the configured folders");
            return;
        }
        let mut next_first = self.live();
        let mut number = 0;
        while !self.stop.load(Ordering::SeqCst) {
            if self.fed() {
                std::thread::sleep(Duration::from_millis(100));
                next_first = self.live();
                continue;
            }
            let Some(path) = playlist.next() else {
                return;
            };
            number += 1;
            next_first = next_first.max(self.live());
            match self.play(number, &path, next_first) {
                Played::Ended(end) => next_first = end,
                Played::Skipped(direction, at) => {
                    if direction < 0 {
                        playlist.back(self.started_long_ago(at));
                    }
                    next_first = at;
                }
                Played::Failed => {
                    crate::vicehook::log(&format!("cannot play {}", path.display()));
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    fn started_long_ago(&self, at: u64) -> bool {
        let Ok(timeline) = self.timeline.lock() else {
            return false;
        };
        timeline.songs.back().is_some_and(|s| at.saturating_sub(s.first) > RESTART_AFTER)
    }

    fn play(&self, number: u32, path: &Path, first: u64) -> Played {
        let Some(mut decoder) = Decoder::open(path) else {
            return Played::Failed;
        };
        let song = Song { number, path: path.to_path_buf(), title: decoder.title.clone(), artist: decoder.artist.clone(), first, length: decoder.length, ..Song::default() };
        if !self.write(|t| t.begin(song)) {
            return Played::Ended(self.live());
        }
        let mut written = 0u64;
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return Played::Ended(first + written);
            }
            if self.fed() {
                return Played::Ended(self.live());
            }
            let direction = self.skip.swap(0, Ordering::SeqCst);
            if direction != 0 {
                let at = self.live();
                self.write(|t| t.cut(at));
                return Played::Skipped(direction, at);
            }
            let live = self.live();
            if first + written > live + AHEAD {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let Some(chunk) = decoder.next() else {
                self.write(|t| t.finish(first + written));
                return if written == 0 { Played::Failed } else { Played::Ended(first + written) };
            };
            written += (chunk.len() / CHANNELS) as u64;
            self.write(|t| t.push(&chunk, live));
        }
    }
}

enum Played {
    Ended(u64),
    Skipped(i32, u64),
    Failed,
}

impl Timeline {
    fn end(&self) -> u64 {
        self.start + (self.samples.len() / CHANNELS) as u64
    }

    fn feed(&mut self, chunk: &[f32], live: u64) -> bool {
        let end = self.end();
        if end > live + AHEAD {
            return false;
        }
        if end < live {
            if self.samples.is_empty() {
                self.start = live + FEED_DELAY;
            } else {
                self.samples.extend(std::iter::repeat_n(0.0, (live + FEED_DELAY - end) as usize * CHANNELS));
            }
        }
        self.push(chunk, live);
        true
    }

    fn read(&self, cursor: u64, live: u64, frames: usize, mut put: impl FnMut(usize, f32, f32)) -> (u64, usize) {
        let cursor = if cursor == 0 || cursor < self.start { self.start.max(live.saturating_sub(READ_FROM)) } else { cursor };
        let count = live.min(self.end()).saturating_sub(cursor).min(frames as u64) as usize;
        for frame in 0..count {
            let i = (cursor - self.start) as usize * CHANNELS + frame * CHANNELS;
            put(frame, self.samples[i], self.samples[i + 1]);
        }
        (cursor + count as u64, count)
    }

    fn begin(&mut self, song: Song) {
        let end = self.end();
        if song.first > end {
            self.samples.extend(std::iter::repeat_n(0.0, (song.first - end) as usize * CHANNELS));
        }
        self.cut(song.first);
        self.songs.push_back(song);
    }

    fn push(&mut self, chunk: &[f32], live: u64) {
        self.samples.extend(chunk.iter().copied());
        if let Some(song) = self.songs.back_mut() {
            song.frames += (chunk.len() / CHANNELS) as u64;
        }
        let keep_from = live.saturating_sub(BEHIND);
        if keep_from > self.start {
            let drop = ((keep_from - self.start) as usize * CHANNELS).min(self.samples.len());
            self.samples.drain(..drop);
            self.start += (drop / CHANNELS) as u64;
        }
        while self.songs.len() > 2 && self.songs.get(1).is_some_and(|s| s.first + s.frames < keep_from) {
            self.songs.pop_front();
        }
    }

    fn finish(&mut self, end: u64) {
        if let Some(song) = self.songs.back_mut() {
            song.frames = end.saturating_sub(song.first);
        }
    }

    fn cut(&mut self, at: u64) {
        let keep = (at.saturating_sub(self.start) as usize * CHANNELS).min(self.samples.len());
        self.samples.truncate(keep);
        self.songs.retain(|s| s.first < at);
        if let Some(song) = self.songs.back_mut() {
            song.frames = song.frames.min(at - song.first);
        }
    }

    fn fill(&mut self, voice: u32, live: u64, frames: usize, mut put: impl FnMut(usize, f32, f32)) {
        let frames = frames as u64;
        let now = Instant::now();
        self.cursors.retain(|c| now.duration_since(c.2) < IDLE);
        let cursor = match self.cursors.iter_mut().find(|c| c.0 == voice) {
            Some(c) if c.1.abs_diff(live) < DRIFT => {
                let at = c.1;
                c.1 += frames;
                c.2 = now;
                at
            }
            Some(c) => {
                *c = (voice, live + frames, now);
                live
            }
            None => {
                self.cursors.push((voice, live + frames, now));
                live
            }
        };
        for frame in 0..frames {
            let at = cursor + frame;
            let index = at.checked_sub(self.start).map(|i| i as usize * CHANNELS);
            let (left, right) = match index {
                Some(i) if i + 1 < self.samples.len() => (self.samples[i], self.samples[i + 1]),
                _ => (0.0, 0.0),
            };
            put(frame as usize, left, right);
        }
    }
}

impl Playlist {
    pub fn scan(folders: &[PathBuf]) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending: Vec<PathBuf> = folders.to_vec();
        while let Some(dir) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                crate::vicehook::log(&format!("cannot read folder {}", dir.display()));
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())) {
                    found.push(path);
                }
            }
        }
        found.sort();
        found
    }

    pub fn new(paths: Vec<PathBuf>, seed: u64) -> Playlist {
        let mut playlist = Playlist { paths, order: Vec::new(), at: 0, seed: seed | 1 };
        playlist.shuffle();
        playlist
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn next(&mut self) -> Option<PathBuf> {
        if self.paths.is_empty() {
            return None;
        }
        if self.at >= self.order.len() {
            let last = self.order.last().copied();
            self.shuffle();
            if self.order.len() > 1 && self.order.first().copied() == last {
                self.order.swap(0, 1);
            }
        }
        let index = self.order[self.at];
        self.at += 1;
        Some(self.paths[index].clone())
    }

    pub fn back(&mut self, restart: bool) {
        let steps = if restart { 1 } else { 2 };
        self.at = self.at.saturating_sub(steps);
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

struct Decoder {
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track: u32,
    resampler: Option<rubato::FftFixedIn<f32>>,
    pending: [Vec<f32>; 2],
    length: u64,
    title: String,
    artist: String,
}

impl Decoder {
    fn open(path: &Path) -> Option<Decoder> {
        let file = std::fs::File::open(path).ok()?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let mut probed = symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default()).ok()?;
        let track = probed.format.default_track()?.clone();
        let rate = track.codec_params.sample_rate? as usize;
        let length = track.codec_params.n_frames.map_or(0, |n| n * RATE / rate as u64);
        let decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).ok()?;
        let mut title = String::new();
        let mut artist = String::new();
        let mut read_tags = |tags: &[symphonia::core::meta::Tag]| {
            for tag in tags {
                match tag.std_key {
                    Some(StandardTagKey::TrackTitle) if title.is_empty() => title = tag.value.to_string(),
                    Some(StandardTagKey::Artist) if artist.is_empty() => artist = tag.value.to_string(),
                    _ => {}
                }
            }
        };
        if let Some(meta) = probed.metadata.get().as_ref().and_then(|m| m.current()) {
            read_tags(meta.tags());
        }
        if let Some(meta) = probed.format.metadata().current() {
            read_tags(meta.tags());
        }
        if title.is_empty() {
            title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        }
        let resampler = (rate as u64 != RATE).then(|| rubato::FftFixedIn::new(rate, RATE as usize, 1024, 2, CHANNELS).ok()).flatten();
        if rate as u64 != RATE && resampler.is_none() {
            return None;
        }
        Some(Decoder { format: probed.format, decoder, track: track.id, resampler, pending: [Vec::new(), Vec::new()], length, title, artist })
    }

    fn next(&mut self) -> Option<Vec<f32>> {
        loop {
            if let Some(out) = self.resampled() {
                return Some(out);
            }
            let packet = loop {
                let packet = self.format.next_packet().ok()?;
                if packet.track_id() == self.track {
                    break packet;
                }
            };
            let Ok(decoded) = self.decoder.decode(&packet) else {
                continue;
            };
            let spec = *decoded.spec();
            let channels = spec.channels.count().max(1);
            let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buffer.copy_interleaved_ref(decoded);
            for frame in buffer.samples().chunks_exact(channels) {
                self.pending[0].push(frame[0]);
                self.pending[1].push(frame[if channels > 1 { 1 } else { 0 }]);
            }
            if self.resampler.is_none() {
                let out = interleave(&self.pending[0], &self.pending[1]);
                self.pending = [Vec::new(), Vec::new()];
                return Some(out);
            }
        }
    }

    fn resampled(&mut self) -> Option<Vec<f32>> {
        let resampler = self.resampler.as_mut()?;
        use rubato::Resampler;
        let need = resampler.input_frames_next();
        if self.pending[0].len() < need {
            return None;
        }
        let input: Vec<Vec<f32>> = self.pending.iter_mut().map(|c| c.drain(..need).collect()).collect();
        let output = resampler.process(&input, None).ok()?;
        Some(interleave(&output[0], &output[1]))
    }
}

fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(timeline: &mut Timeline, voice: u32, live: u64, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        timeline.fill(voice, live, frames, |f, l, r| {
            out[f * 2] = l;
            out[f * 2 + 1] = r;
        });
        out
    }

    fn ramp(from: u64, frames: u64) -> Vec<f32> {
        (from..from + frames).flat_map(|f| [f as f32, -(f as f32)]).collect()
    }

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
        playlist.back(true);
        assert_eq!(playlist.next().unwrap(), b);
        playlist.back(false);
        assert_eq!(playlist.next().unwrap(), a);
    }

    #[test]
    fn each_voice_reads_on_from_where_it_joined_the_live_station() {
        let mut timeline = Timeline::default();
        timeline.begin(Song { first: 0, ..Song::default() });
        timeline.push(&ramp(0, 10_000), 0);
        assert_eq!(read(&mut timeline, 1, 100, 4), vec![100.0, -100.0, 101.0, -101.0, 102.0, -102.0, 103.0, -103.0]);
        assert_eq!(read(&mut timeline, 1, 110, 2), vec![104.0, -104.0, 105.0, -105.0]);
        assert_eq!(read(&mut timeline, 2, 500, 1), vec![500.0, -500.0]);
    }

    #[test]
    fn a_voice_far_from_live_jumps_back_to_live() {
        let mut timeline = Timeline::default();
        timeline.begin(Song { first: 0, ..Song::default() });
        timeline.push(&ramp(0, 3 * RATE), 0);
        read(&mut timeline, 1, 10, 1);
        assert_eq!(read(&mut timeline, 1, 10 + 2 * RATE, 1)[0], (10 + 2 * RATE) as f32);
    }

    #[test]
    fn the_host_reads_up_to_live_and_a_late_cursor_jumps_ahead() {
        let mut timeline = Timeline::default();
        timeline.begin(Song { first: 0, ..Song::default() });
        timeline.push(&ramp(0, 2 * RATE), 0);
        let mut got = Vec::new();
        let (cursor, count) = timeline.read(0, RATE, 100_000, |_, l, _| got.push(l));
        assert_eq!((cursor, count), (RATE, READ_FROM as usize));
        assert_eq!(got[0], (RATE - READ_FROM) as f32);
        assert_eq!(timeline.read(cursor, RATE, 10, |_, _, _| {}).1, 0);
    }

    #[test]
    fn fed_audio_plays_shortly_after_it_arrives() {
        let mut timeline = Timeline::default();
        timeline.feed(&ramp(0, 100), 1000);
        assert_eq!(read(&mut timeline, 1, 1000 + FEED_DELAY, 2), vec![0.0, -0.0, 1.0, -1.0]);
        timeline.feed(&ramp(100, 10), 1000 + FEED_DELAY + 50);
        assert_eq!(timeline.end(), 1000 + FEED_DELAY + 110);
    }

    #[test]
    fn a_skip_cuts_the_song_at_the_live_point() {
        let mut timeline = Timeline::default();
        timeline.begin(Song { number: 1, first: 0, ..Song::default() });
        timeline.push(&ramp(0, 1000), 0);
        timeline.cut(400);
        timeline.begin(Song { number: 2, first: 400, ..Song::default() });
        timeline.push(&vec![9.0; 20], 400);
        assert_eq!(read(&mut timeline, 1, 398, 2), vec![398.0, -398.0, 399.0, -399.0]);
        assert_eq!(read(&mut timeline, 1, 400, 2), vec![9.0; 4]);
        assert_eq!(timeline.songs.iter().map(|s| (s.number, s.frames)).collect::<Vec<_>>(), vec![(1, 400), (2, 10)]);
    }

    fn station() -> Station {
        Station { timeline: Mutex::new(Timeline::default()), epoch: Instant::now() - Duration::from_secs(60), skip: AtomicI32::new(0), stop: AtomicBool::new(false), fed: AtomicBool::new(false), finished: AtomicBool::new(false) }
    }

    fn fed(number: u32, offset: u64) -> Song {
        Song { number, offset, title: format!("host song {number}"), ..Song::default() }
    }

    #[test]
    fn what_the_host_sends_right_after_the_feed_begins_is_kept() {
        let guest = station();
        let live = guest.live();
        assert!(guest.write(|t| {
            t.begin(Song { number: 9, first: live, ..Song::default() });
            t.push(&ramp(0, AHEAD), live);
        }));
        guest.feed_begin();
        guest.feed_song(fed(1, 30 * RATE));
        assert!(guest.feed(&[100; 960]));
        assert!(!guest.write(|t| t.push(&[0.5; 960], live)));
        let timeline = guest.timeline.lock().unwrap();
        assert_eq!(timeline.songs.iter().map(|s| (s.number, s.offset, s.frames)).collect::<Vec<_>>(), vec![(1, 30 * RATE, 480)]);
        assert!(timeline.songs[0].first < live + RATE);
    }

    #[test]
    fn a_song_change_in_the_feed_adds_no_silence() {
        let guest = station();
        guest.feed_begin();
        guest.feed_song(fed(1, 0));
        assert!(guest.feed(&[100; 9600]));
        let end = guest.timeline.lock().unwrap().end();
        guest.feed_song(fed(2, 0));
        assert!(guest.feed(&[200; 960]));
        let timeline = guest.timeline.lock().unwrap();
        assert_eq!((timeline.songs[1].first, timeline.end()), (end, end + 480));
    }

    #[test]
    fn a_full_or_ended_feed_takes_nothing() {
        let guest = station();
        assert!(!guest.feed(&[1; 960]));
        guest.feed_begin();
        assert!(guest.feed(&vec![1; (AHEAD + RATE) as usize * CHANNELS]));
        assert!(!guest.feed(&[1; 960]));
        guest.feed_end();
        assert!(!guest.feed(&[1; 960]));
        assert_eq!(guest.now_playing(), None);
    }
}
