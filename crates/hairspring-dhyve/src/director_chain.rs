//! A chained restore's second stop. The restore is resumed as `Restore` does; the connection then stays open, and the VM's
//! next READY is the second stop: it must carry `stop_seq` exactly one past the restore's (fail closed; a restore sets
//! `next_stop_seq = stop_seq + 1`, a reading of source nobody has run). The callback (the save) runs once, the log must
//! still show the stop held, and only then is SHUTDOWN sent. Any other READY gets no callback and no SHUTDOWN.
use super::Mode;
use super::{
    close, poll_event, shutdown_and_close, ChainOutcome, CloseWhy, Context, ControlError, OnReady,
    Report,
};
use crate::runlog::RestoreScanKeys;
use crate::wire::{Kind, Message};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;

/// Waits for the second stop (up to `second_stop_limit` after the endpoint was started, which is just before the VM program) and answers it. `pending` is a READY
/// that arrived while the log was still being read.
pub(super) fn second_stop(
    ctx: &Context,
    conn: &mut UnixStream,
    keys: &RestoreScanKeys,
    mut pending: Option<Message>,
    on_ready: &mut OnReady,
    report: &mut Report,
) -> Result<(), ControlError> {
    let mut closed = false;
    loop {
        if let Some(event) = pending.take() {
            if let Some(done) = answer(ctx, conn, keys, &event, on_ready, report) {
                return done;
            }
            continue;
        }
        if closed {
            return Err(ControlError::Lost(
                "the VM closed the connection".to_string(),
            ));
        }
        let exited = ctx.vm_exited.load(Ordering::SeqCst);
        if exited || ctx.started.elapsed() >= ctx.spec.second_stop_limit {
            report.chain = Some(ChainOutcome::NoSecondStop);
            let why = if exited {
                CloseWhy::Exited
            } else {
                CloseWhy::Limit
            };
            close(report, conn, why);
            return Ok(());
        }
        if ctx.cancelled() {
            return Err(ControlError::Cancelled);
        }
        pending = poll_event(ctx, conn, &mut closed)?;
    }
}

/// `Some(result)` when `event` ends the endpoint's work; `None` for a kind that is ignored.
fn answer(
    ctx: &Context,
    conn: &mut UnixStream,
    keys: &RestoreScanKeys,
    event: &Message,
    on_ready: &mut OnReady,
    report: &mut Report,
) -> Option<Result<(), ControlError>> {
    let wanted = if ctx.spec.mode == Mode::StopAt {
        Kind::Stopped
    } else {
        Kind::Ready
    };
    match event.kind() {
        Some(kind) if kind == wanted => {
            report.ready += u32::from(kind == Kind::Ready);
            report.second_event = Some(*event);
            Some(second_ready(ctx, conn, keys, event, on_ready, report))
        }
        // A stop of the other kind than the one waited for.
        Some(Kind::Stopped | Kind::Ready) => {
            report.stopped += 1;
            report.chain = Some(ChainOutcome::Stopped);
            Some(shutdown_and_close(ctx, conn, event, report, false))
        }
        _ => None,
    }
}

fn second_ready(
    ctx: &Context,
    conn: &mut UnixStream,
    keys: &RestoreScanKeys,
    event: &Message,
    on_ready: &mut OnReady,
    report: &mut Report,
) -> Result<(), ControlError> {
    if keys.stop_seq.checked_add(1) != Some(event.stop_seq) {
        report.chain = Some(ChainOutcome::WrongSeq);
        close(report, conn, CloseWhy::Other);
        return Ok(());
    }
    ctx.saving.store(true, Ordering::SeqCst);
    let saved = on_ready(event);
    ctx.saving.store(false, Ordering::SeqCst);
    if let Err(why) = saved {
        report.callback_failure = Some(why);
        report.chain = Some(ChainOutcome::CallbackFailed);
        close(report, conn, CloseWhy::Incomplete);
        return Ok(());
    }
    let result = shutdown_and_close(ctx, conn, event, report, true);
    report.chain = Some(if report.shutdown_sent {
        ChainOutcome::ShutDown
    } else {
        ChainOutcome::NotHeld
    });
    result
}
