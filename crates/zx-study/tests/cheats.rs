//! S7e: the cheat finder's rules on made-up memory histories (no game):
//! a death the user marks ("I just died", Alt+M) is evidence enough for a
//! single drop, and ranks a counter above one that only drops.

use zx::Model;
use zx_history::MarkKind;
use zx_study::analyse::analyse;
use zx_study::cheat::{self, Event};
use zx_study::collect::{Collected, Mark, R, Track, W};

const FRAMES: u32 = 3000;

/// A byte of the made-up memory: its address, start value and changes.
type Byte<'a> = (u16, u8, &'a [(u32, u8)]);

/// A study of `FRAMES` frames where each byte changed as given and
/// nothing else did.
fn collected(bytes: &[Byte], marks: &[u32]) -> Collected {
    let mut flags = vec![0u8; 65536];
    let mut image = vec![0u8; 65536];
    let mut start_image = vec![0u8; 65536];
    let mut tracks: Vec<Track> = (0x4000..0x10000usize).map(|_| Track::default()).collect();
    for &(addr, start, changes) in bytes {
        flags[addr as usize] = R | W;
        start_image[addr as usize] = start;
        image[addr as usize] = changes.last().map_or(start, |c| c.1);
        tracks[addr as usize - 0x4000] = Track { start, changes: changes.to_vec(), busy: false };
    }
    Collected {
        model: Model::Spectrum48k,
        label: "made up".into(),
        hz: 50.0,
        start: 0,
        frames: FRAMES as u64,
        flags,
        first_x: vec![u32::MAX; 65536],
        last_w: vec![u32::MAX; 65536],
        start_image,
        image,
        tracks,
        screen_delta: vec![100; FRAMES as usize],
        marks: marks.iter().map(|&f| Mark { frame: f as u64, kind: MarkKind::Death, label: "I just died".into() }).collect(),
        hot: None,
        host_ms: 0,
    }
}

fn lives(c: &Collected) -> Vec<u16> {
    let an = analyse(c);
    cheat::find(c, &an).into_iter().filter(|k| k.event == Event::Death).map(|k| k.addr).collect()
}

#[test]
fn a_marked_death_makes_a_single_drop_a_lives_candidate() {
    let one_drop: &[(u32, u8)] = &[(1200, 2)];
    // Unmarked, one drop is not evidence.
    assert!(lives(&collected(&[(0xC000, 3, one_drop)], &[])).is_empty());
    // Marked within 3 seconds, it is.
    let c = collected(&[(0xC000, 3, one_drop)], &[1180]);
    assert_eq!(cheat::marked_deaths(&c), vec![1180]);
    let an = analyse(&c);
    let found = cheat::find(&c, &an);
    let k = found.iter().find(|k| k.event == Event::Death).expect("a lives candidate");
    assert_eq!((k.addr, k.at_events, k.drops), (0xC000, 1, 1));
    // Marked far from the drop, it is not.
    assert!(lives(&collected(&[(0xC000, 3, one_drop)], &[2500])).is_empty());
}

#[test]
fn marked_deaths_rank_a_counter_first() {
    // Both drop by one, seconds apart; only $C100's drops are at the
    // user's marks.
    let unmarked: &[(u32, u8)] = &[(400, 2), (1600, 1)];
    let marked: &[(u32, u8)] = &[(800, 4), (2000, 3)];
    let c = collected(&[(0xC000, 3, unmarked), (0xC100, 5, marked)], &[790, 1995]);
    assert_eq!(lives(&c), vec![0xC100, 0xC000]);
    // Without the marks, the order is the address's.
    let c = collected(&[(0xC000, 3, unmarked), (0xC100, 5, marked)], &[]);
    assert_eq!(lives(&c).len(), 2);
}

#[test]
fn fast_countdowns_and_big_numbers_are_not_lives() {
    // A countdown animation: drops every 4 frames.
    let fast: Vec<(u32, u8)> = (0..8).map(|i| (1000 + i * 4, 7 - i as u8)).collect();
    // A position: large values.
    let pos: &[(u32, u8)] = &[(500, 120), (1500, 119)];
    let c = collected(&[(0xC000, 8, &fast), (0xC200, 121, pos)], &[1000, 1500]);
    assert!(lives(&c).is_empty(), "{:?}", lives(&c));
}
