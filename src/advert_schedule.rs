// Commercial-break scheduling. All timings remain in the existing station clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdvertPlan {
    pub music: usize,
    pub every: usize,
    pub per_break: usize,
}

#[derive(Debug, Clone, Copy)]
struct Shape {
    music_rounds: usize,
    ad_rounds: usize,
    breaks_per_round: usize,
}

impl AdvertPlan {
    fn shape(self, count: usize) -> Option<Shape> {
        let ads = count.checked_sub(self.music)?;
        if self.music == 0 || ads == 0 || self.every == 0 || self.per_break == 0 {
            return None;
        }
        let breaks_per_round = ads.div_ceil(self.per_break);
        let wanted = breaks_per_round.checked_mul(self.every)?;
        let music_rounds = wanted.div_ceil(self.music).max(1);
        let music_slots = self.music.checked_mul(music_rounds)?;
        let ad_rounds = (music_slots / wanted).max(1);
        Some(Shape { music_rounds, ad_rounds, breaks_per_round })
    }

    pub fn total(self, lengths: &[u64]) -> Option<u64> {
        let shape = self.shape(lengths.len())?;
        let music: u64 = lengths[..self.music].iter().try_fold(0u64, |sum, &n| sum.checked_add(n))?;
        let ads: u64 = lengths[self.music..].iter().try_fold(0u64, |sum, &n| sum.checked_add(n))?;
        music.checked_mul(shape.music_rounds as u64)?.checked_add(ads.checked_mul(shape.ad_rounds as u64)?)
    }

    // All music and ad rounds have constant total length, even when shuffled.
    // Spread breaks across the music slots; always insert after a complete song.
    pub fn order(self, count: usize, seed: u64, cycle: u64,
                 shuffle: impl Fn(usize, u64, u64) -> Vec<u32>) -> Option<Vec<u32>> {
        let shape = self.shape(count)?;
        let music_slots = self.music * shape.music_rounds;
        let ads = count - self.music;
        let breaks = shape.breaks_per_round * shape.ad_rounds;
        let mut groups = Vec::with_capacity(breaks);
        for r in 0..shape.ad_rounds {
            let round = cycle.wrapping_mul(shape.ad_rounds as u64).wrapping_add(r as u64);
            let list = shuffle(ads, seed ^ 0x7C2B_56A8_912E_D403, round);
            for group in list.chunks(self.per_break) {
                groups.push(group.iter().map(|&i| i + self.music as u32).collect::<Vec<_>>());
            }
        }
        let mut result = Vec::with_capacity(music_slots + ads * shape.ad_rounds);
        let mut emitted = 0usize;
        let mut group = 0usize;
        for r in 0..shape.music_rounds {
            let round = cycle.wrapping_mul(shape.music_rounds as u64).wrapping_add(r as u64);
            for song in shuffle(self.music, seed, round) {
                result.push(song);
                emitted += 1;
                // Multiplication in u128 avoids overflow for large libraries.
                let due = (emitted as u128 * breaks as u128 / music_slots as u128) as usize;
                while group < due {
                    result.extend_from_slice(&groups[group]);
                    group += 1;
                }
            }
        }
        debug_assert_eq!(group, breaks);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shuffle(n: usize, seed: u64, round: u64) -> Vec<u32> {
        let mut out: Vec<_> = (0..n as u32).collect();
        if n != 0 { out.rotate_left(((round ^ seed) % n as u64) as usize); }
        out
    }
    #[test]
    fn schedule_duration_and_ad_breaks() {
        for music in [1, 2, 5, 50, 150] {
            for ads in [1, 2, 3, 12, 127, 256] {
                for every in [1, 3, 10] {
                    for per_break in [1, 2, 4] {
                        let p = AdvertPlan { music, every, per_break };
                        let lengths: Vec<_> = (1..=(music + ads) as u64).collect();
                        let shape = p.shape(lengths.len()).unwrap();
                        for cycle in 0..3 {
                            let seq = p.order(lengths.len(), 17, cycle, shuffle).unwrap();
                            assert_eq!(seq.iter().map(|&i| lengths[i as usize]).sum::<u64>(), p.total(&lengths).unwrap());
                            assert_eq!(seq, p.order(lengths.len(), 17, cycle, shuffle).unwrap());
                            let mut counts = vec![0; lengths.len()];
                            let mut run = 0;
                            assert!((seq[0] as usize) < music);
                            for i in seq {
                                counts[i as usize] += 1;
                                if i as usize >= music { run += 1; assert!(run <= per_break); } else { run = 0; }
                            }
                            assert!(counts[..music].iter().all(|&n| n == shape.music_rounds));
                            assert!(counts[music..].iter().all(|&n| n == shape.ad_rounds));
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn missing_music_or_ads_is_safe() {
        assert_eq!(AdvertPlan { music: 1, every: 3, per_break: 2 }.total(&[123]), None);
        assert_eq!(AdvertPlan { music: 0, every: 3, per_break: 2 }.total(&[123]), None);
    }
}
