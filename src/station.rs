use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::library::Song;
use crate::player;
use crate::timetable::{AdvertPlan, Clock, RATE, Slot, Timetable, now};

pub struct Station {
    pub hash: u32,
    pub mine: bool,
    state: Mutex<State>,
    wanted: AtomicU64,
}

pub struct State {
    pub name: String,
    pub logo: Option<u64>,
    pub songs: Arc<Vec<Song>>,
    pub pack: Arc<Vec<u8>>,
    pub seed: u64,
    pub advert_plan: Option<AdvertPlan>,
    pub audio: Audio,
    timetable: Timetable,
    slot: Option<Slot>,
}

#[derive(Default)]
pub struct Audio {
    start: u64,
    samples: VecDeque<i16>,
    listener: Option<(u32, u64)>,
}

pub const CHANNELS: usize = 2;

const AHEAD: u64 = 8 * RATE;
const BEHIND: u64 = 8 * RATE;
const KEPT: u64 = 5 * RATE;
const DRIFT: u64 = RATE;
const LEAD: u64 = RATE / 10;
const JOIN: u64 = RATE;
const SKIP_DELAY: u64 = RATE / 5;
const FEED_DELAY: u64 = RATE / 4;
const READ_FROM: u64 = RATE / 5;

impl Station {
    pub fn new(hash: u32, mine: bool, name: &str) -> Station {
        let state = State {
            name: name.to_string(),
            logo: None,
            songs: Arc::default(),
            pack: Arc::default(),
            seed: 0,
            advert_plan: None,
            audio: Audio::default(),
            timetable: Timetable::new(Vec::new(), 0, Clock::default()),
            slot: None,
        };
        Station { hash, mine, state: Mutex::new(state), wanted: AtomicU64::new(0) }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn name(&self) -> String {
        self.state().name.clone()
    }

    pub fn skip(&self, direction: i32) {
        let at = now() + SKIP_DELAY;
        let mut state = self.state();
        state.timetable.skip(at, direction);
        state.follow_clock(at);
    }

    pub fn want(&self) {
        if !self.wanted() {
            player::wake();
        }
        self.wanted.store(now(), Ordering::Relaxed);
    }

    pub fn wanted(&self) -> bool {
        now() < self.wanted.load(Ordering::Relaxed) + KEPT
    }

    pub fn fill(&self, stream: u32, out: &mut [i16]) {
        self.state().audio.fill(stream, now(), out);
    }

    pub fn read(&self, cursor: u64, out: &mut [i16]) -> (u64, usize) {
        self.state().audio.read(cursor, now(), out)
    }

    pub fn feed(&self, samples: &[i16]) -> bool {
        !self.mine && self.state().audio.feed(samples, now())
    }
}

impl State {
    pub fn set_songs(&mut self, songs: Vec<Song>, seed: u64, clock: Clock) {
        self.set_programme(songs, seed, clock, None);
    }
    pub fn set_programme(&mut self, songs: Vec<Song>, seed: u64, clock: Clock, adverts: Option<AdvertPlan>) {
        self.advert_plan = adverts;
        self.timetable = Timetable::with_adverts(songs.iter().map(|song| song.length).collect(), seed, clock, adverts);
        self.songs = Arc::new(songs);
        self.seed = seed;
        self.follow_clock(now());
    }

    pub fn clock(&self) -> Clock {
        self.timetable.clock
    }

    pub fn set_clock(&mut self, clock: Clock) {
        self.timetable.clock = clock;
        self.slot = None;
    }

    pub fn length(&self) -> u64 {
        self.timetable.total()
    }

    pub fn playing(&mut self, at: u64) -> Option<Slot> {
        if !self.slot.is_some_and(|slot| slot.holds(at)) {
            self.slot = self.timetable.at(at);
        }
        self.slot
    }

    pub fn next_to_decode(&mut self, live: u64) -> Option<(u64, Slot)> {
        if self.audio.end() + JOIN < live {
            self.audio = Audio { start: live - JOIN, ..Audio::default() };
        }
        let at = self.audio.end();
        if at > live + AHEAD {
            return None;
        }
        Some((at, self.timetable.at(at)?))
    }

    pub fn pass_over(&mut self, at: u64) {
        self.timetable.skip(at, 1);
        self.slot = None;
    }

    fn follow_clock(&mut self, from: u64) {
        self.audio.cut(from);
        self.slot = None;
    }
}

impl Audio {
    pub fn push(&mut self, samples: &[i16], live: u64) {
        self.samples.extend(samples);
        let old = self.index(live.saturating_sub(BEHIND));
        self.samples.drain(..old);
        self.start += (old / CHANNELS) as u64;
    }

    pub fn silence_until(&mut self, at: u64) {
        if self.samples.is_empty() {
            self.start = at;
        }
        let missing = at.saturating_sub(self.end()).min(AHEAD) as usize * CHANNELS;
        self.samples.extend(std::iter::repeat_n(0, missing));
    }

    pub fn end(&self) -> u64 {
        self.start + (self.samples.len() / CHANNELS) as u64
    }

    fn cut(&mut self, at: u64) {
        self.samples.truncate(self.index(at));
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
        // VecDeque can wrap. Copy its two contiguous slices without allocating.
        let index = self.index(from);
        let (first, second) = self.samples.as_slices();
        let (first, second) = if index < first.len() {
            (&first[index..], second)
        } else {
            (&second[index - first.len()..], &[][..])
        };
        let n = out.len().min(first.len());
        out[..n].copy_from_slice(&first[..n]);
        let m = (out.len() - n).min(second.len());
        out[n..n + m].copy_from_slice(&second[..m]);
    }

    fn index(&self, at: u64) -> usize {
        (at.saturating_sub(self.start).min(BEHIND + 2 * AHEAD) as usize * CHANNELS).min(self.samples.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = RATE as usize * CHANNELS;

    fn ramp(from: i16, frames: i16) -> Vec<i16> {
        (from..from + frames).flat_map(|frame| [frame, -frame]).collect()
    }

    fn playing(samples: &[i16]) -> Audio {
        let mut audio = Audio::default();
        audio.push(samples, 0);
        audio
    }

    fn fill(audio: &mut Audio, stream: u32, live: u64, frames: usize) -> Vec<i16> {
        let mut out = vec![7; frames * CHANNELS];
        audio.fill(stream, live, &mut out);
        out
    }

    #[test]
    fn a_new_stream_joins_live_and_then_reads_on_without_gaps() {
        let mut audio = playing(&ramp(0, 10_000));
        assert_eq!(fill(&mut audio, 1, 100, 2), [98, -98, 99, -99]);
        assert_eq!(fill(&mut audio, 1, 110, 2), [100, -100, 101, -101]);
        assert_eq!(fill(&mut audio, 2, 500, 1), [499, -499]);
    }

    #[test]
    fn a_stream_far_from_live_jumps_back_to_live() {
        let mut audio = playing(&[vec![1; 2 * SECOND], vec![2; SECOND]].concat());
        assert_eq!(fill(&mut audio, 1, 10, 1), [1, 1]);
        assert_eq!(fill(&mut audio, 1, 10 + 2 * RATE, 1), [2, 2]);
    }

    #[test]
    fn a_stream_outside_the_kept_audio_gets_silence() {
        let mut audio = Audio { start: 100, ..Audio::default() };
        audio.push(&[5; 4], 100);
        assert_eq!(fill(&mut audio, 1, 103, 4), [0, 0, 5, 5, 5, 5, 0, 0]);
    }

    #[test]
    fn the_host_reads_up_to_live_and_a_late_cursor_jumps_ahead() {
        let audio = playing(&vec![3; 2 * SECOND]);
        let mut out = vec![0; 2 * SECOND];
        let (cursor, count) = audio.read(0, RATE, &mut out);
        assert_eq!((cursor, count), (RATE, READ_FROM as usize));
        assert_eq!((out[count * CHANNELS - 1], out[count * CHANNELS]), (3, 0));
        assert_eq!(audio.read(cursor, RATE, &mut out).1, 0);
    }

    #[test]
    fn fed_audio_plays_shortly_after_it_arrives() {
        let mut audio = Audio::default();
        audio.feed(&ramp(1, 100), 1000);
        assert_eq!(fill(&mut audio, 1, 1002 + FEED_DELAY, 2), [1, -1, 2, -2]);
        audio.feed(&ramp(101, 10), 1050 + FEED_DELAY);
        assert_eq!(audio.end(), 1110 + FEED_DELAY);
    }

    #[test]
    fn a_player_that_buffers_ahead_never_outruns_the_feed() {
        let step = RATE / 50;
        let buffered = RATE / 2;
        let mut audio = Audio::default();
        let mut heard = Vec::new();
        for tick in 0..200 {
            let live = 10 * RATE + tick * step;
            assert!(audio.feed(&vec![1; step as usize * CHANNELS], live));
            let frames = if tick == 50 { buffered } else { step };
            if tick >= 50 {
                heard.extend(fill(&mut audio, 1, live, frames as usize));
            }
        }
        assert!(heard.iter().all(|sample| *sample == 1));
    }

    #[test]
    fn a_full_feed_takes_nothing_and_only_a_friend_is_fed() {
        let friend = Station::new(1, false, "Friend");
        assert!(friend.feed(&vec![1; (AHEAD + RATE) as usize * CHANNELS]));
        assert!(!friend.feed(&[1; 960]));
        assert!(!Station::new(2, true, "Mine").feed(&[1; 960]));
    }

    #[test]
    fn decoding_starts_before_live_and_a_skip_drops_what_was_ahead() {
        let station = Station::new(1, true, "Mine");
        let live = now();
        let mut state = station.state();
        let songs = (0..5).map(|i| Song { length: 100 * RATE, title: i.to_string(), ..Song::default() }).collect();
        state.set_songs(songs, 3, Clock::default());
        assert_eq!(state.next_to_decode(live).unwrap().0, live - JOIN);
        state.audio.push(&vec![1; 5 * SECOND], live);
        assert_eq!(state.next_to_decode(live).unwrap().0, live + 4 * RATE);
        let heard = state.playing(live + RATE).unwrap();
        drop(state);
        station.skip(1);
        let mut state = station.state();
        let (at, slot) = state.next_to_decode(now()).unwrap();
        assert!(at <= now() + SKIP_DELAY);
        assert!(slot.song != heard.song || slot.first > heard.first);
    }
}


#[cfg(test)]
mod performance_copy_tests {
    use super::*;
    #[test]
    fn bulk_copy_matches_iterator_even_when_wrapped() {
        let mut samples = VecDeque::with_capacity(16);
        samples.extend(0i16..16);
        samples.drain(..10);
        samples.extend(16i16..24);
        let audio = Audio { start: 50, samples, listener: None };
        for from in 48..65 {
            for size in 0..20 {
                let mut expected = vec![-1; size];
                for (dst, src) in expected.iter_mut().zip(audio.samples.range(audio.index(from)..)) {
                    *dst = *src;
                }
                let mut actual = vec![-1; size];
                audio.copy(from, &mut actual);
                assert_eq!(actual, expected, "from={from}, size={size}");
            }
        }
    }
}
