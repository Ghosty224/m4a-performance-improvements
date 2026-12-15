use std::sync::OnceLock;
#[path = "advert_schedule.rs"]
mod advert_schedule;
pub use advert_schedule::AdvertPlan;
use std::time::{Instant, SystemTime};

pub struct Timetable {
    pub clock: Clock,
    lengths: Vec<u64>,
    total: u64,
    seed: u64,
    cycle: Option<(u64, Vec<u32>)>,
    adverts: Option<AdvertPlan>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Clock {
    pub ahead: i64,
    pub before: i64,
    pub since: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub song: usize,
    pub first: u64,
    pub from: u64,
    pub end: u64,
}

struct Place {
    song: usize,
    offset: u64,
    length: u64,
}

pub const RATE: u64 = 48_000;
const RESTART_AFTER: u64 = 5 * RATE;

static START: OnceLock<(Instant, u64)> = OnceLock::new();

pub fn now() -> u64 {
    let (start, frames) = START.get_or_init(|| {
        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        (Instant::now(), (time.as_micros() * u128::from(RATE) / 1_000_000) as u64)
    });
    frames + (start.elapsed().as_micros() * u128::from(RATE) / 1_000_000) as u64
}

impl Timetable {
    pub fn new(lengths: Vec<u64>, seed: u64, clock: Clock) -> Timetable {
        Self::with_adverts(lengths, seed, clock, None)
    }
    pub fn with_adverts(lengths: Vec<u64>, seed: u64, clock: Clock, adverts: Option<AdvertPlan>) -> Timetable {
        let special = adverts.and_then(|plan| plan.total(&lengths));
        let total = special.unwrap_or_else(|| lengths.iter().sum());
        let adverts = adverts.filter(|_| special.is_some());
        Timetable { clock, lengths, total, seed, cycle: None, adverts }
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn at(&mut self, at: u64) -> Option<Slot> {
        let Clock { since, .. } = self.clock;
        let Place { song, offset, length } = self.place(self.time(at))?;
        let first = at.saturating_sub(offset);
        let end = first + length;
        Some(if at < since {
            Slot { song, first, from: first, end: end.min(since) }
        } else {
            Slot { song, first, from: first.max(since), end }
        })
    }

    pub fn skip(&mut self, at: u64, direction: i32) -> Option<()> {
        let time = self.time(at);
        let Place { offset, length, .. } = self.place(time)?;
        let first = time.saturating_sub(offset);
        let target = match direction {
            1.. => first + length,
            _ if offset > RESTART_AFTER => first,
            _ => {
                let end_of_previous = first.saturating_sub(1);
                end_of_previous - self.place(end_of_previous)?.offset
            }
        };
        self.clock = Clock { ahead: target as i64 - at as i64, before: self.ahead(at), since: at };
        Some(())
    }

    fn time(&self, at: u64) -> u64 {
        at.saturating_add_signed(self.ahead(at))
    }

    fn ahead(&self, at: u64) -> i64 {
        if at < self.clock.since { self.clock.before } else { self.clock.ahead }
    }

    fn place(&mut self, time: u64) -> Option<Place> {
        let cycle = time.checked_div(self.total)?;
        let mut offset = time % self.total;
        if self.cycle.as_ref().is_none_or(|(known, _)| *known != cycle) {
            let scheduled = self.adverts.and_then(|plan| plan.order(self.lengths.len(), self.seed, cycle, order));
            self.cycle = Some((cycle, scheduled.unwrap_or_else(|| order(self.lengths.len(), self.seed, cycle))));
        }
        let (_, order) = self.cycle.as_ref()?;
        for song in order {
            let length = self.lengths[*song as usize];
            if offset < length {
                return Some(Place { song: *song as usize, offset, length });
            }
            offset -= length;
        }
        None
    }
}

impl Slot {
    pub fn holds(&self, at: u64) -> bool {
        (self.from..self.end).contains(&at)
    }
}

fn order(songs: usize, seed: u64, cycle: u64) -> Vec<u32> {
    let mut order = shuffle(songs, seed, cycle);
    let previous = cycle.checked_sub(1).map(|cycle| shuffle(songs, seed, cycle));
    if songs > 2 && previous.is_some_and(|previous| previous.last() == order.first()) {
        order.swap(0, 1);
    }
    order
}

fn shuffle(songs: usize, seed: u64, cycle: u64) -> Vec<u32> {
    let mut state = seed ^ cycle.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut order: Vec<u32> = (0..songs as u32).collect();
    for i in (1..songs).rev() {
        let j = (random(&mut state) % (i as u64 + 1)) as usize;
        order.swap(i, j);
    }
    order
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut value = *state;
    value = (value ^ value >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ value >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ value >> 31
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_800_000_000 * RATE;

    fn timetable() -> Timetable {
        Timetable::new((10..20).map(|seconds| seconds * RATE).collect(), 42, Clock::default())
    }

    fn songs(timetable: &mut Timetable, mut at: u64, count: usize) -> Vec<usize> {
        (0..count)
            .map(|_| {
                let slot = timetable.at(at).unwrap();
                at = slot.end;
                slot.song
            })
            .collect()
    }

    #[test]
    fn two_games_with_the_same_songs_play_the_same_moment() {
        assert_eq!(timetable().at(START), timetable().at(START));
    }

    #[test]
    fn every_song_plays_once_per_cycle_and_never_twice_in_a_row() {
        let mut timetable = timetable();
        let cycle = timetable.total();
        let start = START / cycle * cycle;
        let played = songs(&mut timetable, start, 200);
        for round in played.chunks(10) {
            let mut round = round.to_vec();
            round.sort_unstable();
            assert_eq!(round, (0..10).collect::<Vec<_>>());
        }
        assert!(played.windows(2).all(|pair| pair[0] != pair[1]));
        assert_ne!(played[..10], played[10..20]);
    }

    #[test]
    fn a_skip_starts_the_next_song_now_and_keeps_the_past() {
        let mut timetable = timetable();
        let before = timetable.at(START).unwrap();
        let next = timetable.at(before.end).unwrap().song;
        timetable.skip(START, 1);
        let after = timetable.at(START).unwrap();
        assert_eq!((after.song, after.first), (next, START));
        assert_eq!(timetable.at(START - 1), Some(Slot { end: START, ..before }));
    }

    #[test]
    fn going_back_restarts_the_song_or_plays_the_one_before() {
        let mut timetable = timetable();
        let slot = timetable.at(START).unwrap();
        let late = slot.first + 6 * RATE;
        timetable.skip(late, -1);
        assert_eq!(timetable.at(late).map(|slot| (slot.song, slot.first)), Some((slot.song, late)));
        let previous = self::timetable().at(slot.first - 1).unwrap().song;
        timetable.skip(late + RATE, -1);
        assert_eq!(timetable.at(late + RATE).map(|slot| (slot.song, slot.first)), Some((previous, late + RATE)));
    }

    #[test]
    fn adverts_follow_music_on_live_clock() {
        let plan = AdvertPlan { music: 6, every: 3, per_break: 2 };
        let mut timetable = Timetable::with_adverts(vec![10; 10], 42, Clock::default(), Some(plan));
        let seq = songs(&mut timetable, 0, 10);
        assert_eq!(seq.iter().map(|&i| i >= 6).collect::<Vec<_>>(), [false,false,false,true,true,false,false,false,true,true]);
        assert_eq!(timetable.total(), 100);
        assert_eq!(timetable.at(100).unwrap().first, 100);
        let next = timetable.at(40).unwrap().song;
        timetable.skip(30, 1);
        assert_eq!(timetable.at(30).unwrap().song, next);
    }
    #[test]
    fn nothing_plays_without_songs() {
        let mut timetable = Timetable::new(Vec::new(), 1, Clock::default());
        assert_eq!(timetable.at(START), None);
        assert_eq!(timetable.skip(START, 1), None);
    }
}
