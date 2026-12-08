//! The settings lines of a history file (`MACH`) and the save trap option.

use zx_history::Config;
use zx_history::file::{config_from_text, config_to_text};

#[test]
fn the_save_trap_setting_round_trips() {
    for fast_save in [true, false] {
        let mut c = Config { options: zx::Options::default(), cpu_speed: 1 };
        c.options.tape_fast_load = false;
        c.options.tape_fast_save = fast_save;
        let back = config_from_text(&config_to_text(&c));
        assert_eq!(back.options, c.options);
    }
}

#[test]
fn files_from_before_the_setting_save_as_they_did() {
    // Before `tape_fast_save`, SAVE went through the trap only with fast
    // loading on.
    for fast_load in [true, false] {
        let old = format!("cpu_speed=1\nissue2=0\ntape_fast_load={}\ntape_auto_play=1\n", fast_load as u8);
        assert_eq!(config_from_text(&old).options.tape_fast_save, fast_load);
    }
}
