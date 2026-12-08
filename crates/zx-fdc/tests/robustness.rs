//! Random port traffic must never panic or wedge the controller.

mod common;

use common::*;
use zx_fdc::{Disk, Upd765};

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

fn odd_disk() -> Disk {
    Disk::from_dsk(&edsk(43, 2, |c, s| match (c % 5, s) {
        (0, _) => Some(plus3_track(c, s)),
        (1, 0) => None,
        (1, 1) => Some(Trk {
            n: 6,
            gap3: 1,
            filler: 0,
            sectors: vec![Sec::new([c, s, 1, 6], vec![0x11; 0x1800]).flags(0x20, 0x20)],
        }),
        (2, _) => Some(Trk {
            n: 0,
            gap3: 0,
            filler: 0,
            sectors: vec![],
        }),
        (3, _) => Some(Trk {
            n: 2,
            gap3: 0x52,
            filler: 0xE5,
            sectors: (0..12)
                .map(|k| {
                    let s = Sec::new([c ^ (k & 1), s, k, k % 4], vec![k; 128 << (k % 4)]);
                    match k % 6 {
                        0 => s.flags(0x20, 0x20),
                        1 => s.flags(0, 0x40),
                        2 => s.flags(0x20, 0),
                        3 => Sec::new(s.id, vec![]).flags(1, 1),
                        4 => Sec::new(s.id, vec![k; 3 * (128 << (k % 4))]).flags(0x20, 0x20),
                        _ => s,
                    }
                })
                .collect(),
        }),
        _ => Some(Trk {
            n: 8,
            gap3: 0x52,
            filler: 0xE5,
            sectors: vec![Sec::new([c, s, 1, 8], vec![0x22; 0x8000])],
        }),
    }))
    .unwrap()
}

#[test]
fn random_traffic_never_panics() {
    for seed in 0..40u64 {
        let mut rng = Lcg(seed * 7919 + 1);
        let mut fdc = Upd765::new();
        fdc.insert(0, odd_disk());
        if seed % 3 == 0 {
            fdc.insert(1, plus3_disk_ds());
        }
        let mut t = 0u64;
        let cmds: [&[u8]; 14] = [
            &[0x03, 0xAF, 0x03],
            &[0x07, 0x00],
            &[0x0F, 0x00],
            &[0x08],
            &[0x04, 0x00],
            &[0x46, 0x00],
            &[0x45, 0x00],
            &[0x4A, 0x00],
            &[0x42, 0x00],
            &[0x4D, 0x00],
            &[0x51, 0x00],
            &[0xC6, 0x04],
            &[0x6C, 0x00],
            &[0x0A, 0x01],
        ];
        for _ in 0..3000 {
            t += match rng.below(10) {
                0 => rng.below(2_000_000) as u64,
                1..=3 => rng.below(20_000) as u64,
                _ => rng.below(200) as u64,
            };
            match rng.below(20) {
                0 => fdc.set_motor(rng.below(4) != 0, t),
                1 if seed % 2 == 0 => {
                    let d = fdc.eject(0);
                    if let Some(d) = d.filter(|_| rng.below(2) == 0) {
                        fdc.insert(0, d);
                    }
                }
                2 => {
                    // A plausible command start with random parameters.
                    let c = cmds[rng.below(cmds.len() as u32) as usize];
                    for &b in c {
                        fdc.write_data(b, t);
                        t += 30;
                    }
                }
                3 => fdc.reset(),
                4..=9 => {
                    let v = rng.next() as u8;
                    fdc.write_data(if rng.below(4) == 0 { v } else { v % 12 }, t);
                }
                10 => {
                    fdc.interrupt(t);
                }
                11 => {
                    fdc.advance(t);
                }
                _ => {
                    let m = fdc.read_status(t);
                    // DIO without RQM never happens outside execution.
                    if m & 0x20 == 0 && m & 0x10 == 0 {
                        assert_eq!(m & 0xC0, 0x80, "idle MSR {m:02X}");
                    }
                    fdc.read_data(t);
                }
            }
            let _ = fdc.active_drive();
        }
        // Whatever happened, the controller can be brought back to idle:
        // finish any command by reading results, then it accepts SPECIFY.
        fdc.set_motor(true, t);
        for _ in 0..200_000 {
            t += 50;
            let m = fdc.read_status(t);
            if m & 0xF0 == 0x80 {
                break;
            }
            if m & 0xC0 == 0xC0 {
                fdc.read_data(t);
            } else if m & 0xC0 == 0x80 {
                fdc.write_data(0, t);
            }
        }
        assert_eq!(fdc.read_status(t) & 0xF0, 0x80, "seed {seed} wedged");
        if let Some(d) = fdc.disk(0) {
            let img = d.to_dsk();
            Disk::from_dsk(&img).unwrap();
        }
    }
}
