//! Standard camera controls (IAMVideoProcAmp / IAMCameraControl) over IKsControl.

use ps3eye_core::Settings;
use ps3eye_core::camera::{EXPOSURE_RANGE, WHITE_BALANCE_RANGE};
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows_core::{GUID, HRESULT};

const VIDEOPROCAMP: GUID = GUID::from_u128(0xc6e13360_30ac_11d0_a18c_00a0c9118956);
const CAMERACONTROL: GUID = GUID::from_u128(0xc6e13370_30ac_11d0_a18c_00a0c9118956);
const PROPTYPESET_GENERAL: GUID = GUID::from_u128(0x97e99ba0_bdea_11cf_a5d6_28db04c10000);

const TYPE_GET: u32 = 0x1;
const TYPE_SET: u32 = 0x2;
const TYPE_BASICSUPPORT: u32 = 0x200;
const TYPE_DEFAULTVALUES: u32 = 0x10000;
const FLAG_AUTO: u32 = 1;
const FLAG_MANUAL: u32 = 2;

/// KSPROPERTY
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Request {
    set: GUID,
    id: u32,
    flags: u32,
}

/// KSPROPERTY_VIDEOPROCAMP_S, which KSPROPERTY_CAMERACONTROL_S is identical to.
#[repr(C)]
#[derive(Clone, Copy)]
struct Payload {
    request: Request,
    value: i32,
    flags: u32,
    capabilities: u32,
    /// KSPROPERTY is 8-byte aligned in C, so the structure is padded to 40 bytes.
    padding: u32,
}

/// KSPROPERTY_DESCRIPTION, then one stepped range and one default value, each
/// behind a KSPROPERTY_MEMBERSHEADER.
#[repr(C)]
#[derive(Clone, Copy)]
struct Support {
    access: u32,
    size: u32,
    value_type: Request,
    members: u32,
    reserved: u32,
    range_header: [u32; 4],
    step: u32,
    reserved2: u32,
    min: i32,
    max: i32,
    default_header: [u32; 4],
    default: i32,
}

struct Control {
    set: GUID,
    id: u32,
    range: (i32, i32),
    value: fn(&mut Settings) -> &mut i32,
    auto: Option<fn(&mut Settings) -> &mut bool>,
}

const fn proc_amp(id: u32, range: (i32, i32), value: fn(&mut Settings) -> &mut i32) -> Control {
    Control { set: VIDEOPROCAMP, id, range, value, auto: None }
}

static CONTROLS: [Control; 6] = [
    proc_amp(0, (0, 255), |s| &mut s.brightness),
    proc_amp(1, (0, 255), |s| &mut s.contrast),
    proc_amp(4, (0, 63), |s| &mut s.sharpness),
    Control {
        auto: Some(|s| &mut s.auto_white_balance),
        ..proc_amp(7, WHITE_BALANCE_RANGE, |s| &mut s.white_balance)
    },
    Control { auto: Some(|s| &mut s.auto_gain), ..proc_amp(9, (0, 63), |s| &mut s.gain) },
    Control {
        set: CAMERACONTROL,
        id: 4,
        range: EXPOSURE_RANGE,
        value: |s| &mut s.exposure,
        auto: Some(|s| &mut s.auto_exposure),
    },
];

impl Control {
    fn capabilities(&self) -> u32 {
        FLAG_MANUAL | if self.auto.is_some() { FLAG_AUTO } else { 0 }
    }

    fn support(&self) -> Support {
        let mut defaults = Settings::DEFAULT;
        Support {
            access: TYPE_GET | TYPE_SET,
            size: size_of::<Support>() as u32,
            value_type: Request { set: PROPTYPESET_GENERAL, id: 3 /* VT_I4 */, flags: 0 },
            members: 2,
            reserved: 0,
            // MembersFlags (2 = stepped ranges, 3 = values), MembersSize, MembersCount, Flags
            range_header: [2, 16, 1, 0],
            step: 1,
            reserved2: 0,
            min: self.range.0,
            max: self.range.1,
            default_header: [3, 4, 1, 1 /* KSPROPERTY_MEMBER_FLAG_DEFAULT */],
            default: *(self.value)(&mut defaults),
        }
    }
}

/// Writes as much of `value` as a KS client asked for.
///
/// # Safety
/// `data` must be valid for `len` bytes and `returned` null or writable.
unsafe fn reply<T: Copy>(value: &T, data: *mut c_void, len: u32, returned: *mut u32) -> HRESULT {
    let size = size_of::<T>() as u32;
    let set = |n| {
        if !returned.is_null() {
            unsafe { *returned = n }
        }
    };
    if data.is_null() || len == 0 {
        set(size);
        return ERROR_MORE_DATA.to_hresult();
    }
    if len < size {
        set(0);
        return ERROR_INSUFFICIENT_BUFFER.to_hresult();
    }
    unsafe { std::ptr::copy_nonoverlapping((&raw const *value).cast::<u8>(), data.cast(), size as usize) };
    set(size);
    S_OK
}

/// Handles one IKsControl::KsProperty call. `update` is called with the new
/// settings when the request changes them.
///
/// # Safety
/// The pointers must be valid for the lengths given, as IKsControl requires.
pub unsafe fn property(
    settings: Settings,
    request: *const c_void,
    request_len: u32,
    data: *mut c_void,
    len: u32,
    returned: *mut u32,
    update: impl FnOnce(Settings) -> HRESULT,
) -> HRESULT {
    if request.is_null() || (request_len as usize) < size_of::<Request>() {
        return E_INVALIDARG;
    }
    let request: Request = unsafe { request.cast::<Request>().read_unaligned() };
    if request.set != VIDEOPROCAMP && request.set != CAMERACONTROL {
        return ERROR_SET_NOT_FOUND.to_hresult();
    }
    let Some(control) = CONTROLS.iter().find(|c| c.set == request.set && c.id == request.id) else {
        return ERROR_NOT_FOUND.to_hresult();
    };
    let mut settings = settings;

    if request.flags & TYPE_BASICSUPPORT != 0 {
        // Clients may ask for only the access flags, or only the description header.
        let support = control.support();
        return unsafe {
            match len {
                4 => reply(&support.access, data, len, returned),
                40..92 => {
                    let header: [u32; 10] = std::mem::transmute_copy(&support);
                    reply(&header, data, len, returned)
                }
                _ => reply(&support, data, len, returned),
            }
        };
    }
    if request.flags & (TYPE_GET | TYPE_DEFAULTVALUES) != 0 {
        if request.flags & TYPE_DEFAULTVALUES != 0 {
            settings = Settings::DEFAULT;
        }
        let auto = control.auto.is_some_and(|a| *a(&mut settings));
        let payload = Payload {
            request,
            value: *(control.value)(&mut settings),
            flags: if auto { FLAG_AUTO } else { FLAG_MANUAL },
            capabilities: control.capabilities(),
            padding: 0,
        };
        return unsafe { reply(&payload, data, len, returned) };
    }
    if request.flags & TYPE_SET != 0 {
        if data.is_null() || (len as usize) < size_of::<Payload>() - 4 {
            return ERROR_INSUFFICIENT_BUFFER.to_hresult();
        }
        // SAFETY: covers everything up to `capabilities`, which the check above allows.
        let (value, flags) = unsafe {
            let p = data.cast::<Payload>();
            ((&raw const (*p).value).read_unaligned(), (&raw const (*p).flags).read_unaligned())
        };
        let auto = flags & FLAG_AUTO != 0;
        match control.auto {
            Some(field) => *field(&mut settings) = auto,
            None if auto => return E_INVALIDARG,
            None => {}
        }
        // In auto mode the value is meaningless; keep the last manual one.
        if !auto {
            if value < control.range.0 || value > control.range.1 {
                return E_INVALIDARG;
            }
            *(control.value)(&mut settings) = value;
        }
        if !returned.is_null() {
            unsafe { *returned = 0 };
        }
        return update(settings);
    }
    E_INVALIDARG
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPOSURE: (GUID, u32) = (CAMERACONTROL, 4);

    fn call<T>(
        s: &mut Settings,
        (set, id): (GUID, u32),
        flags: u32,
        data: Option<&mut T>,
    ) -> (HRESULT, u32) {
        let request = Request { set, id, flags };
        let mut returned = 0;
        let (ptr, len) = match data {
            Some(d) => ((&raw mut *d).cast(), size_of::<T>() as u32),
            None => (std::ptr::null_mut(), 0),
        };
        let old = *s;
        let hr = unsafe {
            property(old, (&raw const request).cast(), 24, ptr, len, &mut returned, |n| {
                *s = n;
                S_OK
            })
        };
        (hr, returned)
    }

    fn payload(value: i32, flags: u32) -> Payload {
        Payload { request: Request { set: EXPOSURE.0, id: 4, flags: 0 }, value, flags, capabilities: 0, padding: 0 }
    }

    #[test]
    fn layouts_match_ks_headers() {
        assert_eq!(size_of::<Request>(), 24);
        assert_eq!(size_of::<Payload>(), 40);
        assert_eq!(size_of::<Support>(), 40 + 16 + 16 + 16 + 4);
    }

    #[test]
    fn set_then_get_exposure() {
        let mut s = Settings::DEFAULT;
        let mut p = payload(-8, FLAG_MANUAL);
        assert_eq!(call(&mut s, EXPOSURE, TYPE_SET, Some(&mut p)).0, S_OK);
        assert!(!s.auto_exposure && s.exposure == -8);
        let mut p = payload(0, 0);
        assert_eq!(call(&mut s, EXPOSURE, TYPE_GET, Some(&mut p)), (S_OK, 40));
        assert_eq!((p.value, p.flags, p.capabilities), (-8, FLAG_MANUAL, 3));
        // Back to auto keeps the manual value.
        let mut p = payload(0, FLAG_AUTO);
        assert_eq!(call(&mut s, EXPOSURE, TYPE_SET, Some(&mut p)).0, S_OK);
        assert!(s.auto_exposure && s.exposure == -8);
    }

    #[test]
    fn rejects_what_it_does_not_support() {
        let mut s = Settings::DEFAULT;
        let mut p = payload(99, FLAG_MANUAL);
        assert_eq!(call(&mut s, EXPOSURE, TYPE_SET, Some(&mut p)).0, E_INVALIDARG);
        assert_eq!(call(&mut s, (VIDEOPROCAMP, 0), TYPE_SET, Some(&mut payload(1, 1))).0, E_INVALIDARG);
        assert_eq!(s, Settings::DEFAULT);
        assert_eq!(
            call(&mut s, (VIDEOPROCAMP, 2), TYPE_GET, Some(&mut p)).0,
            ERROR_NOT_FOUND.to_hresult()
        );
        assert_eq!(
            call(&mut s, (GUID::zeroed(), 2), TYPE_GET, Some(&mut p)).0,
            ERROR_SET_NOT_FOUND.to_hresult()
        );
    }

    #[test]
    fn describes_ranges_at_every_buffer_size() {
        let mut s = Settings::DEFAULT;
        assert_eq!(
            call::<u8>(&mut s, EXPOSURE, TYPE_BASICSUPPORT, None),
            (ERROR_MORE_DATA.to_hresult(), 92)
        );
        let mut access = 0u32;
        assert_eq!(call(&mut s, EXPOSURE, TYPE_BASICSUPPORT, Some(&mut access)), (S_OK, 4));
        assert_eq!(access, 3);
        let mut header = [0u32; 10];
        assert_eq!(call(&mut s, EXPOSURE, TYPE_BASICSUPPORT, Some(&mut header)), (S_OK, 40));
        assert_eq!(header[1], 92);
        let mut full = [0i32; 23];
        assert_eq!(call(&mut s, EXPOSURE, TYPE_BASICSUPPORT, Some(&mut full)), (S_OK, 92));
        assert_eq!((full[16], full[17], full[22]), (EXPOSURE_RANGE.0, EXPOSURE_RANGE.1, -6));
    }
}
