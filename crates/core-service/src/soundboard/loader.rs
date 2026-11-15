//! The background decoder: one worker thread turns sound files into player buffers so that
//! neither the UI thread nor the audio thread ever waits for a file.

use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use fs_soundboard::{DecodeError, SHORT_SOUND_FRAMES, SoundBuffer, decode_file};

use super::failure::LoadFailure;
use super::model::{FileStamp, OVERVIEW_POINTS};
use super::overview;

/// Called from the worker thread whenever a result is ready to be collected. It must not block.
pub(crate) type Notifier = Arc<dyn Fn() + Send + Sync>;

const WORKER_NAME: &str = "soundboard-decoder";

/// What the decoded audio is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Learn the length and overview; the audio is kept only when the sound is short.
    Scan,
    /// Load the audio whatever its length (a long sound that is about to play).
    Play,
}

/// A file to decode. `generation` tells a result apart from one of an earlier request for the
/// same sound. A job whose `cancelled` flag is set before the worker reaches it is skipped.
pub(crate) struct Job {
    pub(crate) id: u32,
    pub(crate) generation: u64,
    pub(crate) path: PathBuf,
    pub(crate) purpose: Purpose,
    pub(crate) cancelled: Arc<AtomicBool>,
}

/// A decoded sound with its overview. `buffer` is `None` when a scan dropped a long sound.
pub(crate) struct Decoded {
    pub(crate) buffer: Option<SoundBuffer>,
    pub(crate) frames: usize,
    pub(crate) overview: Vec<f32>,
    /// The state of the file before it was read, to notice later changes.
    pub(crate) stamp: Option<FileStamp>,
}

/// What the worker made of a [`Job`].
pub(crate) struct Loaded {
    pub(crate) id: u32,
    pub(crate) generation: u64,
    pub(crate) outcome: Result<Decoded, LoadFailure>,
}

/// Owns the worker thread (started with the first job) and the channel of its results.
pub(crate) struct Loader {
    jobs: Option<Sender<Job>>,
    results_tx: Sender<Loaded>,
    results: Receiver<Loaded>,
    notifier: Arc<Mutex<Option<Notifier>>>,
}

impl Default for Loader {
    fn default() -> Self {
        let (results_tx, results) = mpsc::channel();
        Self {
            jobs: None,
            results_tx,
            results,
            notifier: Arc::default(),
        }
    }
}

impl Loader {
    /// Sets the function the worker calls after each finished job.
    pub(crate) fn set_notifier(&self, notifier: Notifier) {
        *self.notifier.lock().unwrap_or_else(PoisonError::into_inner) = Some(notifier);
    }

    /// Queues `job`. If the worker cannot be started, the job fails right away.
    pub(crate) fn submit(&mut self, job: Job) {
        let job = match &self.jobs {
            Some(jobs) => match jobs.send(job) {
                Ok(()) => return,
                Err(mpsc::SendError(job)) => job,
            },
            None => job,
        };
        match self.spawn_worker() {
            Some(jobs) => {
                if let Err(mpsc::SendError(job)) = jobs.send(job) {
                    self.fail(&job);
                } else {
                    self.jobs = Some(jobs);
                }
            }
            None => self.fail(&job),
        }
    }

    /// The finished jobs, oldest first.
    pub(crate) fn collect(&self) -> impl Iterator<Item = Loaded> + '_ {
        self.results.try_iter()
    }

    fn fail(&self, job: &Job) {
        let _ = self.results_tx.send(Loaded {
            id: job.id,
            generation: job.generation,
            outcome: Err(LoadFailure::Failed),
        });
    }

    fn spawn_worker(&self) -> Option<Sender<Job>> {
        let (jobs, queue) = mpsc::channel();
        let results = self.results_tx.clone();
        let notifier = Arc::clone(&self.notifier);
        thread::Builder::new()
            .name(WORKER_NAME.to_owned())
            .spawn(move || run(&queue, &results, &notifier))
            .ok()
            .map(|_| jobs)
    }
}

fn run(queue: &Receiver<Job>, results: &Sender<Loaded>, notifier: &Mutex<Option<Notifier>>) {
    for job in queue {
        let outcome = if job.cancelled.load(Ordering::Relaxed) {
            Err(LoadFailure::Failed)
        } else {
            load(&job.path, job.purpose)
        };
        let loaded = Loaded {
            id: job.id,
            generation: job.generation,
            outcome,
        };
        if results.send(loaded).is_err() {
            return;
        }
        let notify = notifier
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(notify) = notify {
            notify();
        }
    }
}

/// Decodes `path`. A decoder that panics on a damaged file only fails that file.
fn load(path: &Path, purpose: Purpose) -> Result<Decoded, LoadFailure> {
    if !path.is_file() {
        return Err(LoadFailure::Missing);
    }
    let stamp = FileStamp::of(path);
    let decoded = panic::catch_unwind(AssertUnwindSafe(|| decode_file(path)))
        .map_err(|_| LoadFailure::Unreadable)?
        .map_err(failure_of)?;
    let overview = overview::peaks(decoded.frames(), OVERVIEW_POINTS);
    let frames = decoded.len_frames();
    let keep = purpose == Purpose::Play || frames <= SHORT_SOUND_FRAMES;
    let buffer = keep.then(|| decoded.into_frames().into());
    Ok(Decoded {
        buffer,
        frames,
        overview,
        stamp,
    })
}

fn failure_of(error: DecodeError) -> LoadFailure {
    match error {
        DecodeError::Unsupported => LoadFailure::Unsupported,
        DecodeError::Unreadable(_) => LoadFailure::Unreadable,
        DecodeError::TooLong => LoadFailure::TooLong,
        DecodeError::TooLarge => LoadFailure::TooLarge,
        DecodeError::Empty => LoadFailure::Empty,
    }
}
