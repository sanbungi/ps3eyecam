//! Shows what applications see of the installed camera: controls and formats
//! through Media Foundation and through DirectShow.

use crate::Result;
use crate::controls::{CONTROLS, print_controls};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface, w};

pub fn run() -> Result<()> {
    crate::mf::startup()?;
    println!("Media Foundation:");
    let activate = crate::mf::find_camera(ps3eye_core::FRIENDLY_NAME)?;
    unsafe {
        let source: IMFMediaSource = activate.ActivateObject()?;
        print_controls(&source);
        am_controls(&source);
        source.Shutdown()?;
    }
    println!("DirectShow:");
    direct_show()
}

fn am_controls(object: &impl Interface) {
    let camera = object.cast::<IAMCameraControl>();
    let amp = object.cast::<IAMVideoProcAmp>();
    println!("  IAMCameraControl {:?}", camera.as_ref().map(|_| "ok"));
    println!("  IAMVideoProcAmp {:?}", amp.as_ref().map(|_| "ok"));
    for &(name, is_camera, id) in CONTROLS {
        let (mut min, mut max, mut step, mut default, mut caps) = (0, 0, 0, 0, 0);
        let (mut value, mut flags) = (0, 0);
        let (range, get, set);
        unsafe {
            if is_camera {
                let Ok(c) = &camera else { continue };
                range = c.GetRange(id, &mut min, &mut max, &mut step, &mut default, &mut caps);
                get = c.Get(id, &mut value, &mut flags);
                set = c.Set(id, value, flags);
            } else {
                let Ok(c) = &amp else { continue };
                range = c.GetRange(id, &mut min, &mut max, &mut step, &mut default, &mut caps);
                get = c.Get(id, &mut value, &mut flags);
                set = c.Set(id, value, flags);
            }
        }
        println!(
            "  {name}: {min}..{max} step {step} default {default} caps {caps} {range:?}; \
             now {value} flags {flags} {get:?}; set {set:?}"
        );
    }
}

fn direct_show() -> Result<()> {
    unsafe {
        let devices: ICreateDevEnum =
            CoCreateInstance(&CLSID_SystemDeviceEnum, None, CLSCTX_INPROC_SERVER)?;
        let mut monikers = None;
        devices.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut monikers, 0)?;
        let Some(monikers) = monikers else { return Ok(()) };
        for index in 0.. {
            let mut next = [None];
            if monikers.Next(&mut next, None) != windows::Win32::Foundation::S_OK {
                break;
            }
            let Some(moniker) = next[0].take() else { break };
            let bag: IPropertyBag = moniker.BindToStorage(None, None)?;
            let mut name = VARIANT::default();
            bag.Read(w!("FriendlyName"), &mut name, None)?;
            let name = String::from_utf16_lossy(&BSTR::try_from(&name)?);
            println!("  index {index}: {name}");
            if name.contains("PS3 Eye") {
                match moniker.BindToObject::<_, _, IBaseFilter>(None, None) {
                    Ok(filter) => {
                        formats(&filter)?;
                        print_controls(&filter);
                        am_controls(&filter);
                    }
                    Err(e) => println!("    cannot open: {e}"),
                }
            }
        }
    }
    Ok(())
}

fn formats(filter: &IBaseFilter) -> Result<()> {
    unsafe {
        let pins = filter.EnumPins()?;
        let mut next = [None];
        while pins.Next(&mut next, None) == windows::Win32::Foundation::S_OK {
            let Some(pin) = next[0].take() else { break };
            let Ok(config) = pin.cast::<IAMStreamConfig>() else {
                println!("    pin without IAMStreamConfig");
                continue;
            };
            let (mut count, mut size) = (0, 0);
            config.GetNumberOfCapabilities(&mut count, &mut size)?;
            println!("    pin with {count} formats");
            for i in 0..count {
                let mut caps = vec![0u8; size as usize];
                let mut ty = std::ptr::null_mut();
                config.GetStreamCaps(i, &mut ty, caps.as_mut_ptr())?;
                let t = &*ty;
                if t.formattype == FORMAT_VideoInfo && !t.pbFormat.is_null() {
                    let v = t.pbFormat.cast::<VIDEOINFOHEADER>().read_unaligned();
                    let fourcc = t.subtype.data1.to_le_bytes();
                    let c = caps.as_ptr().cast::<VIDEO_STREAM_CONFIG_CAPS>().read_unaligned();
                    println!(
                        "      {} {}x{} {:.2} fps ({:.2} to {:.2})",
                        String::from_utf8_lossy(&fourcc).escape_debug(),
                        v.bmiHeader.biWidth,
                        v.bmiHeader.biHeight,
                        1e7 / v.AvgTimePerFrame as f64,
                        1e7 / c.MaxFrameInterval as f64,
                        1e7 / c.MinFrameInterval as f64
                    );
                }
                CoTaskMemFree(Some(t.pbFormat.cast()));
                CoTaskMemFree(Some(ty.cast()));
            }
        }
    }
    Ok(())
}
