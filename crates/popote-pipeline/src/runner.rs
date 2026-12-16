//! Workers: each stage consumes its own queue with its own concurrency.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use futures::StreamExt;
use popote_store::{ArtifactRecord, ArtifactRow, Job, Status};

use crate::{Context, Outcome, STAGES, Stage, downstream_of, upstream_of};

/// Lease on a claimed job; an interrupted run gives it back after this delay.
const LEASE_SECS: i64 = 900;

#[derive(Debug, Clone)]
pub struct RunOptions {
    /// Stop a stage after this many processed items.
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Clone)]
pub struct StageReport {
    pub processed: usize,
    pub ok: usize,
    pub skipped: usize,
    pub rejected: usize,
    pub failed: usize,
    pub retried: usize,
    pub elapsed: Duration,
}

pub type RunReport = BTreeMap<String, StageReport>;

#[derive(Default)]
struct Counters {
    processed: AtomicUsize,
    ok: AtomicUsize,
    skipped: AtomicUsize,
    rejected: AtomicUsize,
    failed: AtomicUsize,
    retried: AtomicUsize,
}

impl Counters {
    fn report(&self, elapsed: Duration) -> StageReport {
        StageReport {
            processed: self.processed.load(Ordering::Relaxed),
            ok: self.ok.load(Ordering::Relaxed),
            skipped: self.skipped.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            retried: self.retried.load(Ordering::Relaxed),
            elapsed,
        }
    }
}

/// Drain one stage's queue (or run the selection barrier).
pub async fn run_stage(ctx: Arc<Context>, stage: &str, opts: &RunOptions) -> Result<StageReport> {
    if stage == "select" {
        let started = Instant::now();
        let reports = crate::select::run_select(&ctx, None, None)?;
        return Ok(select_report(&reports, started.elapsed()));
    }
    let stage = ctx.stage(stage)?;
    let done = Arc::new(AtomicBool::new(true));
    worker(ctx, stage, opts.clone(), done).await
}

fn select_report(reports: &[crate::SelectReport], elapsed: Duration) -> StageReport {
    let ok: usize = reports.iter().map(|r| r.newly_selected).sum();
    let skipped: usize = reports.iter().map(|r| r.skipped).sum();
    StageReport {
        processed: ok + skipped,
        ok,
        skipped,
        elapsed,
        ..Default::default()
    }
}

impl StageReport {
    fn merge(&mut self, o: &StageReport) {
        self.processed += o.processed;
        self.ok += o.ok;
        self.skipped += o.skipped;
        self.rejected += o.rejected;
        self.failed += o.failed;
        self.retried += o.retried;
        self.elapsed += o.elapsed;
    }
}

/// Run the whole pipeline until there is nothing left to do:
/// 1. cheap stages (fetch, extract) on everything discovered;
/// 2. the `select` barrier picks the best recipes of each source;
/// 3. expensive stages (translate … publish) as an assembly line;
/// 4. back to 2 while rejected/failed recipes free slots in the quota.
pub async fn run_pipeline(ctx: Arc<Context>, opts: &RunOptions) -> Result<RunReport> {
    let stages = ctx.stages()?;
    let split = stages
        .iter()
        .position(|s| s.name() == "translate")
        .unwrap_or(stages.len());
    let (head, tail) = stages.split_at(split);
    let mut report = RunReport::new();
    crate::retract::retract_rejected(&ctx)?;

    assembly_line(&ctx, head, opts, &mut report).await?;
    for _round in 0..20 {
        let started = Instant::now();
        let sel = crate::select::run_select(&ctx, None, None)?;
        let sel_report = select_report(&sel, started.elapsed());
        let new = sel_report.ok;
        report
            .entry("select".into())
            .or_default()
            .merge(&sel_report);
        // Work may also have been queued directly on a later stage
        // (e.g. `stage requeue structure` after a prompt change).
        let mut pending = false;
        for stage in tail {
            pending |= ctx.store.queue_depth(stage.name())? > 0;
        }
        if new == 0 && !pending {
            break;
        }
        assembly_line(&ctx, tail, opts, &mut report).await?;
    }
    Ok(report)
}

/// Run consecutive stages concurrently: a stage stops when its queue is
/// empty and its upstream stage has stopped.
async fn assembly_line(
    ctx: &Arc<Context>,
    stages: &[Arc<dyn Stage>],
    opts: &RunOptions,
    report: &mut RunReport,
) -> Result<()> {
    let flags: Vec<Arc<AtomicBool>> = stages
        .iter()
        .map(|_| Arc::new(AtomicBool::new(false)))
        .collect();
    let mut handles = Vec::new();
    for (i, stage) in stages.iter().cloned().enumerate() {
        let ctx = ctx.clone();
        let opts = opts.clone();
        let upstream_done = if i == 0 {
            Arc::new(AtomicBool::new(true))
        } else {
            flags[i - 1].clone()
        };
        let my_flag = flags[i].clone();
        let name = stage.name();
        handles.push(tokio::spawn(async move {
            let r = worker(ctx, stage, opts, upstream_done).await;
            my_flag.store(true, Ordering::SeqCst);
            (name, r)
        }));
    }
    for h in handles {
        let (name, r) = h.await?;
        report.entry(name.to_string()).or_default().merge(&r?);
    }
    Ok(())
}

async fn worker(
    ctx: Arc<Context>,
    stage: Arc<dyn Stage>,
    opts: RunOptions,
    upstream_done: Arc<AtomicBool>,
) -> Result<StageReport> {
    let started = Instant::now();
    let counters = Arc::new(Counters::default());
    let version = stage.version();
    let concurrency = stage.concurrency().max(1);
    loop {
        if opts
            .limit
            .is_some_and(|l| counters.processed.load(Ordering::Relaxed) >= l)
        {
            break;
        }
        // Read the flag *before* claiming: if upstream was done and the
        // queue is still empty afterwards, nothing more can arrive.
        let upstream_finished = upstream_done.load(Ordering::SeqCst);
        let remaining = opts
            .limit
            .map(|l| l.saturating_sub(counters.processed.load(Ordering::Relaxed)))
            .unwrap_or(usize::MAX);
        let batch = (concurrency * 2).min(remaining).max(1);
        let jobs = ctx.store.claim(stage.name(), batch, LEASE_SECS)?;
        if jobs.is_empty() {
            // Jobs waiting for a retry delay keep the worker alive.
            if upstream_finished && ctx.store.queue_depth(stage.name())? == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        }
        futures::stream::iter(jobs)
            .for_each_concurrent(concurrency, |job| {
                let ctx = ctx.clone();
                let stage = stage.clone();
                let counters = counters.clone();
                let version = version.clone();
                async move {
                    if let Err(e) = process(&ctx, stage.as_ref(), &version, job, &counters).await {
                        tracing::error!(
                            stage = stage.name(),
                            item = job.item_id,
                            "internal error: {e:#}"
                        );
                    }
                }
            })
            .await;
    }
    let report = counters.report(started.elapsed());
    tracing::info!(stage = stage.name(), ?report, "stage finished");
    Ok(report)
}

/// Is the latest artifact of a stage before `stage` a rejection?
/// `history` is in chronological order.
fn rejected_upstream(history: &[ArtifactRow], stage: &str) -> bool {
    STAGES.iter().take_while(|s| **s != stage).any(|up| {
        history
            .iter()
            .rfind(|a| a.stage == *up)
            .is_some_and(|a| a.status == "rejected")
    })
}

async fn process(
    ctx: &Context,
    stage: &dyn Stage,
    version: &str,
    job: Job,
    counters: &Counters,
) -> Result<()> {
    let name = stage.name();
    let item = ctx.store.item(job.item_id)?;

    // Older ok outputs must not resurrect an item that any earlier stage has
    // since rejected (new prompt, new model).
    if rejected_upstream(&ctx.store.history(item.id)?, name) {
        ctx.store.complete(name, item.id)?;
        return Ok(());
    }

    // Input = latest ok output of the upstream stage.
    let (input_hash, input) = match upstream_of(name) {
        Some(up) => match ctx.store.latest_ok(item.id, up)? {
            Some(a) => {
                let hash = a.output_hash.unwrap_or_default();
                let bytes = ctx.store.get_blob(&hash)?;
                (Some(hash), bytes)
            }
            None => {
                // Upstream rejected or not done: nothing to do.
                ctx.store.complete(name, item.id)?;
                return Ok(());
            }
        },
        None => (None, Vec::new()),
    };

    // Idempotence: same version, same input → reuse the previous result.
    if !job.force
        && let Some(prev) = ctx.store.artifact(item.id, name, version)?
        && prev.input_hash == input_hash
        && prev.status != "failed"
    {
        if prev.status == "ok"
            && let Some(next) = downstream_of(name)
        {
            ctx.store.enqueue(next, &[item.id])?;
        }
        ctx.store.complete(name, item.id)?;
        counters.skipped.fetch_add(1, Ordering::Relaxed);
        counters.processed.fetch_add(1, Ordering::Relaxed);
        return Ok(());
    }

    let started = Instant::now();
    let result = stage.run(ctx, &item, &input).await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let mut record = ArtifactRecord {
        item_id: item.id,
        stage: name.into(),
        stage_version: version.into(),
        input_hash,
        output_hash: None,
        status: Status::Ok,
        error: None,
        attempts: job.attempts + 1,
        duration_ms,
    };
    match result {
        Ok(Outcome::Ok(bytes)) => {
            record.output_hash = Some(ctx.store.put_blob(&bytes)?);
            ctx.store.record(&record)?;
            if let Some(next) = downstream_of(name) {
                // A forced recomputation is propagated downstream.
                if job.force {
                    ctx.store.enqueue_forced(next, &[item.id])?;
                } else {
                    ctx.store.enqueue(next, &[item.id])?;
                }
            }
            ctx.store.complete(name, item.id)?;
            counters.ok.fetch_add(1, Ordering::Relaxed);
            tracing::debug!(stage = name, item = item.id, duration_ms, "ok");
        }
        Ok(Outcome::Reject(reason)) => {
            record.status = Status::Rejected;
            record.error = Some(reason.clone());
            ctx.store.record(&record)?;
            crate::retract::retract(ctx, &item)?;
            ctx.store.complete(name, item.id)?;
            counters.rejected.fetch_add(1, Ordering::Relaxed);
            tracing::debug!(stage = name, item = item.id, %reason, "rejected");
        }
        Err(e) => {
            let msg = format!("{e:#}");
            if job.attempts + 1 >= stage.max_attempts() {
                record.status = Status::Failed;
                record.error = Some(msg.clone());
                ctx.store.record(&record)?;
                ctx.store.complete(name, item.id)?;
                counters.failed.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(stage = name, item = item.id, external_id = %item.external_id, "failed: {msg}");
            } else {
                let delay = 15 * 2i64.pow(job.attempts);
                ctx.store.retry_later(name, item.id, &msg, delay)?;
                counters.retried.fetch_add(1, Ordering::Relaxed);
                tracing::info!(stage = name, item = item.id, delay, "retry later: {msg}");
                return Ok(());
            }
        }
    }
    counters.processed.fetch_add(1, Ordering::Relaxed);
    Ok(())
}
