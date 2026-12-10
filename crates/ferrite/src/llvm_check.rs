//! Release check executed from the installed Studio, without graphics or audio.
use std::time::Duration;
use zx::{Machine, Model};

pub fn run() -> Result<(), String> {
    let mut machine = Machine::new(Model::Spectrum48k);
    let engine = z80_jit::LlvmEngine::with_options(z80_jit::Options { background: false, ..Default::default() });
    machine.set_engine(Box::new(engine));
    machine.set_cpu_speed(8);
    // LD B,100 / XOR A / INC A / DJNZ back to INC / LD (9000h),A / HALT.
    for (offset, byte) in [0x06, 100, 0xAF, 0x3C, 0x10, 0xFD, 0x32, 0x00, 0x90, 0x76].into_iter().enumerate() {
        machine.poke(0x8000 + offset as u16, byte);
    }
    machine.cpu_mut().pc = 0x8000;
    machine.run_frame();
    if machine.peek(0x9000) != 100 || machine.compiled_calls() == 0 {
        return Err("Warp did not execute the compiled Z80 loop correctly".into());
    }
    println!("Warp passed (native code entries: {})", machine.compiled_calls());

    let mut machine = Machine::new(Model::Spectrum48k);
    for _ in 0..120 {
        machine.run_frame();
    }
    let mut program = zx_basic::compile_listing("10 LET a=6\n20 POKE 36864,a*7")
        .map_err(|e| format!("Native BASIC compilation failed: {e}"))?;
    machine.set_cpu_held(true);
    for _ in 0..50 {
        if let zx_basic::RunState::Finished(report) = program.run(&mut machine, Duration::from_millis(20)) {
            if report.code != '0' || machine.peek(0x9000) != 42 {
                return Err(format!("Native BASIC failed: {} (byte {})", report.message, machine.peek(0x9000)));
            }
            println!("Native Sinclair BASIC passed (POKE wrote 42)");
            return Ok(());
        }
        machine.run_frame();
    }
    Err("Native BASIC did not finish".into())
}
