//! Compiling regions to machine code: LLVM modules, MCJIT, and the
//! background compiler threads.
//!
//! Every batch (one LLVM module with one function per region) gets its own
//! LLVM context. A finished batch therefore shares nothing with anything
//! else in LLVM and can be moved to the engine's thread, kept as long as one
//! of its functions is in use, and dropped there.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use inkwell::OptimizationLevel;
use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};

use crate::translate::{BlockOut, BlockPlan, ModuleBuilder};

static INIT: std::sync::Once = std::sync::Once::new();

pub(crate) fn init_llvm() {
    INIT.call_once(|| {
        Target::initialize_native(&InitializationConfig::default()).expect("LLVM native target");
    });
}

pub(crate) fn target_machine(level: OptimizationLevel) -> TargetMachine {
    init_llvm();
    let triple = TargetMachine::get_default_triple();
    let target = Target::from_triple(&triple).expect("LLVM target");
    target
        .create_target_machine(
            &triple,
            &TargetMachine::get_host_cpu_name().to_string(),
            &TargetMachine::get_host_cpu_features().to_string(),
            level,
            RelocMode::Default,
            CodeModel::JITDefault,
        )
        .expect("LLVM target machine")
}

/// One LLVM context with one module and its execution engine (which owns
/// the machine code).
pub(crate) struct Batch {
    ee: Option<ExecutionEngine<'static>>,
    module: Option<Module<'static>>,
    cx: *mut Context,
}

// SAFETY: the context is used by nothing but this batch (created for it,
// see compile_batch), so the whole batch can move between threads; it is
// only ever used by one thread at a time.
unsafe impl Send for Batch {}

impl Drop for Batch {
    fn drop(&mut self) {
        self.ee.take();
        self.module.take();
        // SAFETY: `cx` came from Box::into_raw in compile_batch and the
        // module and engine created in it have just been dropped.
        unsafe { drop(Box::from_raw(self.cx)) };
    }
}

/// What to compile: one region.
pub(crate) struct Job {
    pub epoch: u64,
    pub plan: Vec<BlockPlan>,
    /// Stop points (sorted), for repeat instructions and landings.
    pub stops: Vec<u16>,
}

impl Job {
    pub fn insts(&self) -> usize {
        self.plan.iter().map(|b| b.insts.len()).sum()
    }
}

pub(crate) struct Compiled {
    pub epoch: u64,
    pub plan: Vec<BlockPlan>,
    /// Address of `void f(Z80*, Ctx*)`.
    pub func: usize,
    pub outs: Vec<BlockOut>,
}

/// A compiled batch.
pub(crate) struct Done {
    pub batch: Batch,
    pub funcs: Vec<Compiled>,
    pub ir_time: Duration,
    pub opt_time: Duration,
    pub codegen_time: Duration,
}

#[derive(Clone)]
pub(crate) struct Config {
    pub passes: String,
    pub codegen: OptimizationLevel,
}

/// Compile regions into one module and execution engine.
pub(crate) fn compile_batch(jobs: Vec<Job>, cfg: &Config, tm: &TargetMachine) -> Done {
    let t0 = Instant::now();
    let cx: *mut Context = Box::into_raw(Box::new(Context::create()));
    // SAFETY: the context lives until the Batch is dropped, and everything
    // created in it is owned by that Batch (or dropped before this returns).
    let cxr: &'static Context = unsafe { &*cx };
    let mb = ModuleBuilder::new(cxr, "z80");
    let mut names = Vec::with_capacity(jobs.len());
    let mut outs = Vec::with_capacity(jobs.len());
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for job in &jobs {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("r{n}");
        let stops = &job.stops;
        outs.push(mb.region(&name, &job.plan, &|pc| stops.binary_search(&pc).is_ok()));
        names.push(name);
    }
    let module = mb.into_module();
    // Z80JIT_DUMP=dir: write each module's IR (before optimisation) there.
    if let Some(dir) = std::env::var_os("Z80JIT_DUMP") {
        module.print_to_file(std::path::Path::new(&dir).join(format!("z80jit-{}.ll", names[0]))).ok();
    }
    #[cfg(debug_assertions)]
    if let Err(e) = module.verify() {
        module.print_to_stderr();
        panic!("invalid IR: {}", e.to_string());
    }
    let t1 = Instant::now();
    module.run_passes(&cfg.passes, tm, PassBuilderOptions::create()).expect("LLVM passes");
    let t2 = Instant::now();
    let ee = module.create_jit_execution_engine(cfg.codegen).expect("LLVM MCJIT");
    let mut funcs = Vec::with_capacity(jobs.len());
    for ((job, name), outs) in jobs.into_iter().zip(&names).zip(outs) {
        let func = ee.get_function_address(name).expect("compiled function");
        funcs.push(Compiled { epoch: job.epoch, plan: job.plan, func, outs });
    }
    let t3 = Instant::now();
    Done {
        batch: Batch { ee: Some(ee), module: Some(module), cx },
        funcs,
        ir_time: t1 - t0,
        opt_time: t2 - t1,
        codegen_time: t3 - t2,
    }
}

/// Background compiler threads sharing one job queue. Each takes the jobs
/// waiting (up to `batch` jobs and `batch_insts` instructions) and compiles
/// them as one module: big batches amortise LLVM's fixed costs, small ones
/// keep the latency down.
pub(crate) struct Workers {
    tx: Option<Sender<Job>>,
    rx: Receiver<Done>,
    /// Jobs sent and not yet received back.
    pub pending: usize,
}

impl Workers {
    pub fn new(threads: usize, batch: usize, batch_insts: usize, cfg: Config) -> Workers {
        let (tx, jobs) = channel::<Job>();
        let (done_tx, rx) = channel::<Done>();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..threads.max(1) {
            let jobs = jobs.clone();
            let done_tx = done_tx.clone();
            let cfg = cfg.clone();
            std::thread::Builder::new()
                .name("z80-jit compiler".into())
                .spawn(move || {
                    let tm = target_machine(cfg.codegen);
                    loop {
                        let mut list = Vec::new();
                        {
                            let q = jobs.lock().unwrap();
                            let mut insts = 0;
                            match q.recv() {
                                Ok(j) => {
                                    insts += j.insts();
                                    list.push(j);
                                }
                                Err(_) => return, // engine dropped
                            }
                            while list.len() < batch && insts < batch_insts {
                                match q.try_recv() {
                                    Ok(j) => {
                                        insts += j.insts();
                                        list.push(j);
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        let done = compile_batch(list, &cfg, &tm);
                        if done_tx.send(done).is_err() {
                            return;
                        }
                    }
                })
                .expect("compiler thread");
        }
        Workers { tx: Some(tx), rx, pending: 0 }
    }

    pub fn send(&mut self, job: Job) {
        self.pending += 1;
        self.tx.as_ref().unwrap().send(job).expect("compiler thread alive");
    }

    /// A finished batch, if any.
    pub fn try_recv(&mut self) -> Option<Done> {
        if self.pending == 0 {
            return None;
        }
        match self.rx.try_recv() {
            Ok(d) => {
                self.pending -= d.funcs.len();
                Some(d)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => panic!("z80-jit compiler thread died"),
        }
    }

    /// Wait for everything sent so far (tests).
    pub fn wait_all(&mut self) -> Vec<Done> {
        let mut v = Vec::new();
        while self.pending > 0 {
            let d = self.rx.recv().expect("compiler thread alive");
            self.pending -= d.funcs.len();
            v.push(d);
        }
        v
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // Closing the queue ends the threads once they finish their batch.
        self.tx.take();
    }
}
