pub mod branch;
mod bugs;
pub mod check;
#[cfg(feature = "compose")]
pub mod compose;
pub mod confirm;
mod confirm_text;
pub mod doctor;
pub mod exec;
mod exec_files;
pub mod failures;
pub mod gc;
mod gc_files;
mod gc_report;
pub mod init;
pub mod inspect;
pub mod json_out;
pub mod output;
pub mod replay;
mod run_on;
pub mod search_output;
mod search_output_text;
pub mod serve;
mod serve_webhook;
mod sweep_note;
pub mod targets;
pub mod test;
pub mod token;
pub mod trials;
pub mod worker;

use crate::cli::{Cli, Command};
use crate::ctx::{CmdResult, Ctx};
use hairspring_engine::config::Config;
use hairspring_engine::engine::Engine;
use hairspring_engine::erased::Registry;
use std::io::Write;
use std::sync::Arc;

/// Builds the engine with every backend compiled into this binary.
pub fn build_engine(registry: Arc<Registry>, config: Config) -> Engine {
    let engine = Engine::new(registry, config)
        .with_backend(Arc::new(hairspring_hermit::HermitBackend::from_env()))
        .with_backend(Arc::new(hairspring_wasm::WasmBackend::new(
            hairspring_wasm::WasmSettings::default(),
        )));
    #[cfg(feature = "dhyve")]
    let engine = engine.with_backend(Arc::new(
        hairspring_dhyve::DhyveBackend::new().with_build(crate::cli::VERSION),
    ));
    engine
}

pub fn dispatch(
    cli: Cli,
    registry: Registry,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    if let Command::Init = cli.command {
        return init::run(&cli.config, out);
    }
    #[cfg(feature = "compose")]
    if let Command::Compose { command } = &cli.command {
        return compose::run(command, out, err);
    }
    let ctx = Ctx::load(registry, &cli.config, cli.db.clone())?;
    match cli.command {
        Command::Init => unreachable!("handled above"),
        Command::Targets(a) => targets::run(&ctx, &a, out),
        Command::Check(a) => check::run(&ctx, &a, out, err),
        Command::Branch(a) => branch::run(&ctx, &a, out, err),
        Command::Exec(a) => exec::exec(&ctx, &a, out, err),
        Command::Copy(a) => exec::copy(&ctx, &a, out, err),
        Command::Test(a) => test::run(&ctx, &a, out, err),
        Command::Replay(a) => replay::run(&ctx, &a, out, err),
        Command::Confirm(a) => confirm::run(&ctx, &a, out, err),
        Command::Doctor(a) => doctor::run(&ctx, &a, out),
        Command::Gc(a) => gc::run(&ctx, &a, out, err),
        Command::Results(a) => inspect::results(&ctx, &a, out),
        Command::Show(a) => inspect::show(&ctx, &a, out),
        Command::Bugs(a) => bugs::run(&ctx, &a, out),
        Command::Trials(a) => trials::run(&ctx, &a, out),
        Command::Output(a) => output::run(&ctx, &a, out),
        Command::Failures(a) => failures::run(&ctx, &a, out),
        Command::SearchOutput(a) => search_output::run(&ctx, &a, out),
        Command::Bundle { command } => inspect::bundle(&ctx, &command, out),
        Command::Serve(a) => serve::run(&ctx, &a, out),
        Command::Worker(a) => worker::run(&ctx, &a, out),
        Command::Mcp => serve::run_mcp_stdio(&ctx),
        Command::Token(a) => token::run(&a, out),
        #[cfg(feature = "compose")]
        Command::Compose { .. } => unreachable!("handled above"),
    }
}
