//! The single video stream of the media source.

use crate::log;
use ps3eye_core::{Converter, Event, MODES, Mode, PixelFormat, Settings, Stream as Capture};
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Media::KernelStreaming::PINNAME_VIDEO_CAPTURE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows_core::{GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

pub const STREAM_ID: u32 = 0;
/// Samples the allocator may have in flight at once.
const SAMPLES: u32 = 10;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn pair(hi: u32, lo: u32) -> u64 {
    (hi as u64) << 32 | lo as u64
}

fn subtype(format: PixelFormat) -> GUID {
    match format {
        PixelFormat::Nv12 => MFVideoFormat_NV12,
        PixelFormat::Yuy2 => MFVideoFormat_YUY2,
    }
}

fn media_type(mode: Mode, format: PixelFormat) -> Result<IMFMediaType> {
    let (w, h) = (mode.width as usize, mode.height as usize);
    let size = format.frame_size(w, h) as u32;
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &subtype(format))?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(mode.width, mode.height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(mode.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
        t.SetUINT32(&MF_MT_SAMPLE_SIZE, size)?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, format.min_stride(w) as u32)?;
        t.SetUINT32(&MF_MT_AVG_BITRATE, size * 8 * mode.fps)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

/// Maps a negotiated media type back to a camera mode.
fn parse_media_type(t: &IMFMediaType) -> Result<(Mode, PixelFormat)> {
    let (sub, size, rate) = unsafe {
        (
            t.GetGUID(&MF_MT_SUBTYPE)?,
            t.GetUINT64(&MF_MT_FRAME_SIZE)?,
            t.GetUINT64(&MF_MT_FRAME_RATE)?,
        )
    };
    let format = [PixelFormat::Nv12, PixelFormat::Yuy2]
        .into_iter()
        .find(|f| subtype(*f) == sub)
        .ok_or(MF_E_INVALIDMEDIATYPE)?;
    let fps = (rate >> 32) as f64 / (rate as u32).max(1) as f64;
    let off = |m: &Mode| (m.fps as f64 - fps).abs();
    let mode = MODES
        .iter()
        .filter(|m| pair(m.width, m.height) == size)
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .ok_or(MF_E_INVALIDMEDIATYPE)?;
    Ok((*mode, format))
}

fn device_error(e: &io::Error) -> HRESULT {
    match e.kind() {
        io::ErrorKind::NotFound => MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED,
        io::ErrorKind::PermissionDenied => MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED,
        _ => e.raw_os_error().map_or(E_FAIL, |c| WIN32_ERROR(c as u32).to_hresult()),
    }
}

struct Frame {
    time: i64,
    raw: Vec<u8>,
}

#[derive(Default)]
struct Mailbox {
    /// Outstanding RequestSample calls with their optional tokens.
    requests: VecDeque<Option<IUnknown>>,
    /// At most two frames; older ones are dropped so latency cannot build up.
    frames: VecDeque<Frame>,
    lost: bool,
    stop: bool,
}

/// Connects the capture thread, RequestSample and the delivery thread.
#[derive(Default)]
struct Pipe {
    mailbox: Mutex<Mailbox>,
    wake: Condvar,
}

// SAFETY: the tokens are opaque Media Foundation objects, which are free-threaded.
unsafe impl Send for Pipe {}
unsafe impl Sync for Pipe {}

impl Pipe {
    fn update(&self, f: impl FnOnce(&mut Mailbox)) {
        f(&mut lock(&self.mailbox));
        self.wake.notify_all();
    }
}

struct Delivery {
    pipe: Arc<Pipe>,
    events: IMFMediaEventQueue,
    source_events: IMFMediaEventQueue,
    allocator: IMFVideoSampleAllocator,
    mode: Mode,
    format: PixelFormat,
}

// SAFETY: Media Foundation objects are free-threaded.
unsafe impl Send for Delivery {}

impl Delivery {
    fn run(self) {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut converter = Converter::new(self.mode.width, self.mode.height);
        while let Some((token, frame)) = self.next() {
            if let Err(e) = self.deliver(&mut converter, token, frame) {
                if e.code() == MF_E_SHUTDOWN {
                    break;
                }
                log(format_args!("cannot deliver a sample: {e}"));
                self.fail(e.code());
                break;
            }
        }
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
    }

    fn fail(&self, code: HRESULT) {
        for queue in [&self.events, &self.source_events] {
            let _ = unsafe {
                queue.QueueEventParamVar(MEError.0 as u32, &GUID::zeroed(), code, std::ptr::null())
            };
        }
    }

    /// Waits until there are both a request and a frame. `None` ends the thread.
    fn next(&self) -> Option<(Option<IUnknown>, Frame)> {
        let mut m = lock(&self.pipe.mailbox);
        loop {
            if m.stop {
                return None;
            }
            if m.lost {
                drop(m);
                self.fail(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED);
                return None;
            }
            if !m.requests.is_empty()
                && let Some(frame) = m.frames.pop_front()
            {
                return Some((m.requests.pop_front()?, frame));
            }
            m = self.pipe.wake.wait(m).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn deliver(&self, conv: &mut Converter, token: Option<IUnknown>, frame: Frame) -> Result<()> {
        let sample = loop {
            match unsafe { self.allocator.AllocateSample() } {
                Ok(s) => break s,
                // The application is still holding every sample: wait for one.
                Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => {
                    let m = lock(&self.pipe.mailbox);
                    let (m, _) = self
                        .pipe
                        .wake
                        .wait_timeout(m, Duration::from_millis(2))
                        .unwrap_or_else(PoisonError::into_inner);
                    if m.stop {
                        return Ok(());
                    }
                }
                Err(e) => return Err(e),
            }
        };
        unsafe {
            write_buffer(&sample.GetBufferByIndex(0)?, conv, &frame.raw, self.mode, self.format)?;
            sample.SetSampleTime(frame.time)?;
            sample.SetSampleDuration(10_000_000 / self.mode.fps as i64)?;
            if let Some(token) = token {
                sample.SetUnknown(&MFSampleExtension_Token, &token)?;
            }
            self.events.QueueEventParamUnk(
                MEMediaSample.0 as u32,
                &GUID::zeroed(),
                S_OK,
                &sample,
            )
        }
    }
}

fn write_buffer(
    buffer: &IMFMediaBuffer,
    conv: &mut Converter,
    raw: &[u8],
    mode: Mode,
    format: PixelFormat,
) -> Result<()> {
    let (w, h) = (mode.width as usize, mode.height as usize);
    let mut data = std::ptr::null_mut();
    let converted = if let Ok(b) = buffer.cast::<IMF2DBuffer2>() {
        let (mut pitch, mut start, mut len) = (0i32, std::ptr::null_mut(), 0u32);
        unsafe {
            b.Lock2DSize(MF2DBuffer_LockFlags_Write, &mut data, &mut pitch, &mut start, &mut len)?;
            // SAFETY: the lock grants `len` bytes from `start`; YUV is never bottom-up.
            let ok = pitch > 0 && {
                let offset = data.offset_from(start) as usize;
                let dst = std::slice::from_raw_parts_mut(data, len as usize - offset);
                conv.convert(raw, format, dst, pitch as usize)
            };
            b.Unlock2D()?;
            ok
        }
    } else {
        let mut max = 0;
        unsafe {
            buffer.Lock(&mut data, Some(&mut max), None)?;
            let dst = std::slice::from_raw_parts_mut(data, max as usize);
            let ok = conv.convert(raw, format, dst, format.min_stride(w));
            buffer.Unlock()?;
            ok
        }
    };
    if !converted {
        return Err(MF_E_BUFFERTOOSMALL.into());
    }
    unsafe { buffer.SetCurrentLength(format.frame_size(w, h) as u32) }
}

struct Running {
    media: (Mode, PixelFormat),
    pipe: Arc<Pipe>,
    capture: Option<Capture>,
    delivery: Option<JoinHandle<()>>,
}

impl Running {
    /// False once the delivery thread gave up, e.g. because the camera was lost.
    fn alive(&self) -> bool {
        self.delivery.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.pipe.update(|m| m.stop = true);
        self.capture = None;
        if let Some(t) = self.delivery.take() {
            let _ = t.join();
        }
    }
}

struct Inner {
    events: IMFMediaEventQueue,
    source_events: IMFMediaEventQueue,
    source: IMFMediaSource,
    descriptor: IMFStreamDescriptor,
    attributes: IMFAttributes,
    allocator: Option<IMFVideoSampleAllocator>,
    media_type: Option<IMFMediaType>,
    running: Option<Running>,
    paused: bool,
}

// SAFETY: Media Foundation objects are free-threaded.
unsafe impl Send for Inner {}

/// Plain-Rust side of the stream, shared by the COM stream and the source.
/// `None` once shut down, which also breaks the source <-> stream cycle.
pub struct Core(Mutex<Option<Inner>>);

impl Core {
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> Result<T>) -> Result<T> {
        f(lock(&self.0).as_mut().ok_or(MF_E_SHUTDOWN)?)
    }

    pub fn attributes(&self) -> Result<IMFAttributes> {
        self.with(|s| Ok(s.attributes.clone()))
    }

    pub fn set_allocator(&self, allocator: IMFVideoSampleAllocator) -> Result<()> {
        self.with(|s| {
            if s.running.is_some() {
                return Err(MF_E_INVALIDREQUEST.into());
            }
            s.allocator = Some(allocator);
            Ok(())
        })
    }

    pub fn start(&self, media_type: IMFMediaType, settings: Settings) -> Result<()> {
        self.with(|s| {
            s.media_type = Some(media_type);
            s.run(settings)?;
            s.event(MEStreamStarted)
        })
    }

    pub fn stop(&self) -> Result<()> {
        self.with(|s| {
            s.running = None;
            s.paused = false;
            s.event(MEStreamStopped)
        })
    }

    pub fn apply(&self, settings: Settings) -> HRESULT {
        let result = self.with(|s| match s.running.as_ref().and_then(|r| r.capture.as_ref()) {
            Some(c) => c.set(settings).map_err(|e| device_error(&e).into()),
            None => Ok(()),
        });
        result.map_or_else(|e| e.code(), |_| S_OK)
    }

    pub fn shutdown(&self) {
        let inner = lock(&self.0).take();
        if let Some(mut s) = inner {
            s.running = None;
            let _ = unsafe { s.events.Shutdown() };
        }
    }
}

impl Inner {
    fn event(&self, kind: MF_EVENT_TYPE) -> Result<()> {
        unsafe {
            self.events.QueueEventParamVar(kind.0 as u32, &GUID::zeroed(), S_OK, std::ptr::null())
        }
    }

    /// Starts the camera in the current media type, or restarts it if that changed.
    fn run(&mut self, settings: Settings) -> Result<()> {
        let media_type = self.media_type.clone().ok_or(MF_E_INVALIDREQUEST)?;
        let media = parse_media_type(&media_type)?;
        self.paused = false;
        if self.running.as_ref().is_some_and(|r| r.media == media && r.alive()) {
            return Ok(());
        }
        self.running = None;

        let allocator = match &self.allocator {
            Some(a) => a.clone(),
            // Only when hosted outside Frame Server, which always provides one.
            None => unsafe {
                let mut p = std::ptr::null_mut();
                MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocator::IID, &mut p)?;
                let a = IMFVideoSampleAllocator::from_raw(p);
                self.allocator = Some(a.clone());
                a
            },
        };
        unsafe { allocator.InitializeSampleAllocator(SAMPLES, &media_type)? };

        let (mode, format) = media;
        let pipe = Arc::new(Pipe::default());
        let inbox = pipe.clone();
        let capture = Capture::start(mode, settings, move |event| match event {
            Event::Frame(raw) => {
                let frame = Frame { time: unsafe { MFGetSystemTime() }, raw: raw.to_vec() };
                inbox.update(|m| {
                    if m.frames.len() >= 2 {
                        m.frames.pop_front();
                    }
                    m.frames.push_back(frame);
                });
            }
            Event::Interrupted(e) => log(format_args!("stream interrupted: {e}")),
            Event::Lost => {
                log("camera lost");
                inbox.update(|m| m.lost = true);
            }
        })
        .map_err(|e| {
            log(format_args!("cannot start {mode:?}: {e}"));
            device_error(&e)
        })?;
        // From here on, dropping `running` cleans everything up.
        let mut running = Running { media, pipe: pipe.clone(), capture: Some(capture), delivery: None };
        let delivery = Delivery {
            pipe,
            events: self.events.clone(),
            source_events: self.source_events.clone(),
            allocator,
            mode,
            format,
        };
        let thread = std::thread::Builder::new()
            .name("ps3eye-delivery".into())
            .spawn(move || delivery.run())
            .map_err(|_| E_OUTOFMEMORY)?;
        running.delivery = Some(thread);
        self.running = Some(running);
        Ok(())
    }
}

fn stream_attributes(a: &IMFAttributes) -> Result<()> {
    unsafe {
        a.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        a.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, STREAM_ID)?;
        a.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
        a.SetUINT32(
            &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
            MFFrameSourceTypes_Color.0 as u32,
        )
    }
}

/// Describes the stream with every mode in both pixel formats.
pub fn descriptor() -> Result<IMFStreamDescriptor> {
    let types = MODES
        .iter()
        .flat_map(|m| [PixelFormat::Nv12, PixelFormat::Yuy2].map(|f| media_type(*m, f).map(Some)))
        .collect::<Result<Vec<_>>>()?;
    unsafe {
        let d = MFCreateStreamDescriptor(STREAM_ID, &types)?;
        d.GetMediaTypeHandler()?.SetCurrentMediaType(types[0].as_ref())?;
        stream_attributes(&d.cast()?)?;
        Ok(d)
    }
}

#[implement(IMFMediaStream2)]
pub struct Stream(Arc<Core>);

impl Stream {
    pub fn create(
        source: IMFMediaSource,
        source_events: IMFMediaEventQueue,
        descriptor: IMFStreamDescriptor,
    ) -> Result<(IMFMediaStream2, Arc<Core>)> {
        let mut attributes = None;
        unsafe { MFCreateAttributes(&mut attributes, 4)? };
        let attributes: IMFAttributes = attributes.ok_or(E_UNEXPECTED)?;
        stream_attributes(&attributes)?;
        let core = Arc::new(Core(Mutex::new(Some(Inner {
            events: unsafe { MFCreateEventQueue()? },
            source_events,
            source,
            descriptor,
            attributes,
            allocator: None,
            media_type: None,
            running: None,
            paused: false,
        }))));
        Ok((Stream(core.clone()).into(), core))
    }
}

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        self.0.with(|s| Ok(s.source.clone()))
    }

    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        self.0.with(|s| Ok(s.descriptor.clone()))
    }

    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        self.0.with(|s| {
            let running = s.running.as_ref().filter(|_| !s.paused).ok_or(MF_E_INVALIDREQUEST)?;
            if !running.alive() {
                return Err(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED.into());
            }
            running.pipe.update(|m| m.requests.push_back(token.cloned()));
            Ok(())
        })
    }
}

impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, state: MF_STREAM_STATE) -> Result<()> {
        // Lock order: settings before the stream.
        let settings = crate::source::settings();
        self.0.with(|s| match state {
            MF_STREAM_STATE_RUNNING => s.run(*settings),
            MF_STREAM_STATE_PAUSED if s.running.is_some() => {
                s.paused = true;
                Ok(())
            }
            MF_STREAM_STATE_STOPPED => {
                s.running = None;
                s.paused = false;
                Ok(())
            }
            _ => Err(MF_E_INVALID_STATE_TRANSITION.into()),
        })
    }

    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        self.0.with(|s| {
            Ok(match (&s.running, s.paused) {
                (None, _) => MF_STREAM_STATE_STOPPED,
                (_, true) => MF_STREAM_STATE_PAUSED,
                _ => MF_STREAM_STATE_RUNNING,
            })
        })
    }
}

impl IMFMediaEventGenerator_Impl for Stream_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        // Can block, so the lock must not be held during the call.
        let queue = self.0.with(|s| Ok(s.events.clone()))?;
        unsafe { queue.GetEvent(flags.0 as u32) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.0.with(|s| unsafe { s.events.BeginGetEvent(callback.as_ref(), state.as_ref()) })
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        self.0.with(|s| unsafe { s.events.EndGetEvent(result.as_ref()) })
    }
    fn QueueEvent(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        self.0.with(|s| unsafe { s.events.QueueEventParamVar(kind, extended, status, value) })
    }
}
