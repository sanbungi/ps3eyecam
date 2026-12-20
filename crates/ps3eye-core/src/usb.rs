//! Minimal USB access through whichever generic driver is bound to the video
//! interface: WinUSB (`winusb.dll`) or libusbK (`libusbK.dll`). Both DLLs expose
//! the same functions under a different prefix.

use std::ffi::c_void;
use std::io;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::OVERLAPPED;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::core::{GUID, HSTRING, PCSTR};

const HARDWARE_ID: &str = r"USB\VID_1415&PID_2000&MI_00";
const ENDPOINT: u8 = 0x81;

type Handle = *mut c_void;

#[derive(Clone, Copy)]
#[repr(C)]
struct Setup {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
}

#[derive(Clone, Copy)]
struct Api {
    initialize: unsafe extern "system" fn(HANDLE, *mut Handle) -> i32,
    free: unsafe extern "system" fn(Handle) -> i32,
    control:
        unsafe extern "system" fn(Handle, Setup, *mut u8, u32, *mut u32, *mut OVERLAPPED) -> i32,
    read: unsafe extern "system" fn(Handle, u8, *mut u8, u32, *mut u32, *mut OVERLAPPED) -> i32,
    abort: unsafe extern "system" fn(Handle, u8) -> i32,
    reset: unsafe extern "system" fn(Handle, u8) -> i32,
    result: unsafe extern "system" fn(Handle, *mut OVERLAPPED, *mut u32, i32) -> i32,
    policy: unsafe extern "system" fn(Handle, u8, u32, u32, *const c_void) -> i32,
}

impl Api {
    fn load(driver: Driver) -> io::Result<Api> {
        let (dll, prefix) = match driver {
            Driver::WinUsb => ("winusb.dll", "WinUsb_"),
            Driver::LibUsbK => ("libusbK.dll", "UsbK_"),
        };
        // The module stays loaded for the life of the process.
        let module =
            unsafe { LoadLibraryExW(&HSTRING::from(dll), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }?;
        macro_rules! get {
            ($name:literal) => {{
                let name = format!("{prefix}{}\0", $name);
                let f = unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }
                    .ok_or_else(|| io::Error::other(format!("{dll} lacks {name}")))?;
                // SAFETY: the signatures above match both DLLs' documented prototypes.
                unsafe { std::mem::transmute(f) }
            }};
        }
        Ok(Api {
            initialize: get!("Initialize"),
            free: get!("Free"),
            control: get!("ControlTransfer"),
            read: get!("ReadPipe"),
            abort: get!("AbortPipe"),
            reset: get!("ResetPipe"),
            result: get!("GetOverlappedResult"),
            policy: get!("SetPipePolicy"),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    WinUsb,
    LibUsbK,
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub instance_id: String,
    /// Name of the Windows service bound to the interface, if any.
    pub service: String,
    /// `None` when `service` is not a driver this crate can talk to.
    pub driver: Option<Driver>,
    pub path: Option<String>,
}

fn multi_sz(buf: &[u16]) -> Vec<String> {
    buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

fn read_interface_guids(node: u32) -> Vec<GUID> {
    let mut key = HKEY::default();
    let cr = unsafe {
        CM_Open_DevNode_Key(node, KEY_READ.0, 0, RegDisposition_OpenExisting, &mut key, 0)
    };
    if cr != CR_SUCCESS {
        return vec![];
    }
    let mut out = vec![];
    for name in ["DeviceInterfaceGUIDs", "DeviceInterfaceGUID"] {
        let mut buf = [0u16; 1024];
        let mut len = size_of_val(&buf) as u32;
        let r = unsafe {
            RegGetValueW(
                key,
                None,
                &HSTRING::from(name),
                RRF_RT_REG_SZ | RRF_RT_REG_MULTI_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if r.is_ok() {
            out.extend(multi_sz(&buf[..len as usize / 2]).iter().filter_map(|s| parse_guid(s)));
        }
    }
    let _ = unsafe { RegCloseKey(key) };
    out
}

fn parse_guid(s: &str) -> Option<GUID> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

fn interface_path(guid: &GUID, id: &HSTRING) -> Option<String> {
    let mut buf = [0u16; 2048];
    let cr = unsafe {
        CM_Get_Device_Interface_ListW(guid, id, &mut buf, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
    };
    if cr != CR_SUCCESS {
        return None;
    }
    multi_sz(&buf).into_iter().next()
}

/// Lists the video interface of every connected PS3 Eye.
pub fn enumerate() -> Vec<DeviceInfo> {
    let mut buf = vec![0u16; 8192];
    let cr = unsafe {
        CM_Get_Device_ID_ListW(
            &HSTRING::from(HARDWARE_ID),
            &mut buf,
            CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT,
        )
    };
    if cr != CR_SUCCESS {
        return vec![];
    }
    multi_sz(&buf).into_iter().filter_map(describe).collect()
}

fn describe(instance_id: String) -> Option<DeviceInfo> {
    let id = HSTRING::from(&instance_id);
    let mut node = 0;
    if unsafe { CM_Locate_DevNodeW(&mut node, &id, CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return None;
    }
    let mut buf = [0u16; 256];
    let mut len = size_of_val(&buf) as u32;
    let cr = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            CM_DRP_SERVICE,
            None,
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            0,
        )
    };
    let service = if cr == CR_SUCCESS {
        multi_sz(&buf).into_iter().next().unwrap_or_default()
    } else {
        String::new()
    };
    let driver = match service.to_ascii_lowercase().as_str() {
        "winusb" => Some(Driver::WinUsb),
        "libusbk" => Some(Driver::LibUsbK),
        _ => None,
    };
    let path = driver
        .and_then(|_| read_interface_guids(node).iter().find_map(|g| interface_path(g, &id)));
    Some(DeviceInfo { instance_id, service, driver, path })
}

pub struct UsbDevice {
    api: Api,
    file: HANDLE,
    handle: Handle,
}

// SAFETY: both driver libraries allow concurrent calls on one interface handle.
unsafe impl Send for UsbDevice {}
unsafe impl Sync for UsbDevice {}

impl UsbDevice {
    /// Opens the first connected camera.
    pub fn open_first() -> io::Result<UsbDevice> {
        let devices = enumerate();
        let Some(first) = devices.first() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "PS3 Eye is not connected"));
        };
        let usable = devices.iter().find_map(|d| Some((d.driver?, d.path.as_ref()?)));
        let Some((driver, path)) = usable else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "PS3 Eye video interface uses driver {:?}; WinUSB or libusbK is required",
                    first.service
                ),
            ));
        };
        Self::open(driver, path)
    }

    fn open(driver: Driver, path: &str) -> io::Result<UsbDevice> {
        let api = Api::load(driver)?;
        let file = unsafe {
            CreateFileW(
                &HSTRING::from(path),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                None,
            )
        }?;
        let mut handle = std::ptr::null_mut();
        if unsafe { (api.initialize)(file, &mut handle) } == 0 {
            let e = io::Error::last_os_error();
            let _ = unsafe { CloseHandle(file) };
            return Err(e);
        }
        let dev = UsbDevice { api, file, handle };
        let (timeout, raw_io) = (500u32, 1u8);
        // Best effort: PIPE_TRANSFER_TIMEOUT (3) on the control pipe, and RAW_IO (7)
        // on the bulk pipe so queued reads reach the host controller back to back.
        unsafe {
            (api.policy)(handle, 0, 3, 4, (&raw const timeout).cast());
            (api.policy)(handle, ENDPOINT, 7, 1, (&raw const raw_io).cast());
        }
        Ok(dev)
    }

    fn control(&self, request_type: u8, index: u16, byte: &mut u8) -> io::Result<()> {
        let setup = Setup { request_type, request: 1, value: 0, index, length: 1 };
        let mut n = 0;
        let ok = unsafe {
            (self.api.control)(self.handle, setup, byte, 1, &mut n, std::ptr::null_mut())
        };
        match (ok, n) {
            (0, _) => Err(io::Error::last_os_error()),
            (_, 1) => Ok(()),
            _ => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    pub fn write_reg(&self, reg: u16, mut value: u8) -> io::Result<()> {
        self.control(0x40, reg, &mut value)
    }

    pub fn read_reg(&self, reg: u16) -> io::Result<u8> {
        let mut v = 0;
        self.control(0xc0, reg, &mut v)?;
        Ok(v)
    }

    /// Clears a stalled bulk pipe.
    pub fn reset_pipe(&self) {
        unsafe { (self.api.reset)(self.handle, ENDPOINT) };
    }
}

impl Drop for UsbDevice {
    fn drop(&mut self) {
        unsafe {
            (self.api.free)(self.handle);
            let _ = CloseHandle(self.file);
        }
    }
}

/// Holds a whole VGA frame with payload headers. Every frame ends in a short
/// packet, which completes the read, so reads only ever change over during
/// vertical blanking. The bridge has almost no buffering: a pause mid-frame
/// overflows it and costs the frame. Must be a multiple of 512 for RAW_IO.
const TRANSFER: usize = 320 * 1024;
const QUEUE: usize = 4;

struct Slot {
    ov: OVERLAPPED,
    buf: Vec<u8>,
    pending: bool,
}

/// A queue of overlapped bulk reads, completed in submission order.
pub struct BulkReader<'a> {
    dev: &'a UsbDevice,
    // Boxed: the kernel keeps pointers to each OVERLAPPED.
    slots: Vec<Box<Slot>>,
    next: usize,
}

impl<'a> BulkReader<'a> {
    pub fn new(dev: &'a UsbDevice) -> io::Result<Self> {
        let mut r = BulkReader { dev, slots: vec![], next: 0 };
        for _ in 0..QUEUE {
            let event = unsafe { CreateEventW(None, true, false, None) }?;
            let ov = OVERLAPPED { hEvent: event, ..Default::default() };
            r.slots.push(Box::new(Slot { ov, buf: vec![0; TRANSFER], pending: false }));
        }
        for i in 0..QUEUE {
            r.submit(i)?;
        }
        Ok(r)
    }

    fn submit(&mut self, i: usize) -> io::Result<()> {
        let s = &mut *self.slots[i];
        let ok = unsafe {
            let _ = ResetEvent(s.ov.hEvent);
            (self.dev.api.read)(
                self.dev.handle,
                ENDPOINT,
                s.buf.as_mut_ptr(),
                TRANSFER as u32,
                std::ptr::null_mut(),
                &mut s.ov,
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_IO_PENDING.0 as i32) {
                return Err(e);
            }
        }
        s.pending = true;
        Ok(())
    }

    /// Waits for the oldest read. `Ok(false)` means nothing arrived in time.
    pub fn poll(&mut self, timeout_ms: u32, sink: impl FnOnce(&[u8])) -> io::Result<bool> {
        let i = self.next;
        let s = &mut *self.slots[i];
        match unsafe { WaitForSingleObject(s.ov.hEvent, timeout_ms) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(false),
            _ => return Err(io::Error::last_os_error()),
        }
        let mut n = 0;
        let ok = unsafe { (self.dev.api.result)(self.dev.handle, &mut s.ov, &mut n, 1) };
        s.pending = false;
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        sink(&s.buf[..(n as usize).min(TRANSFER)]);
        self.submit(i)?;
        self.next = (i + 1) % QUEUE;
        Ok(true)
    }
}

impl Drop for BulkReader<'_> {
    fn drop(&mut self) {
        unsafe { (self.dev.api.abort)(self.dev.handle, ENDPOINT) };
        for s in &mut self.slots {
            // The kernel owns the buffer until the read has finished or was cancelled.
            if s.pending {
                let mut n = 0;
                unsafe { (self.dev.api.result)(self.dev.handle, &mut s.ov, &mut n, 1) };
            }
            let _ = unsafe { CloseHandle(s.ov.hEvent) };
        }
    }
}
