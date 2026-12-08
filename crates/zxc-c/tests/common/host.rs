//! Host C compiler helpers (gcc as the reference for portable programs).
#![allow(dead_code)]

use std::path::Path;
use std::process::Command;
use std::sync::{Condvar, Mutex};

/// At most this many gcc runs at a time in one test binary.
const MAX_GCC: usize = 4;
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

struct Slot;
impl Slot {
    fn take() -> Slot {
        let mut n = RUNNING.lock().unwrap();
        while *n >= MAX_GCC {
            n = FREED.wait(n).unwrap();
        }
        *n += 1;
        Slot
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap() -= 1;
        FREED.notify_one();
    }
}

pub const DRIVER: &str = "#undef main\n#include <stdio.h>\n#include <stdint.h>\nint prog_main(void);\nint main(void) { printf(\"%u\\n\", (unsigned)(uint16_t)prog_main()); return 0; }\n";

pub fn gcc_available() -> bool {
    Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success())
}

/// Compile `src` with gcc (int = 32 bits: only for host-portable programs)
/// and run it; the result of `main` as u16.
pub fn host_result(src: &str, dir: &Path, tag: &str) -> Result<u16, String> {
    let _slot = Slot::take();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let c = dir.join(format!("{tag}.c"));
    let drv = dir.join(format!("{tag}_driver.c"));
    let exe = dir.join(format!("{tag}.exe"));
    std::fs::write(&c, src).map_err(|e| e.to_string())?;
    std::fs::write(&drv, DRIVER).map_err(|e| e.to_string())?;
    let out = Command::new("nice")
        .args(["-n", "10", "gcc", "-std=c99", "-fwrapv", "-funsigned-char", "-O0", "-w", "-Dmain=prog_main"])
        .arg(&c)
        .arg(&drv)
        .arg("-o")
        .arg(&exe)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("gcc failed:\n{}", String::from_utf8_lossy(&out.stderr)));
    }
    let run = Command::new(&exe).output().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&exe);
    let _ = std::fs::remove_file(&c);
    let _ = std::fs::remove_file(&drv);
    if !run.status.success() {
        return Err(format!("host program failed: {:?}", run.status));
    }
    String::from_utf8_lossy(&run.stdout).trim().parse::<u16>().map_err(|e| format!("bad output: {e}"))
}
