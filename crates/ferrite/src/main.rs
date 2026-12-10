//! Ferrite's desktop Studio and command-line entry points.
//!
//! In the desktop app, `ui` turns gestures into actions and `app` dispatches
//! them from the window event loop. The emulation thread in `emu` owns the
//! running Spectrum. It receives machine commands and publishes frames and
//! status for the UI. Follow that path to trace a menu action into the emulator.
//!
//! The off-screen renderer starts in `headless`. Source-level debugger
//! clients start in `dap` and use standard input and output for the protocol.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod app_icon;
mod audio;
mod cli;
mod config;
/// S8: "Why did it crash?" (the detector and the walk-back's status).
mod crash;
/// U7.6: the Debug Adapter Protocol server (`ferrite --dap`).
mod dap;
mod demo;
mod detect;
#[cfg(feature = "ai")]
mod designer;
mod emu;
mod headless;
mod imageio;
mod input;
#[cfg(feature = "library")]
mod library;
// The Library's local folders (scan, cache, titles, screens).
#[cfg(feature = "library")]
mod folders;
mod music_preview;
mod pacing;
mod perf;
// S1 phases 2-3: replays, A/B, the model matrix, the game loop, reports.
mod perf_lab;
mod perf_loop;
mod perf_report;
mod playtest;
mod project;
mod release;
#[cfg(feature = "ai")]
mod proposal_cost;
mod rewind;
mod ring;
mod scope;
mod screenshot;
mod script;
// Time travel for headless scripts and the Harness (S4).
mod script_travel;
/// S7: learning from the masters (the studies folder, --study).
mod study;
mod symbols;
mod tape_export;
/// U3: game templates, lessons, "one line, three ways".
mod templates;
mod lessons;
#[cfg(feature = "llvm")]
mod llvm_check;
mod three_ways;
/// S2.1: the turbo-CPU warning for beam-racing programs.
mod turbo_warning;
mod ui;
mod video;

use std::process::ExitCode;

use clap::Parser;

/// Vulkan validation messages so far (errors, warnings).
pub fn validation_counts() -> (u32, u32) {
    use std::sync::atomic::Ordering;
    (video::vk::VALIDATION_ERRORS.load(Ordering::Relaxed), video::vk::VALIDATION_WARNINGS.load(Ordering::Relaxed))
}

fn main() -> ExitCode {
    #[cfg(windows)]
    attach_console();
    let cli = cli::Cli::parse();
    #[cfg(target_os = "linux")]
    if cli.install_desktop {
        return match app_icon::launcher::install() {
            Ok(path) => { println!("Installed Ferrite Studio launcher at {}", path.display()); ExitCode::SUCCESS }
            Err(error) => { eprintln!("Could not install the Ferrite Studio launcher: {error}"); ExitCode::FAILURE }
        };
    }
    #[cfg(feature = "llvm")]
    if cli.test_llvm {
        return match llvm_check::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
        };
    }
    if cli.dap {
        // Before the logger: stdout carries the protocol only (logs go to
        // stderr, warnings and up).
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
        return dap::run_stdio();
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,ferrite=info"))
        .format_timestamp_millis()
        .init();

    if cli.list_gpus {
        return match video::vk::list_gpus() {
            Ok(list) => {
                for g in list {
                    println!(
                        "{}: {} ({}, Vulkan {}.{}, driver {})",
                        g.index,
                        g.name,
                        video::vk::kind_name(g.kind),
                        ash::vk::api_version_major(g.api),
                        ash::vk::api_version_minor(g.api),
                        g.driver
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(path) = &cli.perf_replay {
        return perf_lab::run_cli(path, cli.perf_report.as_deref());
    }

    if let Some(tape) = &cli.study {
        return study::run_cli(&study::CliArgs {
            tape: tape.clone(),
            session: cli.session.clone(),
            out: cli.study_out.clone(),
            seconds: cli.study_seconds,
            policy: cli.study_policy.clone(),
            seed: cli.study_seed,
        });
    }

    if let Some(path) = &cli.playtest {
        return playtest::run_cli(&playtest::CliArgs {
            path: path.clone(),
            runs: cli.runs,
            minutes: cli.minutes,
            out: cli.out.clone(),
            machines: cli.machines.clone(),
            policies: cli.policies.clone(),
            seed: cli.seed,
            threads: cli.threads,
        });
    }

    if let Some(dir) = &cli.test_project {
        return project::run_tests_cli(dir, cli.test_filter.clone(), cli.update_snapshots, cli.measure, cli.write_costs);
    }

    if cli.detect {
        return detect::run_cli(&cli.files, cli.json);
    }

    if let Some(out) = &cli.to_wav {
        return tape_export::run_cli(cli.files.first().map(|p| p.as_path()), out, cli.wav_rate, cli.wav_bits);
    }

    let cfg_path = cli.config.clone().or_else(config::default_config_path);
    let mut cfg = config::load(cfg_path.as_deref());
    let overrides = cli.apply(&mut cfg);
    cfg.sanitize();

    if let Some(dir) = &cli.release {
        let outputs = match cli.release_outputs.as_deref().map(release::Outputs::parse).transpose() {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{e}");
                return std::process::ExitCode::from(2);
            }
        };
        let usb = cli.usb.clone().filter(|u| u.as_os_str() != "-");
        return release::run_cli(dir, &cfg, &release::CliOptions { outputs, usb, yes: cli.yes });
    }
    if cli.usb.as_ref().is_some_and(|u| u.as_os_str() == "-") {
        return release::usb_list_cli();
    }
    if cli.usb.is_some() {
        eprintln!("--usb MOUNT copies a release: give --release DIR too (ferrite --usb alone lists the drives)");
        return std::process::ExitCode::from(2);
    }

    if cli.headless {
        return headless::run(&cli, &cfg);
    }
    app::run(cli, cfg, cfg_path, overrides)
}

/// Release builds on Windows have no console of their own; reuse the one we
/// were started from so command-line output and logs are visible.
#[cfg(windows)]
fn attach_console() {
    #[cfg(not(debug_assertions))]
    // SAFETY: plain Win32 call without pointers.
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
}
