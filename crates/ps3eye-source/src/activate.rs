//! The activation object Frame Server creates first. It is an attribute store
//! (forwarded to a stock one) plus a factory for the media source.

use crate::source::Source;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{BOOL, GUID, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement};

#[implement(IMFActivate)]
pub struct Activate {
    attrs: IMFAttributes,
    source: Mutex<Option<IMFMediaSourceEx>>,
}

// SAFETY: Media Foundation objects are free-threaded.
unsafe impl Send for Activate {}
unsafe impl Sync for Activate {}

impl Activate {
    pub fn new() -> Result<Self> {
        let mut attrs = None;
        unsafe { MFCreateAttributes(&mut attrs, 4)? };
        Ok(Self { attrs: attrs.ok_or(E_UNEXPECTED)?, source: Mutex::new(None) })
    }

    fn take(&self) -> Option<IMFMediaSourceEx> {
        self.source.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        let mut slot = self.source.lock().unwrap_or_else(PoisonError::into_inner);
        // A host may have shut the previous source down without telling us.
        let usable = slot.as_ref().filter(|s| unsafe { s.GetCharacteristics() }.is_ok());
        let source = match usable.cloned() {
            Some(s) => s,
            None => slot.insert(Source::create(&self.attrs)?).clone(),
        };
        unsafe { source.query(riid, ppv).ok() }
    }

    fn ShutdownObject(&self) -> Result<()> {
        if let Some(s) = self.take() {
            let _ = unsafe { s.Shutdown() };
        }
        Ok(())
    }

    fn DetachObject(&self) -> Result<()> {
        self.take();
        Ok(())
    }
}

/// Calls a method of the inner store with the caller's raw arguments.
macro_rules! raw {
    ($self:ident . $method:ident ( $($arg:expr),* )) => {
        unsafe {
            (Interface::vtable(&$self.attrs).$method)(Interface::as_raw(&$self.attrs), $($arg),*)
                .ok()
        }
    };
}

impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, key: *const GUID, value: *mut PROPVARIANT) -> Result<()> {
        raw!(self.GetItem(key, value.cast()))
    }
    fn GetItemType(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        unsafe { self.attrs.GetItemType(key) }
    }
    fn CompareItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        unsafe { self.attrs.CompareItem(key, value) }
    }
    fn Compare(&self, theirs: Ref<IMFAttributes>, how: MF_ATTRIBUTES_MATCH_TYPE) -> Result<BOOL> {
        unsafe { self.attrs.Compare(theirs.ok()?, how) }
    }
    fn GetUINT32(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attrs.GetUINT32(key) }
    }
    fn GetUINT64(&self, key: *const GUID) -> Result<u64> {
        unsafe { self.attrs.GetUINT64(key) }
    }
    fn GetDouble(&self, key: *const GUID) -> Result<f64> {
        unsafe { self.attrs.GetDouble(key) }
    }
    fn GetGUID(&self, key: *const GUID) -> Result<GUID> {
        unsafe { self.attrs.GetGUID(key) }
    }
    fn GetStringLength(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attrs.GetStringLength(key) }
    }
    fn GetString(&self, key: *const GUID, buf: PWSTR, size: u32, len: *mut u32) -> Result<()> {
        raw!(self.GetString(key, buf, size, len))
    }
    fn GetAllocatedString(&self, key: *const GUID, out: *mut PWSTR, len: *mut u32) -> Result<()> {
        raw!(self.GetAllocatedString(key, out, len))
    }
    fn GetBlobSize(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attrs.GetBlobSize(key) }
    }
    fn GetBlob(&self, key: *const GUID, buf: *mut u8, size: u32, len: *mut u32) -> Result<()> {
        raw!(self.GetBlob(key, buf, size, len))
    }
    fn GetAllocatedBlob(&self, key: *const GUID, out: *mut *mut u8, len: *mut u32) -> Result<()> {
        raw!(self.GetAllocatedBlob(key, out, len))
    }
    fn GetUnknown(&self, key: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        raw!(self.GetUnknown(key, riid, ppv))
    }
    fn SetItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<()> {
        unsafe { self.attrs.SetItem(key, value) }
    }
    fn DeleteItem(&self, key: *const GUID) -> Result<()> {
        unsafe { self.attrs.DeleteItem(key) }
    }
    fn DeleteAllItems(&self) -> Result<()> {
        unsafe { self.attrs.DeleteAllItems() }
    }
    fn SetUINT32(&self, key: *const GUID, value: u32) -> Result<()> {
        unsafe { self.attrs.SetUINT32(key, value) }
    }
    fn SetUINT64(&self, key: *const GUID, value: u64) -> Result<()> {
        unsafe { self.attrs.SetUINT64(key, value) }
    }
    fn SetDouble(&self, key: *const GUID, value: f64) -> Result<()> {
        unsafe { self.attrs.SetDouble(key, value) }
    }
    fn SetGUID(&self, key: *const GUID, value: *const GUID) -> Result<()> {
        unsafe { self.attrs.SetGUID(key, value) }
    }
    fn SetString(&self, key: *const GUID, value: &PCWSTR) -> Result<()> {
        unsafe { self.attrs.SetString(key, *value) }
    }
    fn SetBlob(&self, key: *const GUID, buf: *const u8, size: u32) -> Result<()> {
        raw!(self.SetBlob(key, buf, size))
    }
    fn SetUnknown(&self, key: *const GUID, value: Ref<IUnknown>) -> Result<()> {
        unsafe { self.attrs.SetUnknown(key, value.as_ref()) }
    }
    fn LockStore(&self) -> Result<()> {
        unsafe { self.attrs.LockStore() }
    }
    fn UnlockStore(&self) -> Result<()> {
        unsafe { self.attrs.UnlockStore() }
    }
    fn GetCount(&self) -> Result<u32> {
        unsafe { self.attrs.GetCount() }
    }
    fn GetItemByIndex(&self, index: u32, key: *mut GUID, value: *mut PROPVARIANT) -> Result<()> {
        raw!(self.GetItemByIndex(index, key, value.cast()))
    }
    fn CopyAllItems(&self, dest: Ref<IMFAttributes>) -> Result<()> {
        unsafe { self.attrs.CopyAllItems(dest.ok()?) }
    }
}
