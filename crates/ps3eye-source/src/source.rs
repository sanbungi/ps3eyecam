//! The media source: one presentation with one live video stream.

use crate::controls;
use crate::stream::{self, Core, STREAM_ID, lock};
use ps3eye_core::Settings;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::*;
use windows::Win32::Media::KernelStreaming::{IKsControl, IKsControl_Impl, KSIDENTIFIER};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Variant::VT_I8;
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

/// Image controls outlive a single capture session, as they do in a UVC camera.
static SETTINGS: Mutex<Settings> = Mutex::new(Settings::DEFAULT);

/// Held while the settings are written to the camera, so that concurrent changes
/// are applied in order. Lock order: source, settings, stream.
pub fn settings() -> MutexGuard<'static, Settings> {
    lock(&SETTINGS)
}

struct Inner {
    events: IMFMediaEventQueue,
    attributes: IMFAttributes,
    presentation: IMFPresentationDescriptor,
    stream: IMFMediaStream2,
    core: Arc<Core>,
    /// Whether the stream has been announced with MENewStream.
    announced: bool,
    started: bool,
}

// SAFETY: Media Foundation objects are free-threaded.
unsafe impl Send for Inner {}

#[implement(IMFMediaSourceEx, IMFGetService, IKsControl, IMFSampleAllocatorControl)]
pub struct Source(Mutex<Option<Inner>>);

impl Source {
    pub fn create(activation: &IMFAttributes) -> Result<IMFMediaSourceEx> {
        let source: IMFMediaSourceEx = Source(Mutex::new(None)).into();
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 8)?;
            let attributes: IMFAttributes = attributes.ok_or(E_UNEXPECTED)?;
            activation.CopyAllItems(&attributes)?;
            let events = MFCreateEventQueue()?;
            let descriptor = stream::descriptor()?;
            let presentation = MFCreatePresentationDescriptor(Some(&[Some(descriptor.clone())]))?;
            presentation.SelectStream(0)?;
            let (stream, core) =
                stream::Stream::create(source.cast()?, events.clone(), descriptor)?;
            let object: &Source = source.cast_object_ref::<Source>()?;
            *lock(&object.0) = Some(Inner {
                events,
                attributes,
                presentation,
                stream,
                core,
                announced: false,
                started: false,
            });
        }
        Ok(source)
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> Result<T>) -> Result<T> {
        f(lock(&self.0).as_mut().ok_or(MF_E_SHUTDOWN)?)
    }
}

fn time_variant(time: i64) -> PROPVARIANT {
    PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_I8,
                Anonymous: PROPVARIANT_0_0_0 { hVal: time },
                ..Default::default()
            }),
        },
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.with(|_| Ok(MFMEDIASOURCE_IS_LIVE.0 as u32))
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        self.with(|s| unsafe { s.presentation.Clone() })
    }

    fn Start(
        &self,
        presentation: Ref<IMFPresentationDescriptor>,
        time_format: *const GUID,
        _position: *const PROPVARIANT,
    ) -> Result<()> {
        let presentation = presentation.ok()?;
        if !time_format.is_null() && unsafe { *time_format } != GUID::zeroed() {
            return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
        }
        self.with(|s| unsafe {
            if presentation.GetStreamDescriptorCount()? != 1 {
                return Err(E_INVALIDARG.into());
            }
            let (mut selected, mut descriptor) = (BOOL(0), None);
            presentation.GetStreamDescriptorByIndex(0, &mut selected, &mut descriptor)?;
            let descriptor: IMFStreamDescriptor = descriptor.ok_or(E_INVALIDARG)?;
            let time = time_variant(MFGetSystemTime());
            if selected.as_bool() {
                let media_type = descriptor.GetMediaTypeHandler()?.GetCurrentMediaType()?;
                let kind = if s.announced { MEUpdatedStream } else { MENewStream };
                s.events.QueueEventParamUnk(kind.0 as u32, &GUID::zeroed(), S_OK, &s.stream)?;
                s.announced = true;
                s.presentation.SelectStream(0)?;
                s.core.start(media_type, *settings())?;
            } else {
                s.presentation.DeselectStream(0)?;
                s.core.stop()?;
            }
            s.started = true;
            s.events.QueueEventParamVar(MESourceStarted.0 as u32, &GUID::zeroed(), S_OK, &time)
        })
    }

    fn Stop(&self) -> Result<()> {
        self.with(|s| unsafe {
            if !std::mem::take(&mut s.started) {
                return Err(MF_E_INVALID_STATE_TRANSITION.into());
            }
            s.core.stop()?;
            let time = time_variant(MFGetSystemTime());
            s.events.QueueEventParamVar(MESourceStopped.0 as u32, &GUID::zeroed(), S_OK, &time)
        })
    }

    fn Pause(&self) -> Result<()> {
        // A live source cannot pause.
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> Result<()> {
        let inner = lock(&self.0).take();
        if let Some(s) = inner {
            s.core.shutdown();
            unsafe { s.events.Shutdown()? };
        }
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.with(|s| Ok(s.attributes.clone()))
    }

    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        if id != STREAM_ID {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        self.with(|s| s.core.attributes())
    }

    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IMFMediaEventGenerator_Impl for Source_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        // Can block, so the lock must not be held during the call.
        let queue = self.with(|s| Ok(s.events.clone()))?;
        unsafe { queue.GetEvent(flags.0 as u32) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.with(|s| unsafe { s.events.BeginGetEvent(callback.as_ref(), state.as_ref()) })
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        self.with(|s| unsafe { s.events.EndGetEvent(result.as_ref()) })
    }
    fn QueueEvent(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        self.with(|s| unsafe { s.events.QueueEventParamVar(kind, extended, status, value) })
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, _: *const GUID, _: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if !object.is_null() {
            unsafe { *object = std::ptr::null_mut() };
        }
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

impl IMFSampleAllocatorControl_Impl for Source_Impl {
    fn SetDefaultAllocator(&self, id: u32, allocator: Ref<IUnknown>) -> Result<()> {
        if id != STREAM_ID {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        let allocator = allocator.ok()?.cast()?;
        self.with(|s| s.core.set_allocator(allocator))
    }

    fn GetAllocatorUsage(
        &self,
        id: u32,
        input: *mut u32,
        usage: *mut MFSampleAllocatorUsage,
    ) -> Result<()> {
        if input.is_null() || usage.is_null() {
            return Err(E_POINTER.into());
        }
        if id != STREAM_ID {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        unsafe {
            *input = id;
            *usage = MFSampleAllocatorUsage_UsesProvidedAllocator;
        }
        Ok(())
    }
}

impl IKsControl_Impl for Source_Impl {
    fn KsProperty(
        &self,
        property: *const KSIDENTIFIER,
        property_len: u32,
        data: *mut c_void,
        len: u32,
        returned: *mut u32,
    ) -> Result<()> {
        let core = self.with(|s| Ok(s.core.clone()))?;
        let mut settings = settings();
        let old = *settings;
        let update = |new: Settings| {
            *settings = new;
            core.apply(new)
        };
        unsafe {
            controls::property(
                old,
                property.cast(),
                property_len,
                data,
                len,
                returned,
                update,
            )
            .ok()
        }
    }

    fn KsMethod(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.to_hresult().into())
    }

    fn KsEvent(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        Err(ERROR_SET_NOT_FOUND.to_hresult().into())
    }
}
