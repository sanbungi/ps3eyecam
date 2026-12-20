mod controls;
mod inspect;
mod install;
mod mf;
mod probe;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const USAGE: &str = "\
PS3 Eye camera driver for Windows 11

usage: ps3eyecam <command>

  install                    register the camera with Windows (asks for elevation)
  uninstall                  remove it again (asks for elevation)
  status                     show the USB device, the registration and Windows' camera list
  set [NAME VALUE|auto]...   show or change exposure, gain, white-balance, brightness,
                             contrast and sharpness, also while an app uses the camera
  inspect                    show the controls and formats that applications see
  probe [W H FPS] [--ppm F]  stream straight from USB and measure the real frame rate
  check-dll [W H FPS]        stream through the media source DLL without installing it

probe and check-dll need exclusive use of the camera: close other camera apps first.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("install") => install::install(),
        Some("uninstall") => install::uninstall(),
        Some("status") => status(),
        Some("set") => controls::run(rest),
        Some("inspect") => inspect::run(),
        Some("probe") => probe::run(rest),
        Some("check-dll") => mf::check_dll(rest),
        _ => {
            println!("{USAGE}");
            return;
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        // Lets the unelevated parent report what went wrong in the elevated child.
        let code = if let Some(e) = e.downcast_ref::<windows::core::Error>() {
            e.code()
        } else if let Some(c) = e.downcast_ref::<std::io::Error>().and_then(|e| e.raw_os_error()) {
            windows::Win32::Foundation::WIN32_ERROR(c as u32).to_hresult()
        } else {
            windows::core::HRESULT(1)
        };
        std::process::exit(code.0);
    }
}

fn status() -> Result<()> {
    let devices = ps3eye_core::usb::enumerate();
    if devices.is_empty() {
        println!("USB device:      not connected");
    }
    for d in devices {
        let usable = match (d.driver, &d.path) {
            (Some(_), Some(_)) => "ok",
            (Some(_), None) => "no device interface",
            _ => "unsupported: bind WinUSB or libusbK to interface 0",
        };
        let service = if d.service.is_empty() { "none" } else { &d.service };
        println!("USB device:      {} (driver: {service}, {usable})", d.instance_id);
    }
    match install::registered_dll() {
        Some(path) => println!("Media source:    {path}"),
        None => println!("Media source:    not installed"),
    }
    println!("Windows cameras:");
    for name in mf::camera_names()? {
        println!("  {name}");
    }
    Ok(())
}
