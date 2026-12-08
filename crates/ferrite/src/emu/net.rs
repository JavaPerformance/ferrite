//! Netplay on the emulation thread (zx-netplay: rollback over UDP).
//!
//! While a session exists the machine is only driven through it: frames run
//! with `advance_frame` (which may roll back and re-run), sound comes from
//! `take_audio`, and local input is collected into a `zx_netplay::Input`
//! instead of being applied with `key`/`joystick`. Rewind, run-ahead, frame
//! skip, fast-forward and breakpoints are off; the host loads a game by
//! loading a snapshot (then resync) or suspending play while a tape loads.

use std::net::SocketAddr;

use zx_netplay::{Advance, Event as NetEvent, Input, JoystickPort, Options, Phase, Session, Stats};

use super::{Emu, Level};
use crate::config::Joystick;

#[derive(Clone, Debug)]
pub struct NetConfig {
    /// Host: the address to listen on; guest: the host's address.
    pub addr: SocketAddr,
    pub host: bool,
    pub input_delay: u8,
    pub max_rollback: u8,
    /// Host: each player's joystick interface.
    pub ports: [Joystick; 2],
}

#[derive(Clone, Debug, Default)]
pub struct NetStatus {
    pub host: bool,
    pub phase: String,
    pub peer: Option<String>,
    pub local: Option<String>,
    pub stats: Stats,
    pub interrupted: bool,
}

pub enum NetCmd {
    Start(NetConfig),
    Stop,
    /// Host: let the machine run alone (e.g. to load a tape).
    Suspend,
    /// Host: send the current machine to the guest; guest: ask for it.
    Resync,
    InputDelay(u8),
}

pub(super) struct Net {
    pub(super) session: Session,
    local: Input,
    host: bool,
    stats: Stats,
    interrupted: bool,
}

fn port_of(j: Joystick) -> JoystickPort {
    match j {
        Joystick::None => JoystickPort::None,
        Joystick::Kempston => JoystickPort::Kempston,
        Joystick::Sinclair1 => JoystickPort::Sinclair1,
        Joystick::Sinclair2 => JoystickPort::Sinclair2,
        Joystick::Cursor => JoystickPort::Cursor,
        Joystick::Fuller => JoystickPort::Fuller,
    }
}

fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Listening => "waiting for a player",
        Phase::Connecting => "connecting",
        Phase::Synchronizing => "synchronising",
        Phase::Running => "connected",
        Phase::Suspended => "suspended",
        Phase::Closed => "closed",
    }
}

impl Net {
    pub(super) fn is_host(&self) -> bool {
        self.host
    }
}

impl Emu {
    pub(super) fn net_active(&self) -> bool {
        self.net.is_some()
    }

    pub(super) fn net_cmd(&mut self, c: NetCmd) {
        match c {
            NetCmd::Start(cfg) => self.net_start(cfg),
            NetCmd::Stop => {
                if let Some(mut n) = self.net.take() {
                    n.session.disconnect();
                    self.msg(Level::Info, "Netplay ended");
                }
                // Back to applying input directly.
                self.keys_applied = 0;
                self.joy_applied = [0; 6];
            }
            NetCmd::Suspend => {
                let ok = self.net.as_mut().is_some_and(|n| n.session.suspend());
                if ok {
                    self.msg(Level::Info, "Netplay suspended: load the game, then Resync");
                }
            }
            NetCmd::Resync => self.net_resync(),
            NetCmd::InputDelay(d) => {
                if let Some(n) = &mut self.net {
                    n.session.set_input_delay(d);
                }
            }
        }
        self.publish_status(true);
    }

    fn net_start(&mut self, cfg: NetConfig) {
        if let Some(mut old) = self.net.take() {
            old.session.disconnect();
        }
        let options = Options {
            input_delay: cfg.input_delay.min(8),
            max_rollback: cfg.max_rollback.min(30),
            ports: [port_of(cfg.ports[0]), port_of(cfg.ports[1])],
            ..Options::default()
        };
        let session = if cfg.host { Session::host(cfg.addr, options) } else { Session::join(cfg.addr, options) };
        match session {
            Ok(session) => {
                // The session sets all input from now on; nothing may stop it.
                self.machine.set_breakpoints(&[]);
                self.applied_breakpoints.clear();
                self.machine.set_watchpoints(&[]);
                self.machine.set_frame_skip(false);
                self.machine.cancel_step();
                self.debug_stopped = false;
                self.ff_toggle = false;
                let where_ = session.local_addr().map(|a| a.to_string()).unwrap_or_default();
                self.msg(
                    Level::Info,
                    if cfg.host {
                        format!("Hosting netplay on {where_}: waiting for a player")
                    } else {
                        format!("Joining {}…", cfg.addr)
                    },
                );
                self.net = Some(Net {
                    session,
                    local: Input::NONE,
                    host: cfg.host,
                    stats: Stats::default(),
                    interrupted: false,
                });
            }
            Err(e) => self.msg(Level::Error, format!("Netplay: {e}")),
        }
    }

    pub(super) fn net_resync(&mut self) {
        let Some(n) = &mut self.net else { return };
        if n.host {
            if !n.session.resync(&mut self.machine) {
                self.msg(Level::Warning, "No player connected to resync with");
            }
        } else {
            n.session.request_resync();
            self.msg(Level::Info, "Asked the host for a fresh state");
        }
    }

    /// Local input for the session from the keyboard and pads.
    pub(super) fn net_input(&mut self, keys: u64, joy: u8) {
        if let Some(n) = &mut self.net {
            let mut input = Input::NONE;
            for (i, k) in crate::input::keyboard::ALL_KEYS.iter().enumerate() {
                if keys & (1 << i) != 0 {
                    input.set_key(*k, true);
                }
            }
            input.joystick = joy;
            n.local = input;
        }
    }

    /// One frame through the session. Returns whether a picture is ready
    /// (a new frame or a corrected one) and the frame's sound in `audio_buf`.
    pub(super) fn net_frame(&mut self) -> (bool, bool) {
        let Some(n) = &mut self.net else { return (false, false) };
        let mut msgs = Vec::new();
        for ev in n.session.poll(&mut self.machine) {
            match ev {
                NetEvent::Connected { peer } => msgs.push((Level::Info, format!("Netplay: {peer} connected"))),
                NetEvent::StateSent { bytes, compressed, .. } => {
                    msgs.push((Level::Info, format!("Netplay: machine sent ({bytes} bytes as {compressed}); playing")))
                }
                NetEvent::StateReceived { bytes, compressed, .. } => msgs.push((
                    Level::Info,
                    format!("Netplay: host's machine received ({bytes} bytes as {compressed}); playing"),
                )),
                NetEvent::Interrupted { silent } => {
                    n.interrupted = true;
                    msgs.push((
                        Level::Warning,
                        format!("Netplay: no word from the other side for {:.1} s", silent.as_secs_f32()),
                    ))
                }
                NetEvent::Resumed => n.interrupted = false,
                NetEvent::Desync { frame, .. } => {
                    msgs.push((Level::Warning, format!("Netplay: the machines differ at frame {frame} (desync)")))
                }
                NetEvent::Disconnected { reason } => {
                    msgs.push((Level::Warning, format!("Netplay: disconnected ({reason:?})")))
                }
                NetEvent::Warning(w) => msgs.push((Level::Warning, format!("Netplay: {w}"))),
                NetEvent::Stats(s) => n.stats = s,
            }
        }
        self.machine.set_frame_skip(false);
        let adv = n.session.advance_frame(&mut self.machine, n.local);
        self.audio_buf.clear();
        n.session.take_audio(&mut self.machine, &mut self.audio_buf);
        let redraw = match adv {
            Advance::Ran { .. } | Advance::Offline => true,
            Advance::Stalled { rolled_back, .. } => rolled_back > 0,
        };
        for (l, m) in msgs {
            self.msg(l, m);
        }
        // The guest may have been switched to the host's model.
        let m = self.machine.model();
        if m != self.status.model {
            self.model_changed(m);
        }
        (adv.ran(), redraw)
    }

    pub(super) fn net_status(&self) -> Option<NetStatus> {
        let n = self.net.as_ref()?;
        let mut stats = n.session.stats();
        if stats.ping_ms.is_none() {
            stats.ping_ms = n.stats.ping_ms;
        }
        Some(NetStatus {
            host: n.host,
            phase: phase_name(n.session.phase()).to_string(),
            peer: n.session.peer().map(|p| p.to_string()),
            local: n.session.local_addr().ok().map(|a| a.to_string()),
            stats,
            interrupted: n.interrupted,
        })
    }

    /// Host: a newly loaded snapshot goes to the guest; a tape needs the
    /// session suspended while it loads.
    pub(super) fn net_after_load(&mut self, kind: zx::LoadKind) {
        let Some(n) = &mut self.net else { return };
        if !n.host {
            return;
        }
        match kind {
            zx::LoadKind::Tape | zx::LoadKind::Disk => {
                if n.session.suspend() {
                    self.msg(Level::Info, "Netplay suspended while the game loads: press Resync when it is ready");
                }
            }
            _ => {
                let _ = n.session.resync(&mut self.machine);
            }
        }
    }
}
