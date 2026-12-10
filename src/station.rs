use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::library::{Decoder, Playlist};
use crate::vicehook;

pub struct Station {
    timeline: Mutex<Timeline>,
    epoch: Instant,
    skip: AtomicI32,
    stop: AtomicBool,
    fed: AtomicBool,
    finished: AtomicBool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub number: u32,
    pub title: String,
    pub artist: String,
    pub first: u64,
    pub offset: u64,
    pub frames: u64,
    pub length: u64,
}

#[derive(Default)]
struct Timeline {
    start: u64,
    samples: VecDeque<i16>,
    songs: VecDeque<Song>,
    listener: Option<(u32, u64)>,
}

enum Played {
    Ended(u64),
    Skipped { at: u64, back: usize },
    Failed,
}

pub const RATE: u64 = 48_000;
pub const CHANNELS: usize = 2;

const AHEAD: u64 = 8 * RATE;
const BEHIND: u64 = 8 * RATE;
const RESTART_AFTER: u64 = 5 * RATE;
const DRIFT: u64 = RATE;
const LEAD: u64 = RATE / 10;
const FEED_DELAY: u64 = RATE / 4;
const READ_FROM: u64 = RATE / 5;

impl Station {
    pub fn start(paths: Vec<PathBuf>) -> Arc<Station> {
        let station = Arc::new(Station::at(Instant::now()));
        let worker = Arc::clone(&station);
        let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_nanos() as u64) ^ u64::from(std::process::id());
        std::thread::spawn(move || {
            worker.run(Playlist::new(paths, seed));
            worker.finished.store(true, Ordering::SeqCst);
        });
        station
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

    pub fn skip(&self, direction: i32) {
        self.skip.store(direction.signum(), Ordering::SeqCst);
    }

    pub fn live(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64 * RATE / 1_000_000
    }

    pub fn now_playing(&self) -> Option<Song> {
        let live = self.live();
        let timeline = self.timeline.lock().ok()?;
        timeline.songs.iter().rev().find(|song| song.first <= live).cloned()
    }

    pub fn fill(&self, stream: u32, out: &mut [i16]) {
        let live = self.live();
        let Ok(mut timeline) = self.timeline.lock() else {
            out.fill(0);
            return;
        };
        timeline.fill(stream, live, out);
    }

    pub fn read(&self, cursor: u64, out: &mut [i16]) -> (u64, usize) {
        let live = self.live();
        let Ok(timeline) = self.timeline.lock() else {
            return (cursor, 0);
        };
        timeline.read(cursor, live, out)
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

    pub fn feed(&self, samples: &[i16]) -> bool {
        let live = self.live();
        let Ok(mut timeline) = self.timeline.lock() else {
            return false;
        };
        self.fed() && timeline.feed(samples, live)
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

    fn at(epoch: Instant) -> Station {
        Station {
            timeline: Mutex::default(),
            epoch,
            skip: AtomicI32::new(0),
            stop: AtomicBool::new(false),
            fed: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        }
    }

    fn run(&self, mut playlist: Playlist) {
        let mut next = self.live();
        let mut number = 0;
        while !self.stop.load(Ordering::SeqCst) {
            if self.fed() {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let Some(path) = playlist.next() else {
                vicehook::log("no music found in the configured folders");
                return;
            };
            number += 1;
            next = next.max(self.live());
            match self.play(number, &path, next) {
                Played::Ended(at) => next = at,
                Played::Skipped { at, back } => {
                    playlist.back(back);
                    next = at;
                }
                Played::Failed => {
                    vicehook::log(&format!("cannot play {}", path.display()));
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    fn play(&self, number: u32, path: &Path, first: u64) -> Played {
        let Some(mut decoder) = Decoder::open(path) else {
            return Played::Failed;
        };
        let song = Song { number, title: decoder.title.clone(), artist: decoder.artist.clone(), first, length: decoder.length, ..Song::default() };
        self.write(|timeline| timeline.begin(song));
        let mut end = first;
        loop {
            if self.stop.load(Ordering::SeqCst) || self.fed() {
                return Played::Ended(self.live());
            }
            let live = self.live();
            let direction = self.skip.swap(0, Ordering::SeqCst);
            if direction != 0 {
                let mut heard = first;
                self.write(|timeline| {
                    timeline.cut(live);
                    heard = timeline.songs.back().map_or(first, |song| song.first);
                });
                return Played::Skipped { at: live, back: songs_back(direction, live.saturating_sub(heard), first >= live) };
            }
            if end > live + AHEAD {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let Some(samples) = decoder.next() else {
                return if end == first { Played::Failed } else { Played::Ended(end) };
            };
            end += (samples.len() / CHANNELS) as u64;
            self.write(|timeline| timeline.push(&samples, live));
        }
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
}

impl Timeline {
    fn begin(&mut self, song: Song) {
        self.silence_until(song.first);
        self.cut(song.first);
        self.songs.push_back(song);
    }

    fn push(&mut self, samples: &[i16], live: u64) {
        self.samples.extend(samples);
        if let Some(song) = self.songs.back_mut() {
            song.frames += (samples.len() / CHANNELS) as u64;
        }
        let keep_from = live.saturating_sub(BEHIND);
        let old = self.index(keep_from);
        self.samples.drain(..old);
        self.start += (old / CHANNELS) as u64;
        while self.songs.len() > 2 && self.songs.get(1).is_some_and(|song| song.first + song.frames < keep_from) {
            self.songs.pop_front();
        }
    }

    fn cut(&mut self, at: u64) {
        self.samples.truncate(self.index(at));
        self.songs.retain(|song| song.first < at);
        if let Some(song) = self.songs.back_mut() {
            song.frames = song.frames.min(at - song.first);
        }
    }

    fn feed(&mut self, samples: &[i16], live: u64) -> bool {
        if self.end() > live + AHEAD {
            return false;
        }
        if self.end() < live {
            self.silence_until(live + FEED_DELAY);
        }
        self.push(samples, live);
        true
    }

    fn fill(&mut self, stream: u32, live: u64, out: &mut [i16]) {
        let frames = (out.len() / CHANNELS) as u64;
        let in_step = live.saturating_sub(DRIFT)..live + LEAD;
        let from = self.listener.filter(|(listener, at)| *listener == stream && in_step.contains(at)).map_or(live.saturating_sub(frames), |(_, at)| at);
        self.listener = Some((stream, from + frames));
        out.fill(0);
        let early = self.start.saturating_sub(from).min(frames);
        self.copy(from + early, &mut out[early as usize * CHANNELS..]);
    }

    fn read(&self, cursor: u64, live: u64, out: &mut [i16]) -> (u64, usize) {
        let cursor = if cursor == 0 || cursor < self.start { self.start.max(live.saturating_sub(READ_FROM)) } else { cursor };
        let count = live.min(self.end()).saturating_sub(cursor).min((out.len() / CHANNELS) as u64) as usize;
        self.copy(cursor, &mut out[..count * CHANNELS]);
        (cursor + count as u64, count)
    }

    fn copy(&self, from: u64, out: &mut [i16]) {
        for (sample, kept) in out.iter_mut().zip(self.samples.range(self.index(from)..)) {
            *sample = *kept;
        }
    }

    fn silence_until(&mut self, at: u64) {
        if self.samples.is_empty() {
            self.start = at;
        }
        let missing = at.saturating_sub(self.end()) as usize * CHANNELS;
        self.samples.extend(std::iter::repeat_n(0, missing));
    }

    fn end(&self) -> u64 {
        self.start + (self.samples.len() / CHANNELS) as u64
    }

    fn index(&self, at: u64) -> usize {
        (at.saturating_sub(self.start) as usize * CHANNELS).min(self.samples.len())
    }
}

fn songs_back(direction: i32, heard_for: u64, next_is_ready: bool) -> usize {
    let back = match direction {
        1.. => 0,
        _ if heard_for > RESTART_AFTER => 1,
        _ => 2,
    };
    back + usize::from(next_is_ready)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = RATE as usize * CHANNELS;

    fn ramp(from: i16, frames: i16) -> Vec<i16> {
        (from..from + frames).flat_map(|frame| [frame, -frame]).collect()
    }

    fn playing(samples: &[i16]) -> Timeline {
        let mut timeline = Timeline::default();
        timeline.begin(Song { number: 1, ..Song::default() });
        timeline.push(samples, 0);
        timeline
    }

    fn fill(timeline: &mut Timeline, stream: u32, live: u64, frames: usize) -> Vec<i16> {
        let mut out = vec![7; frames * CHANNELS];
        timeline.fill(stream, live, &mut out);
        out
    }

    fn guest() -> Station {
        Station::at(Instant::now() - Duration::from_secs(60))
    }

    fn host_song(number: u32, offset: u64) -> Song {
        Song { number, offset, title: format!("host song {number}"), ..Song::default() }
    }

    #[test]
    fn a_new_stream_joins_live_and_then_reads_on_without_gaps() {
        let mut timeline = playing(&ramp(0, 10_000));
        assert_eq!(fill(&mut timeline, 1, 100, 2), [98, -98, 99, -99]);
        assert_eq!(fill(&mut timeline, 1, 110, 2), [100, -100, 101, -101]);
        assert_eq!(fill(&mut timeline, 2, 500, 1), [499, -499]);
    }

    #[test]
    fn a_stream_far_from_live_jumps_back_to_live() {
        let mut timeline = playing(&[vec![1; 2 * SECOND], vec![2; SECOND]].concat());
        assert_eq!(fill(&mut timeline, 1, 10, 1), [1, 1]);
        assert_eq!(fill(&mut timeline, 1, 10 + 2 * RATE, 1), [2, 2]);
    }

    #[test]
    fn a_stream_outside_the_kept_audio_gets_silence() {
        let mut timeline = Timeline::default();
        timeline.begin(Song { first: 100, ..Song::default() });
        timeline.push(&[5; 4], 100);
        assert_eq!(fill(&mut timeline, 1, 103, 4), [0, 0, 5, 5, 5, 5, 0, 0]);
    }

    #[test]
    fn the_host_reads_up_to_live_and_a_late_cursor_jumps_ahead() {
        let timeline = playing(&vec![3; 2 * SECOND]);
        let mut out = vec![0; 2 * SECOND];
        let (cursor, count) = timeline.read(0, RATE, &mut out);
        assert_eq!((cursor, count), (RATE, READ_FROM as usize));
        assert_eq!((out[count * CHANNELS - 1], out[count * CHANNELS]), (3, 0));
        assert_eq!(timeline.read(cursor, RATE, &mut out).1, 0);
    }

    #[test]
    fn a_skip_cuts_the_song_at_the_live_point() {
        let mut timeline = playing(&ramp(0, 1000));
        timeline.cut(400);
        timeline.begin(Song { number: 2, first: 400, ..Song::default() });
        timeline.push(&[9; 20], 400);
        assert_eq!(fill(&mut timeline, 1, 401, 2), [399, -399, 9, 9]);
        assert_eq!(timeline.songs.iter().map(|song| (song.number, song.frames)).collect::<Vec<_>>(), [(1, 400), (2, 10)]);
    }

    #[test]
    fn a_skip_counts_from_the_song_heard_even_when_the_next_one_is_ready() {
        let long = RESTART_AFTER + 1;
        assert_eq!([songs_back(1, long, false), songs_back(-1, long, false), songs_back(-1, 0, false)], [0, 1, 2]);
        assert_eq!([songs_back(1, long, true), songs_back(-1, long, true), songs_back(-1, 0, true)], [1, 2, 3]);
    }

    #[test]
    fn fed_audio_plays_shortly_after_it_arrives() {
        let mut timeline = Timeline::default();
        timeline.feed(&ramp(1, 100), 1000);
        assert_eq!(fill(&mut timeline, 1, 1002 + FEED_DELAY, 2), [1, -1, 2, -2]);
        timeline.feed(&ramp(101, 10), 1050 + FEED_DELAY);
        assert_eq!(timeline.end(), 1110 + FEED_DELAY);
    }

    #[test]
    fn a_player_that_buffers_ahead_never_outruns_the_feed() {
        let step = RATE / 50;
        let buffered = RATE / 2;
        let mut timeline = Timeline::default();
        let mut heard = Vec::new();
        for tick in 0..200 {
            let live = 10 * RATE + tick * step;
            assert!(timeline.feed(&vec![1; step as usize * CHANNELS], live));
            let frames = if tick == 50 { buffered } else { step };
            if tick >= 50 {
                heard.extend(fill(&mut timeline, 1, live, frames as usize));
            }
        }
        assert!(heard.iter().all(|sample| *sample == 1));
    }

    #[test]
    fn what_the_host_sends_right_after_the_feed_begins_is_kept() {
        let guest = guest();
        let live = guest.live();
        assert!(guest.write(|timeline| {
            timeline.begin(Song { number: 9, first: live, ..Song::default() });
            timeline.push(&vec![1; AHEAD as usize * CHANNELS], live);
        }));
        guest.feed_begin();
        guest.feed_song(host_song(1, 30 * RATE));
        assert!(guest.feed(&[100; 960]));
        assert!(!guest.write(|timeline| timeline.push(&[5; 960], live)));
        let timeline = guest.timeline.lock().unwrap();
        assert_eq!(timeline.songs.iter().map(|song| (song.number, song.offset, song.frames)).collect::<Vec<_>>(), [(1, 30 * RATE, 480)]);
        assert!(timeline.songs[0].first < live + RATE);
    }

    #[test]
    fn a_song_change_in_the_feed_adds_no_silence() {
        let guest = guest();
        guest.feed_begin();
        guest.feed_song(host_song(1, 0));
        assert!(guest.feed(&[100; 9600]));
        let end = guest.timeline.lock().unwrap().end();
        guest.feed_song(host_song(2, 0));
        assert!(guest.feed(&[200; 960]));
        let timeline = guest.timeline.lock().unwrap();
        assert_eq!((timeline.songs[1].first, timeline.end()), (end, end + 480));
    }

    #[test]
    fn a_full_or_ended_feed_takes_nothing() {
        let guest = guest();
        assert!(!guest.feed(&[1; 960]));
        guest.feed_begin();
        assert!(guest.feed(&vec![1; (AHEAD + RATE) as usize * CHANNELS]));
        assert!(!guest.feed(&[1; 960]));
        guest.feed_end();
        assert!(!guest.feed(&[1; 960]));
        assert_eq!(guest.now_playing(), None);
    }
}
