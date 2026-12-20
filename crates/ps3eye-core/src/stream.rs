//! Background capture thread with automatic recovery.

use crate::camera::{Camera, Settings};
use crate::frame::Assembler;
use crate::modes::Mode;
use crate::usb::BulkReader;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::*;

pub enum Event<'a> {
    /// One complete raw Bayer frame.
    Frame(&'a [u8]),
    /// The stream broke; the thread is trying to reopen the camera.
    Interrupted(io::Error),
    /// Recovery failed. No further events follow.
    Lost,
}

/// How long to wait for an unplugged camera before giving up.
const RECOVERY: Duration = Duration::from_secs(8);
const MAX_FRUITLESS: u32 = 4;
/// Longest legitimate gap; the slowest mode runs at 10 fps.
const STALL: Duration = Duration::from_millis(1500);

struct Shared {
    stop: AtomicBool,
    settings: Mutex<Settings>,
    camera: Mutex<Option<Arc<Camera>>>,
}

pub struct Stream {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Stream {
    /// Opens the camera and starts streaming. Device errors surface here.
    pub fn start(
        mode: Mode,
        settings: Settings,
        sink: impl FnMut(Event) + Send + 'static,
    ) -> io::Result<Stream> {
        let cam = Arc::new(Camera::open(mode)?);
        cam.start(&settings)?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            settings: Mutex::new(settings),
            camera: Mutex::new(Some(cam.clone())),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("ps3eye-capture".into())
            .spawn(move || run(&s, cam, sink))?;
        Ok(Stream { shared, thread: Some(thread) })
    }

    pub fn set(&self, settings: Settings) -> io::Result<()> {
        // Held throughout, so that concurrent changes reach the sensor in order.
        let mut current = lock(&self.shared.settings);
        *current = settings;
        let cam = lock(&self.shared.camera).clone();
        cam.map_or(Ok(()), |c| c.apply(&settings))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(s: &Shared, mut cam: Arc<Camera>, mut sink: impl FnMut(Event)) {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let mode = cam.mode();
    let stopped = || s.stop.load(Ordering::Relaxed);
    // Reopens in a row that did not yield a single frame.
    let mut fruitless = 0;
    loop {
        let result = pump(s, &cam, &mut |f: &[u8]| {
            fruitless = 0;
            sink(Event::Frame(f))
        });
        let _ = cam.stop();
        *lock(&s.camera) = None;
        drop(cam);
        let Err(e) = result else { return };
        sink(Event::Interrupted(e));
        fruitless += 1;
        if fruitless > MAX_FRUITLESS {
            return sink(Event::Lost);
        }
        let interrupted = Instant::now();
        cam = loop {
            if stopped() {
                return;
            }
            let settings = *lock(&s.settings);
            let reopened = Camera::open(mode).and_then(|c| c.start(&settings).map(|_| c));
            match reopened {
                Ok(c) => break Arc::new(c),
                Err(_) if interrupted.elapsed() > RECOVERY => return sink(Event::Lost),
                Err(_) => std::thread::sleep(Duration::from_millis(300)),
            }
        };
        *lock(&s.camera) = Some(cam.clone());
        // A control may have changed while the camera was being reopened.
        let settings = lock(&s.settings);
        let _ = cam.apply(&settings);
    }
}

/// Reads until asked to stop (`Ok`) or the device fails (`Err`).
fn pump(s: &Shared, cam: &Camera, frame: &mut dyn FnMut(&[u8])) -> io::Result<()> {
    let mut asm = Assembler::new(cam.mode().raw_size());
    let mut reader = BulkReader::new(cam.usb())?;
    let mut last = Instant::now();
    while !s.stop.load(Ordering::Relaxed) {
        reader.poll(50, |data| {
            asm.push(data, |f| {
                last = Instant::now();
                frame(f)
            })
        })?;
        if last.elapsed() > STALL {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "camera stopped sending frames"));
        }
    }
    Ok(())
}
