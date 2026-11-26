//! The inference thread and the frame transport between it and the audio thread.
//!
//! A frame is `1 + channels * HOP_FRAMES` floats: a generation tag followed by the channels'
//! samples one after the other. Frames whose tag is not the current generation are stale (they
//! predate a reset) and are dropped by whichever side reads them.

use deep_filter_rt::tract::{DfParams, DfTract, RuntimeParams};
use fs_dsp::param::AtomicF32;
use ndarray::Array2;
use rtrb::{Consumer, Producer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, Thread};
use std::time::Duration;

/// DeepFilterNet's hop: one 10 ms frame at 48 kHz.
pub const HOP_FRAMES: usize = 480;

/// How long the worker sleeps when it has nothing to do; the audio thread wakes it earlier.
const IDLE_POLL: Duration = Duration::from_millis(20);

/// Generation tags are carried in an `f32`, which is exact up to 2^24.
const GENERATION_MODULUS: usize = 1 << 20;

/// State shared by the control side, the audio thread and the worker.
#[derive(Debug)]
pub(crate) struct Shared {
    wanted: AtomicBool,
    ready: AtomicBool,
    failed: AtomicBool,
    generation: AtomicUsize,
    pub(crate) local_snr_db: AtomicF32,
}

impl Shared {
    pub(crate) fn new() -> Self {
        Self {
            wanted: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            generation: AtomicUsize::new(0),
            local_snr_db: AtomicF32::new(0.0),
        }
    }

    /// Asks the worker to load the model (it stays asleep until someone wants it).
    pub(crate) fn request(&self) {
        self.wanted.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_requested(&self) -> bool {
        self.wanted.load(Ordering::Relaxed)
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub(crate) fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub(crate) fn generation(&self) -> usize {
        self.generation.load(Ordering::Acquire)
    }

    /// Starts a new generation and returns its tag.
    pub(crate) fn next_generation(&self) -> usize {
        let next = (self.generation.load(Ordering::Relaxed) + 1) % GENERATION_MODULUS;
        self.generation.store(next, Ordering::Release);
        next
    }
}

/// Floats in one frame for `channels`.
pub(crate) const fn frame_len(channels: usize) -> usize {
    1 + channels * HOP_FRAMES
}

/// A running worker; dropping it asks the thread to stop without waiting for it (it may be in
/// the middle of a model load that takes a while). A stopped thread never touches the shared
/// ready/failed flags again, so a replacement worker owns them.
pub(crate) struct Worker {
    stop: Arc<AtomicBool>,
    thread: Thread,
}

impl Worker {
    pub(crate) fn spawn(
        shared: Arc<Shared>,
        channels: usize,
        input: Consumer<f32>,
        output: Producer<f32>,
    ) -> Option<Self> {
        shared.ready.store(false, Ordering::Release);
        shared.failed.store(false, Ordering::Release);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("denoise-hq".into())
            .spawn(move || run(&shared, &thread_stop, channels, input, output))
            .ok()?;
        Some(Self {
            stop,
            thread: handle.thread().clone(),
        })
    }

    /// Wakes the worker after a frame was queued. Does not block or allocate.
    #[inline]
    pub(crate) fn wake(&self) {
        self.thread.unpark();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

fn load_model(channels: usize) -> Option<DfTract> {
    let params = DfParams::default();
    let runtime = RuntimeParams::default_with_ch(channels);
    DfTract::new(params, &runtime).ok()
}

fn run(
    shared: &Shared,
    stop: &AtomicBool,
    channels: usize,
    mut input: Consumer<f32>,
    mut output: Producer<f32>,
) {
    let _priority = priority::raise();
    // The model's recurrent layers and filter tails decay into denormals, which are slow on x86.
    fs_dsp::denormals::flush_denormals();
    let frame_floats = frame_len(channels);
    let mut model: Option<DfTract> = None;
    let mut frame = vec![0.0_f32; frame_floats];
    let mut noisy = Array2::<f32>::zeros((channels, HOP_FRAMES));
    let mut enhanced = Array2::<f32>::zeros((channels, HOP_FRAMES));

    while !stop.load(Ordering::Acquire) {
        if model.is_none() {
            if !shared.is_requested() || shared.has_failed() {
                thread::park_timeout(IDLE_POLL);
                continue;
            }
            let loaded = load_model(channels);
            // Replaced while loading: the flags belong to the new worker now.
            if stop.load(Ordering::Acquire) {
                break;
            }
            match loaded {
                Some(loaded) => {
                    model = Some(loaded);
                    shared.ready.store(true, Ordering::Release);
                }
                None => shared.failed.store(true, Ordering::Release),
            }
            continue;
        }
        if input.slots() < frame_floats {
            thread::park_timeout(IDLE_POLL);
            continue;
        }
        for slot in frame.iter_mut() {
            *slot = input.pop().unwrap_or(0.0);
        }
        // The tag is an exact small integer, so the comparison is exact.
        if frame.first().copied().unwrap_or(0.0) as usize != shared.generation() {
            continue;
        }
        let Some(model) = model.as_mut() else {
            continue;
        };
        for (channel, mut row) in noisy.rows_mut().into_iter().enumerate() {
            let start = 1 + channel * HOP_FRAMES;
            for (target, source) in row.iter_mut().zip(&frame[start..start + HOP_FRAMES]) {
                *target = *source;
            }
        }
        match model.process(noisy.view(), enhanced.view_mut()) {
            Ok(snr_db) => shared.local_snr_db.store(snr_db),
            // A failed frame is passed through rather than replaced by silence.
            Err(_) => enhanced.assign(&noisy),
        }
        for (channel, row) in enhanced.rows().into_iter().enumerate() {
            let start = 1 + channel * HOP_FRAMES;
            for (target, source) in frame[start..start + HOP_FRAMES].iter_mut().zip(row.iter()) {
                *target = *source;
            }
        }
        if output.slots() >= frame_floats {
            for sample in &frame {
                let _ = output.push(*sample);
            }
        }
    }
}

#[cfg(windows)]
mod priority {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{
        AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
    };
    use windows::core::w;

    /// MMCSS "Pro Audio" registration of the worker thread, reverted on drop.
    pub(super) struct Registration(Option<HANDLE>);

    pub(super) fn raise() -> Registration {
        let mut task_index = 0_u32;
        // SAFETY: the task name is a static NUL-terminated string and `task_index` outlives the call.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) };
        Registration(handle.ok())
    }

    impl Drop for Registration {
        fn drop(&mut self) {
            if let Some(handle) = self.0 {
                // SAFETY: the handle comes from AvSetMmThreadCharacteristicsW and is reverted once.
                let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
            }
        }
    }
}

#[cfg(not(windows))]
mod priority {
    pub(super) struct Registration;

    pub(super) fn raise() -> Registration {
        Registration
    }
}
