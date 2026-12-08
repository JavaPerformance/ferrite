# zx-netplay

Rollback netplay for Ferrite: two people on two computers play the same
ZX Spectrum, each with instant local controls, over a plain UDP connection.
It is GGPO-style netplay. The guest gets the host's machine state. After
that, each side sends only its own player's input for each frame. A side
never waits for the other's input: it predicts it, runs the frame, and
re-runs the frames since if the prediction was wrong. `zx::Machine` is
deterministic, so both machines go through exactly the same frames.

Only `std` is used (no dependencies besides `zx`). The state transfer uses
a small built-in LZ77 compressor (`src/compress.rs`).

## Using it (frontend)

```rust
use zx_netplay::{Session, Options, Input, Event, Advance};

// Host (player 1):
let mut s = Session::host("0.0.0.0:7777".parse()?, Options::default())?;
// Guest (player 2):
let mut s = Session::join("203.0.113.5:7777".parse()?, Options::default())?;

// Once per frame (50 Hz), from the emulation thread, *instead of* run_frame:
for ev in s.poll(&mut machine) { /* Connected, StateReceived, Desync, Disconnected, Stats ... */ }
let adv = s.advance_frame(&mut machine, my_input);   // may roll back, then runs one frame
if adv.ran() { /* present machine.framebuffer() */ }   // Stalled: show the last picture again
s.take_audio(&mut machine, &mut audio);             // instead of machine.take_audio
```

`my_input` is an `Input { keys: [u8; 8], joystick: u8 }`. `keys` is the key
matrix (one byte per half-row, bit set = pressed, the layout of
`Machine::key_matrix`). `joystick` uses the Kempston bits (`zx::JOY_*`).
Keep one `Input` for the local player and update it from key events with
`input.set_key(Key, down)`. Do not read it back from `machine.key_matrix()`:
that also contains the other player's keys.

Rules while a session is running:

* Do not change the machine except through the session. That rules out
  `run_frame`, `key`/`joystick`/`mouse`, loading files, reset, poke, cheats,
  and debugger breakpoints. The session sets the whole input every frame;
  anything else makes the two machines differ (desync).
* To change the game, the host either loads a snapshot and calls
  `session.resync(&mut machine)`, or calls `session.suspend()`. While
  suspended, `advance_frame` runs the host's machine alone, so a tape can
  load (the machine's own `LOAD ""` auto-typing works then). When the game
  is ready, the host calls `resync`. The guest waits with a frozen picture
  meanwhile.
* The host's emulation-relevant machine options are imposed on the guest:
  issue 2, tape fast-load/auto-play/accelerate, Kempston mouse, ULAplus,
  late timings, TurboSound, AY on 48K, Specdrum, Covox, AY chip type and
  CPU speed. Volumes and stereo stay local.
* Frame skip must not be on when calling `advance_frame` (the session turns
  it on only for re-simulated frames and off again).

Other calls: `stats()`, `phase()`, `frame()`, `confirmed_frame()`,
`set_input_delay(n)`, `set_ports(..)` (host; applies at the next resync),
`request_resync()` (guest), `settle()` (applies late corrections without
running a frame, e.g. while paused), `disconnect()` (also done on drop),
and `input_log()` (with `Options::keep_input_log`: all confirmed inputs of
the epoch plus its start state, and `InputLog::replay` reproduces the
session's machine offline).

`Options` (defaults in brackets):

* `input_delay` [2] is the number of frames between a key press and the
  machine seeing it (0-8). Each frame of delay hides 20 ms of latency, so
  fewer frames get rolled back.
* `max_rollback` [8] is the rollback window: at most this many frames of
  the peer's input are predicted (0-30). Past that, the side waits. 0 gives
  delay-only lockstep.
* `ports` [Kempston, Sinclair1] is the host's choice of joystick interface
  for each player (`None`, `Kempston`, `Sinclair1` = keys 6-0,
  `Sinclair2` = keys 1-5, `Cursor`, `Fuller`). The machine sees the OR of
  both key matrices. Two players on the same interface are ORed too.
* `check_interval` [60], `resync_on_desync` [true]: see "Desync
  detection".
* `time_sync` [on].
* Timeouts: `interrupt_timeout` [1 s] reports `Interrupted`,
  `disconnect_timeout` [5 s] drops the connection, and `connect_timeout`
  [10 s] gives up joining.
* `stats_interval` [1 s], `bind` (the guest's local address), and `clock`
  (`Clock::System`, or a manual clock for simulations).

## Session lifecycle

```
host:  Listening --Hello--> Synchronizing --all chunks acked--> Running <-> Synchronizing (resync)
                                                                   |  \--suspend--> Suspended --resync--> Synchronizing
guest: Connecting --Welcome--> Synchronizing --state loaded--> Running
either: Bye / timeout -> host back to Listening (a new guest may join), guest Closed
```

* Listening (host): `advance_frame` runs the host's machine with the local
  input alone (`Advance::Offline`), so the host can play or set up while
  waiting. The same happens in Suspended and Closed.
* On a guest's Hello, the host prepares its machine for sending:
  * it ejects the tape, with a warning (tapes are not shared);
  * it warns about a custom ROM, inserted disks or a DivMMC;
  * it stops RZX playback or recording;
  * it releases keys and mouse buttons;
  * it does a `save_state`/`load_state` round trip, which clears what the
    state format does not capture, such as pending auto-typing or a
    half-finished frame.

  Then it takes `save_state()` and sends it. The guest ejects its own tape,
  drops a custom ROM, applies the host's machine options and loads the
  state. It then checks that its own `save_state()` hashes the same as the
  host's. Both start at frame 0 of the new epoch. The guest starts about
  half a round trip earlier, and time sync evens that out.
* An epoch is one state transfer and the play that follows it. Every packet
  after the handshake carries the connection id and the epoch, so packets
  from an older epoch or another connection are ignored.

## Protocol

UDP, all integers little-endian. Every datagram starts with `"FeNP"`, the
protocol version (1), and a kind byte. Datagrams are at most 1280 bytes, so
they fit any MTU with IPv6 and tunnel headers.

| kind | name | direction | body |
|---|---|---|---|
| 1 | Hello | guest to host | `nonce u32` (resent every 250 ms until answered; this layout never changes between versions) |
| 2 | Welcome | host to guest | `nonce u32, conn u32` (random connection id) |
| 3 | Reject | host to guest | `nonce u32, reason u8` (1 = other protocol version, 2 = host busy) |
| 4 | Chunk | host to guest | `conn u32, epoch u16, index u16, count u16, data[<=1180]` |
| 5 | ChunkAck | guest to host | `conn u32, epoch u16, count u16, bitmap[ceil(count/8)]` |
| 6 | Inputs | both ways | see below |
| 7 | Bye | both ways | `conn u32` (sent 3 times) |
| 8 | ResyncRequest | guest to host | `conn u32, epoch u16` |
| 9 | Hold | host to guest | `conn u32, epoch u16` (every 250 ms while suspended; the guest answers with an empty ChunkAck as keepalive) |

**State transfer.** The blob consists of a header and the compressed
state. The header holds a hash of the raw state (FNV-1a 64), the raw
length, the two joystick ports, the check interval and the machine options
(`flags u16, ay_chip u8, cpu_speed u32`). The blob is cut into 1180-byte
chunks.

* The host sends at most 16 not-yet-acknowledged chunks per poll. It
  resends a chunk after 1.5 x RTT (at least 60 ms; 250 ms before any RTT is
  known).
* The guest answers every poll in which chunks arrived with the full bitmap
  of chunks it has, and repeats it every 100 ms.
* When the transfer is complete, the guest decompresses the blob, verifies
  the length and hash, loads the state and starts playing.
* An Inputs packet of the new epoch from the guest also tells the host the
  transfer is complete (in case the last ack was lost).
* Duplicate chunks after completion are re-acknowledged.
* Sizes: a 48K state (49 KB) and a 128K state (131 KB) usually compress to
  a few KB. The 128K test program's state is 748 bytes.

**Inputs packet.** Sent once per `advance_frame`, and from `poll` as a
keepalive if nothing was sent for 30 ms.

```
conn u32, epoch u16,
frame u32        sender's current frame
ack u32          how many of the receiver's inputs the sender has (contiguous from 0)
advantage i16    sender's smoothed frame advantage, 1/100 frames
ts u32, echo_ts u32, echo_hold u16    RTT: sender's ms clock, the last ts it got from us, and how long it held it
start u32, runs u8, runs x (len u8, input 9 bytes)    the sender's inputs for frames start.. (run-length coded)
checks u8, checks x (frame u32, hash u64)             the sender's latest 2 state hashes
```

Each packet carries all of the sender's inputs from the receiver's last ack
up to its newest frame (at most 120). A lost packet is therefore repaired
by the next one, 20 ms later. Duplicates and late packets are harmless
because inputs are stored by frame number. Only contiguous inputs are
accepted, so "everything below `remote.end()` is final" always holds. The
average packet is about 71 bytes, which comes to about 3.5 KB/s in each
direction plus UDP/IP headers.

**Robustness.** Undecodable or foreign datagrams are dropped. Packets from
another connection id or an older epoch are dropped too. The host follows
the guest's address if it changes mid-session (for example, a NAT
re-mapping): the connection id vouches for it. A second guest gets
`Reject(Busy)`, and a Hello of another protocol version gets
`Reject(Version)`. If the peer is silent for 1 s, the session reports
`Interrupted` (and `Resumed` when it hears from the peer again). After 5 s
it reports `Disconnected { Timeout }`.

## Rollback

Per epoch, each side keeps the following:

* Its local inputs. Frame `f + input_delay` gets the input passed while
  frame `f` runs. Frames `0..delay` are empty. When the delay changes
  mid-game, a gap is filled by repeating the last input, and an overlap
  makes the side skip inputs until it catches up.
* The peer's inputs, contiguous from frame 0.
* A ring of `max_rollback + 2` slots holding, for each recent frame, the
  peer input that was used and (where needed) the `save_state()` from the
  start of that frame. A state is kept only for frames run on a
  prediction, because only those can be rolled back to, and for check
  frames. Frames whose peer input was already known never need a state.

`advance_frame(machine, input)` does the following:

1. **Wait?**
   * If `frame >= peer_inputs_end + max_rollback`, the side would predict
     too far ahead and returns `Stalled { WaitingForPeer }`.
   * Otherwise, if time sync says this side is ahead, it returns
     `Stalled { TimeSync }`.

   The local input of a stalled call is dropped, because frame `f + delay`
   must get the input of the call that runs frame `f`.
2. **Roll back** if an arriving peer input differed from the prediction
   used for its frame (marked in `poll`, at the earliest such frame):
   * load that frame's state;
   * re-run up to the present with the corrected inputs, using the new
     prediction for frames still unknown;
   * turn frame skip on for re-runs, except that the last re-run frame is
     drawn if no new frame follows (a stall);
   * re-save the states that are still needed.
3. **Run** the new frame: save its state if needed, set both players'
   inputs (`apply_inputs`), `run_frame`.
4. Hash newly confirmed check frames, log confirmed inputs, drop data
   nobody needs any more, and send an Inputs packet.

The prediction is the peer's last known input, repeated. Inputs are
levels (keys held), so that is right most of the time. `apply_inputs` does
`release_all_keys` and then presses each key set in either player's
matrix. It also sets all five joystick interfaces every frame, idle ones
to 0. The machine's input is therefore a pure function of the two inputs.
This matters because `save_state` does not contain the key/joystick state:
after a `load_state` the next frame's inputs define it completely.

Costs are small. On the test program, `save_state` takes about 1 us,
`load_state` about 20 us, a frame about 70 us and a skipped frame about
57 us. Hashing a 128K state takes about 0.1 ms (unoptimized test profile).
An 8-frame rollback costs well under a millisecond even for busy games
(Ferrite runs at about 340x real time).

**Time sync.** The goal is that both sides run the same frame at the same
moment. When an Inputs packet arrives, a side estimates the peer's current
frame as `peer_frame + (RTT/2) / 20 ms`. Its `local_advantage` is its own
frame minus that estimate (exponentially smoothed, alpha 0.1). The peer
reports its own advantage in every packet. If
`(local - remote) / 2 >= 1` frame, this side waits one frame. It waits at
most once per 15 frames and assumes the wait worked until fresh samples
say otherwise. The side that is behind never waits. The total rollback
depth of the two sides is fixed by the latency and delay. Time sync only
splits it evenly, which keeps either side from running into its window.

## Audio

Sound for a frame is produced while it runs. Re-run frames were already
heard, as predicted, so their sound is discarded: at the start of a
rollback the session moves the machine's not-yet-taken sound into its own
buffer, and after the re-runs it throws away what they produced.
`Session::take_audio` returns that buffer plus the machine's sound. Each
displayed frame therefore delivers exactly one frame of samples, and
rollbacks neither duplicate nor drop sound. What is heard is the predicted
sound of mispredicted frames. When a prediction was wrong this can give a
small glitch, which is the usual rollback compromise. A stalled call
produces no sound, so the frontend's audio buffer should keep about 2
frames of headroom or fill gaps with silence.

## Desync detection

Every `check_interval` frames (60 by default, set by the host), each side
hashes the state saved at the start of frame `c` with FNV-1a 64 over the
`save_state` bytes. It does so once that state is final: the inputs of all
frames before `c` are confirmed and no rollback is pending. The last two
hashes ride along in every Inputs packet. A mismatch gives
`Event::Desync { epoch, frame, local, remote }` on both sides, reported
once per frame.

If `resync_on_desync` is set, the host then sends a fresh state
automatically, at most 3 times per connection. That limit avoids endless
resyncs when something unsharable, such as a custom ROM, makes every check
fail. The guest can ask for a fresh state with `request_resync()`.

## Ports and NAT

There is no NAT traversal and no relay: the guest connects directly to
`host-ip:port`. The default port is 7777 (`zx_netplay::DEFAULT_PORT`).

* **Host behind a router:** forward UDP port 7777 (or the one you chose)
  to the host computer's LAN address. Then give the guest your public IP;
  "what is my IP" sites show it. Allow the program through the host's
  firewall.
* **Guest:** needs nothing. It sends from an ephemeral port, and the
  replies come back through its NAT's mapping. Packets flow every frame
  (every 250 ms while suspended), so the mapping does not expire. If it
  changes anyway, the host follows the new address.
* **IPv6** works if both sides have it (`[2001:db8::1]:7777`), usually
  without any forwarding, but the host's firewall must allow inbound UDP.
* Carrier-grade NAT on the host side (common on mobile and some ISPs)
  makes hosting impossible. Then the other player hosts, or both use a VPN
  such as Tailscale, ZeroTier or WireGuard and connect to its addresses.
* Latency guide: up to about 60 ms one-way, the defaults are fine. Around
  100 ms it still works with 2 frames of delay. At 150 ms or more, use
  `input_delay` 3-4 and/or `max_rollback` 12: see the test table below.

## Tests

`cargo test -p zx-netplay -- --nocapture` (all numbers below are from
that). The test program, `PROG` in `tests/netplay.rs`, is an IM 2 loop. In
every frame it reads all 8 half-rows and the Kempston port and XORs them
into screen memory at a pointer that moves by an input-dependent amount.
It also pages a 128K bank chosen by the result and adds to a counter in
it, so any input difference on any frame changes memory for good. Each
player holds random key and joystick combinations for 1-15 frames
(nothing 30% of the time).

Every convergence test ends the same way:

* both machines' `save_state()` are byte-identical;
* the two input logs are identical;
* a third machine replaying the confirmed inputs offline from the epoch's
  start state (`InputLog::replay`) is byte-identical too;
* there were no desync events.

Most tests use `sim::MemNetwork` with `sim::Lossy`, where the latency,
jitter, loss, duplication and reordering are given in the tables below, on
a manual clock with ticks of 20 ms. They are deterministic and run faster
than real time. Two tests use real localhost UDP.

| test | frames | result |
|---|---|---|
| perfect network, delay 2 | 3000 | identical; 0 rollbacks; 49 hash checks |
| bad networks (table below) | 3000 each | identical in all 8 cases |
| hello.tap in a 48K, both players typing at random into BASIC, 60±20 ms, 5% loss | 2000 | identical; host tape ejected with a warning |
| 128K state transfer over 100±30 ms, 20% loss, 5% dup, 10% reorder | 1000 | 131 228-byte state sent as 748 bytes in 600 ms; guest switched to 128K; identical; the program used ≥ 4 RAM banks |
| resync after the host switches to another machine (48K to 128K) | 300 + 600 | guest gets epoch 2; identical |
| suspend, reset, load hello.tap via LOAD "" on the host alone for 12 s (longer than the timeout), resync | 200 + 300 | no disconnect; BASIC program loaded; identical |
| input delay changed mid-game (2→4→0→2 / 2→1→3) | 2000 | identical |
| lockstep (`max_rollback` 0, delay 4, 30 ms) | 1000 | 0 rollbacks; identical |
| desync injection (guest pokes RAM every frame from frame 200, checks every 30 frames) | | reported at frame 210 on both sides; host auto-resyncs (epoch 2); identical again afterwards |
| desync without auto-resync (one poke at frame 100, checks every 10) | | reported at frame 100 on both sides with swapped hashes; no resync |
| busy host, protocol version mismatch, graceful leave, rejoin, silent peer, unreachable host | | `Reject(Busy)`; `Reject(Version)` byte-exact; `PeerLeft` at once and the host back to Listening; a new guest joins (epoch 2) and converges; silent guest: `Interrupted` after 1000 ms, `Timeout` after 5000 ms, host waiting meanwhile (241 stalled frames); unreachable host: `Timeout` after 10 s |
| real UDP, one thread, unpaced, delay 0 | 3000 | identical in 0.4-0.9 s; 332 rollbacks of depth 1 |
| real UDP, two threads at 50 fps, `Lossy` 35±15 ms, 5% loss, 2% dup, 3% reorder | 750 | identical; RTT 117-130 ms; 60-88 rollbacks per side; max depth 2-6; no waits (varies run to run, real time) |

Bad networks, with 3000 frames per side. "Rollbacks" counts rollbacks and
frames re-run. Waits are frames stalled waiting for the peer, plus
time-sync stalls.

| link (each way) | delay | window | host rollbacks / re-run / max | guest rollbacks / re-run / max | waits h/g | ping |
|---|---|---|---|---|---|---|
| 0 ms | 0 | 8 | 0 / 0 / 0 | 327 / 327 / 1 | 0 / 0 | 20 ms |
| 30±10 ms, 2% loss | 1 | 8 | 330 / 335 / 2 | 339 / 696 / 4 | 0 / 0+2 | 100 ms |
| 50±20 ms, 5% loss, 5% dup, 5% reorder | 2 | 8 | 352 / 571 / 4 | 331 / 862 / 6 | 0 / 0+3 | 162 ms |
| 100±30 ms, 10% loss, 3% dup, 5% reorder | 2 | 8 | 346 / 1742 / 8 | 340 / 1728 / 8 | 2 / 7+1 | 275 ms |
| 150 ms, 20% loss, 5% dup, 10% reorder | 2 | 8 | 341 / 2202 / 8 | 356 / 2292 / 8 | 138+3 / 148+1 | 350 ms |
| 150±50 ms, 20% loss, 10% dup, 10% reorder | 4 | 8 | 322 / 1843 / 8 | 329 / 1932 / 8 | 57+2 / 64+5 | 388 ms |
| same | 3 | 12 | 315 / 2335 / 10 | 333 / 2121 / 10 | 0 / 5+4 | 395 ms |
| asymmetric 10 ms / 140 ms, 10% loss | 2 | 8 | 322 / 1007 / 5 | 339 / 1062 / 5 | 0 / 2+3 | 200 ms |

The reported ping is the round trip as the application sees it. It
includes the wait until the receiving side's next `poll`, up to one frame
per side, which is why a 0 ms link shows 20 ms. The whole suite runs in
about 16 s, most of it the 15 s real-time UDP test.

## Known gaps

* **No spectators.** Only two players are supported.
* **Media is not shared.** Tapes are ejected when the state is taken, so
  load the game first, or use `suspend` and then `resync`. Multi-load
  games then fail to load on both sides alike. +3 disk contents, DivMMC
  firmware and SD cards, and custom ROMs or Interface 2 cartridges are not
  transferred either (the session warns). A game that uses them desyncs,
  which is detected and, up to 3 times, repaired by a resync.
* **`zx` state gaps.** `save_state` (format v2) does not capture some
  CPU-visible state:
  * the Timex SCLD register (port 0xFF);
  * the second AY of a TurboSound and the chip selection;
  * the +3 FDC controller state;
  * the tape position inside a block.

  A rollback across a change of these can desync. Again, this is detected
  and repaired by resync. Fixing it belongs in `zx::state`.
* **The frontend contract is not enforced.** The session cannot see
  breakpoints, frame skip or direct `key()` calls; it only documents them.
  The Kempston mouse is not carried over netplay.
* **The same Ferrite build is needed on both sides.** The protocol version
  covers the wire format only. A different emulator version shows up as a
  state load error or a desync.
* **Time sync works by skipping whole frames.** There is no gradual speed
  adjustment, so each time-sync stall means 20 ms without new sound or
  picture. `Stats::frame_advantage` is exposed for a frontend that would
  rather nudge its frame rate.
* **No security.** There is no encryption and no authentication. The
  connection id is a 32-bit random token against stray packets, not
  against attackers on the path. Play with people you trust.
* **Counter wrap-around.** Frame counters are u32 (2.7 years at 50 Hz) and
  epochs are u16 with wrapping comparison.
