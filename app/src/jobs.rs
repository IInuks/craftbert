//! Long-running work as tokio tasks with ids, `job_progress` events and cancel.

use crate::error::{ApiError, ApiResult};
use crate::host::Host;
use crate::util;
use serde::Serialize;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Job {
    pub id: String,
    pub title: String,
    pub instance_id: Option<String>,
    pub stage: String,
    pub done: f64,
    pub total: f64,
    pub unit: &'static str,
    pub speed_bps: Option<f64>,
    pub state: &'static str,
    pub error: Option<String>,
    pub started: String,
}

type Cleanup = Box<dyn FnOnce() + Send>;

struct Entry {
    job: Job,
    abort: Option<tokio::task::AbortHandle>,
    on_cancel: Option<Cleanup>,
    last_emit: Option<Instant>,
    // speed measurement (bytes)
    speed_mark: Option<(Instant, f64)>,
}

/// Keeps running + recent jobs (max 50).
pub struct Jobs {
    host: Arc<dyn Host>,
    inner: Mutex<(Vec<String>, HashMap<String, Entry>)>,
}

const KEEP: usize = 50;
const EMIT_EVERY: Duration = Duration::from_millis(200);

impl Jobs {
    pub fn new(host: Arc<dyn Host>) -> Arc<Self> {
        Arc::new(Self {
            host,
            inner: Mutex::new((Vec::new(), HashMap::new())),
        })
    }

    pub fn list(&self) -> Vec<Job> {
        let g = self.inner.lock().unwrap();
        g.0.iter().rev().filter_map(|id| g.1.get(id)).map(|e| e.job.clone()).collect()
    }

    #[cfg(test)]
    pub fn get(&self, id: &str) -> Option<Job> {
        self.inner.lock().unwrap().1.get(id).map(|e| e.job.clone())
    }

    #[cfg(test)]
    pub fn running_for(&self, instance_id: &str) -> bool {
        let g = self.inner.lock().unwrap();
        g.1.values()
            .any(|e| e.job.state == "running" && e.job.instance_id.as_deref() == Some(instance_id))
    }

    fn emit(&self, job: &Job) {
        self.host.emit("job_progress", serde_json::to_value(job).unwrap_or_default());
    }

    /// Spawns `work` as a job. `work` gets a [`JobCtx`] for progress updates.
    /// The returned id can be used with [`Jobs::cancel`].
    pub fn spawn<F, Fut>(self: &Arc<Self>, title: impl Into<String>, instance_id: Option<String>, unit: &'static str, work: F) -> String
    where
        F: FnOnce(JobCtx) -> Fut,
        Fut: Future<Output = ApiResult<()>> + Send + 'static,
    {
        let id = util::random_id("job");
        let job = Job {
            id: id.clone(),
            title: title.into(),
            instance_id,
            stage: "Startet".into(),
            done: 0.0,
            total: 0.0,
            unit,
            speed_bps: None,
            state: "running",
            error: None,
            started: util::now_iso(),
        };
        {
            let mut g = self.inner.lock().unwrap();
            g.0.push(id.clone());
            g.1.insert(
                id.clone(),
                Entry {
                    job: job.clone(),
                    abort: None,
                    on_cancel: None,
                    last_emit: None,
                    speed_mark: None,
                },
            );
            // forget old finished jobs
            while g.0.len() > KEEP {
                let Some(pos) = g.0.iter().position(|j| g.1.get(j).is_some_and(|e| e.job.state != "running")) else {
                    break;
                };
                let old = g.0.remove(pos);
                g.1.remove(&old);
            }
        }
        self.emit(&job);
        let ctx = JobCtx {
            jobs: self.clone(),
            id: id.clone(),
        };
        let fut = work(ctx);
        let me = self.clone();
        let jid = id.clone();
        let handle = tokio::spawn(async move {
            let res = fut.await;
            me.finish(&jid, res);
        });
        if let Some(e) = self.inner.lock().unwrap().1.get_mut(&id) {
            if e.job.state == "running" {
                e.abort = Some(handle.abort_handle());
            }
        }
        id
    }

    fn finish(&self, id: &str, res: ApiResult<()>) {
        let job = {
            let mut g = self.inner.lock().unwrap();
            let Some(e) = g.1.get_mut(id) else { return };
            if e.job.state != "running" {
                return;
            }
            match res {
                Ok(()) => {
                    e.job.state = "done";
                    e.job.stage = "Fertig".into();
                    if e.job.total > 0.0 {
                        e.job.done = e.job.total;
                    }
                }
                Err(err) if err.code == "cancelled" => e.job.state = "cancelled",
                Err(err) => {
                    e.job.state = "failed";
                    e.job.error = Some(err.message);
                }
            }
            e.job.speed_bps = None;
            e.abort = None;
            e.on_cancel = None;
            e.job.clone()
        };
        self.emit(&job);
    }

    /// Cancel a running job (aborts its task, runs its cleanup). Unknown/finished ids are ignored.
    pub fn cancel(&self, id: &str) -> ApiResult<()> {
        let (job, cleanup) = {
            let mut g = self.inner.lock().unwrap();
            let Some(e) = g.1.get_mut(id) else {
                return Err(ApiError::not_found("Diesen Auftrag gibt es nicht."));
            };
            if e.job.state != "running" {
                return Ok(());
            }
            if let Some(a) = e.abort.take() {
                a.abort();
            }
            e.job.state = "cancelled";
            e.job.speed_bps = None;
            (e.job.clone(), e.on_cancel.take())
        };
        if let Some(c) = cleanup {
            c();
        }
        self.emit(&job);
        Ok(())
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Job), force: bool) {
        let job = {
            let mut g = self.inner.lock().unwrap();
            let Some(e) = g.1.get_mut(id) else { return };
            if e.job.state != "running" {
                return;
            }
            let old_stage = e.job.stage.clone();
            let old_unit = e.job.unit;
            f(&mut e.job);
            let now = Instant::now();
            if e.job.unit == "bytes" {
                match e.speed_mark {
                    Some((t, d)) if e.job.stage == old_stage && e.job.unit == old_unit && e.job.done >= d => {
                        let dt = now.duration_since(t).as_secs_f64();
                        if dt >= 0.5 {
                            let s = (e.job.done - d) / dt;
                            e.job.speed_bps = Some(match e.job.speed_bps {
                                Some(prev) => prev * 0.5 + s * 0.5,
                                None => s,
                            });
                            e.speed_mark = Some((now, e.job.done));
                        }
                    }
                    _ => {
                        e.speed_mark = Some((now, e.job.done));
                        e.job.speed_bps = None;
                    }
                }
            } else {
                e.job.speed_bps = None;
                e.speed_mark = None;
            }
            let changed_stage = e.job.stage != old_stage;
            let due = e.last_emit.is_none_or(|t| now.duration_since(t) >= EMIT_EVERY);
            if !(force || changed_stage || due) {
                return;
            }
            e.last_emit = Some(now);
            e.job.clone()
        };
        self.emit(&job);
    }
}

/// Handle given to job work for progress reports.
#[derive(Clone)]
pub struct JobCtx {
    jobs: Arc<Jobs>,
    pub id: String,
}

impl JobCtx {
    pub fn stage(&self, stage: impl Into<String>) {
        let s = stage.into();
        self.jobs.update(&self.id, |j| j.stage = s, true);
    }
    pub fn progress(&self, stage: &str, unit: &'static str, done: f64, total: f64) {
        self.jobs.update(
            &self.id,
            |j| {
                if j.stage != stage {
                    j.stage = stage.to_string();
                }
                j.unit = unit;
                j.done = done;
                j.total = total;
            },
            false,
        );
    }
    /// Cleanup that runs when the job is cancelled (e.g. remove a half-imported instance).
    pub fn on_cancel(&self, f: impl FnOnce() + Send + 'static) {
        if let Some(e) = self.jobs.inner.lock().unwrap().1.get_mut(&self.id) {
            e.on_cancel = Some(Box::new(f));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::TestHost;

    #[tokio::test]
    async fn job_lifecycle() {
        let host = Arc::new(TestHost::default());
        let jobs = Jobs::new(host.clone());
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let id = jobs.spawn("Test", Some("i".into()), "files", |ctx| async move {
            ctx.progress("Laden", "files", 1.0, 2.0);
            let _ = rx.await;
            Ok(())
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(jobs.running_for("i"));
        tx.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        let j = jobs.get(&id).unwrap();
        assert_eq!(j.state, "done");
        assert_eq!(j.done, 2.0);
        let ev = host.events_named("job_progress");
        assert!(ev.len() >= 3);
        assert_eq!(ev.last().unwrap()["state"], "done");
    }

    #[tokio::test]
    async fn cancel_aborts_and_cleans_up() {
        let host = Arc::new(TestHost::default());
        let jobs = Jobs::new(host.clone());
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let f2 = flag.clone();
        let id = jobs.spawn("Lang", None, "bytes", move |ctx| {
            ctx.on_cancel(move || f2.store(true, std::sync::atomic::Ordering::SeqCst));
            async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(())
            }
        });
        jobs.cancel(&id).unwrap();
        assert_eq!(jobs.get(&id).unwrap().state, "cancelled");
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(jobs.list().len(), 1);
    }

    #[tokio::test]
    async fn failure_is_reported() {
        let host = Arc::new(TestHost::default());
        let jobs = Jobs::new(host.clone());
        let id = jobs.spawn("Kaputt", None, "files", |_| async { Err(ApiError::internal("geht nicht")) });
        tokio::time::sleep(Duration::from_millis(30)).await;
        let j = jobs.get(&id).unwrap();
        assert_eq!(j.state, "failed");
        assert_eq!(j.error.as_deref(), Some("geht nicht"));
    }
}
