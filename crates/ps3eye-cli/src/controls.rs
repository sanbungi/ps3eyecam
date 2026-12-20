//! Reads and changes the image controls of the installed camera over IKsControl.
//! Frame Server does not give applications IAMCameraControl or IAMVideoProcAmp
//! for a virtual camera, so OpenCV and most settings dialogs cannot reach them.

use crate::Result;
use windows::Win32::Media::KernelStreaming::{IKsControl, KSIDENTIFIER};
use windows::Win32::Media::MediaFoundation::IMFMediaSource;
use windows::core::{GUID, Interface};

const PROC_AMP: GUID = GUID::from_u128(0xc6e13360_30ac_11d0_a18c_00a0c9118956);
const CAMERA_CONTROL: GUID = GUID::from_u128(0xc6e13370_30ac_11d0_a18c_00a0c9118956);

const GET: u32 = 1;
const SET: u32 = 2;
const BASIC_SUPPORT: u32 = 0x200;
const AUTO: i32 = 1;
const MANUAL: i32 = 2;

/// Name, whether it is a camera control rather than a processing one, and its id.
pub const CONTROLS: &[(&str, bool, i32)] = &[
    ("brightness", false, 0),
    ("contrast", false, 1),
    ("sharpness", false, 4),
    ("white-balance", false, 7),
    ("gain", false, 9),
    ("exposure", true, 4),
];

/// `set` without arguments lists the controls; otherwise takes name/value pairs.
pub fn run(args: &[String]) -> Result<()> {
    if args.len() % 2 != 0 {
        return Err("expected pairs of a control name and a value or \"auto\"".into());
    }
    let changes = args
        .chunks(2)
        .map(|pair| {
            let control = CONTROLS
                .iter()
                .find(|c| c.0 == pair[0])
                .ok_or_else(|| format!("unknown control \"{}\"", pair[0]))?;
            let value = match pair[1].as_str() {
                "auto" => None,
                v => Some(v.parse::<i32>().map_err(|_| format!("\"{v}\" is not a number"))?),
            };
            Ok((control, value))
        })
        .collect::<Result<Vec<_>>>()?;
    crate::mf::startup()?;
    let activate = crate::mf::find_camera(ps3eye_core::FRIENDLY_NAME)?;
    unsafe {
        let source: IMFMediaSource = activate.ActivateObject()?;
        let result = (|| -> Result<()> {
            let ks: IKsControl = source.cast()?;
            for (control, value) in changes {
                let mut data = [0i32; 10];
                data[6] = value.unwrap_or(0);
                data[7] = if value.is_some() { MANUAL } else { AUTO };
                send(&ks, control, SET, &mut data).map_err(|e| format!("{}: {e}", control.0))?;
            }
            print_controls(&source);
            Ok(())
        })();
        source.Shutdown()?;
        result
    }
}

pub fn print_controls(object: &impl Interface) {
    let ks: IKsControl = match object.cast() {
        Ok(ks) => ks,
        Err(e) => return println!("  IKsControl: {e}"),
    };
    for control in CONTROLS {
        let (mut support, mut data) = ([0i32; 23], [0i32; 10]);
        let result = send(&ks, control, BASIC_SUPPORT, &mut support)
            .and_then(|()| send(&ks, control, GET, &mut data));
        let name = control.0;
        match result {
            Ok(()) => {
                let auto = if data[7] & AUTO != 0 { " (auto)" } else { "" };
                let (min, max, default) = (support[16], support[17], support[22]);
                println!("  {name:<14}{:>5}{auto:<8} {min} to {max}, default {default}", data[6]);
            }
            Err(e) => println!("  {name:<14}{e}"),
        }
    }
}

fn send(
    ks: &IKsControl,
    &(_, camera, id): &(&str, bool, i32),
    flags: u32,
    data: &mut [i32],
) -> windows::core::Result<()> {
    /// KSPROPERTY
    #[repr(C, align(8))]
    struct Property(GUID, i32, u32);
    let property = Property(if camera { CAMERA_CONTROL } else { PROC_AMP }, id, flags);
    let mut returned = 0;
    // SAFETY: both pointers are valid for the sizes given.
    unsafe {
        ks.KsProperty(
            (&raw const property).cast::<KSIDENTIFIER>(),
            size_of::<Property>() as u32,
            data.as_mut_ptr().cast(),
            size_of_val(data) as u32,
            &mut returned,
        )
    }
}
