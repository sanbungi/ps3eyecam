//! Media Foundation helpers.

use crate::Result;
use ps3eye_core::{MODES, Mode, SOURCE_CLSID};
use std::ffi::c_void;
use std::time::Instant;
use windows::Win32::Foundation::E_UNEXPECTED;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::core::{GUID, HRESULT, HSTRING, Interface, PWSTR, s};

pub fn startup() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
    }
    Ok(())
}

pub fn camera_names() -> Result<Vec<String>> {
    startup()?;
    Ok(cameras()?.into_iter().map(|(name, _)| name).collect())
}

/// Finds a camera whose name starts with `name`; Windows appends its own note to
/// the names of virtual cameras.
pub fn find_camera(name: &str) -> Result<IMFActivate> {
    let found = cameras()?.into_iter().find(|(n, _)| n.starts_with(name));
    Ok(found.ok_or("the camera is not in Windows' camera list")?.1)
}

fn cameras() -> Result<Vec<(String, IMFActivate)>> {
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs: IMFAttributes = attrs.ok_or(windows::core::Error::from(E_UNEXPECTED))?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&attrs, &mut list, &mut count)?;
        let mut found = vec![];
        for i in 0..count as usize {
            let Some(device) = list.add(i).read() else { continue };
            let (mut name, mut len) = (PWSTR::null(), 0);
            device.GetAllocatedString(
                &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                &mut name,
                &mut len,
            )?;
            found.push((name.to_string()?, device));
            CoTaskMemFree(Some(name.0.cast()));
        }
        CoTaskMemFree(Some(list.cast()));
        Ok(found)
    }
}

/// Loads the DLL next to this executable and reads frames from it in-process.
pub fn check_dll(args: &[String]) -> Result<()> {
    let nums: Vec<u32> = args.iter().filter_map(|s| s.parse().ok()).collect();
    let modes = match nums[..] {
        [w, h, fps] => vec![Mode::find(w, h, fps).ok_or("no such mode")?],
        _ => MODES[..3].to_vec(),
    };
    startup()?;
    let dll = crate::install::source_dll()?;
    let factory: IClassFactory = unsafe {
        let module = LoadLibraryW(&HSTRING::from(dll.as_path()))?;
        let entry = GetProcAddress(module, s!("DllGetClassObject")).ok_or("not a COM DLL")?;
        type Entry =
            unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
        let entry: Entry = std::mem::transmute(entry);
        let mut p = std::ptr::null_mut();
        entry(&SOURCE_CLSID, &IClassFactory::IID, &mut p).ok()?;
        IClassFactory::from_raw(p)
    };
    for mode in modes {
        for subtype in [MFVideoFormat_NV12, MFVideoFormat_YUY2] {
            let fps = read_frames(&factory, mode, subtype)?;
            let name = if subtype == MFVideoFormat_NV12 { "NV12" } else { "YUY2" };
            println!("{}x{}@{} {name}: {fps:.2} fps", mode.width, mode.height, mode.fps);
        }
    }
    Ok(())
}

fn read_frames(factory: &IClassFactory, mode: Mode, subtype: GUID) -> Result<f64> {
    unsafe {
        let activate: IMFActivate = factory.CreateInstance(None)?;
        let source: IMFMediaSource = activate.ActivateObject()?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, None)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut index = 0;
        let wanted = loop {
            let t = reader.GetNativeMediaType(stream, index)?;
            if t.GetGUID(&MF_MT_SUBTYPE)? == subtype
                && t.GetUINT64(&MF_MT_FRAME_SIZE)? == (mode.width as u64) << 32 | mode.height as u64
                && t.GetUINT64(&MF_MT_FRAME_RATE)? == (mode.fps as u64) << 32 | 1
            {
                break t;
            }
            index += 1;
        };
        reader.SetCurrentMediaType(stream, None, &wanted)?;
        let frames = mode.fps * 2;
        let mut first = None;
        let mut got = 0;
        while got <= frames {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("the stream reported an error".into());
            }
            let Some(sample) = sample else { continue };
            let size = sample.ConvertToContiguousBuffer()?.GetCurrentLength()?;
            let bits = if subtype == MFVideoFormat_NV12 { 12 } else { 16 };
            if size != mode.width * mode.height * bits / 8 {
                return Err(format!("sample has {size} bytes").into());
            }
            first.get_or_insert_with(Instant::now);
            got += 1;
        }
        let elapsed = first.ok_or("no samples")?.elapsed().as_secs_f64();
        drop(reader);
        source.Shutdown()?;
        Ok(frames as f64 / elapsed)
    }
}
