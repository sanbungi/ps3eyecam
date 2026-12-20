//! Registration of the media source and the virtual camera device.
//!
//! The DLL must live somewhere only administrators can write to, because the
//! Frame Server service loads it: hence Program Files.

use crate::{Result, mf};
use ps3eye_core::{FRIENDLY_NAME, SOURCE_CLSID};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HRESULT, HSTRING, PCWSTR, w};

const DLL: &str = "ps3eye_source.dll";
const EXE: &str = "ps3eyecam.exe";

fn clsid() -> String {
    format!("{{{SOURCE_CLSID:?}}}")
}

fn class_key() -> String {
    format!(r"Software\Classes\CLSID\{}", clsid())
}

fn target_dir() -> Result<PathBuf> {
    // Not %ProgramFiles%: a user could point that at a directory they can write to.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)?;
        let dir = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Path::new(&dir?).join("PS3EyeCam"))
    }
}

/// The DLL that was built or shipped together with this executable.
pub fn source_dll() -> Result<PathBuf> {
    let path = std::env::current_exe()?.with_file_name(DLL);
    if path.is_file() { Ok(path) } else { Err(format!("{} not found", path.display()).into()) }
}

pub fn registered_dll() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(format!(r"{}\InprocServer32", class_key())),
            None,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

/// Reruns this command elevated if needed. Returns true when that was done.
fn elevate(command: &str) -> Result<bool> {
    if unsafe { IsUserAnAdmin() }.as_bool() {
        return Ok(false);
    }
    let exe = HSTRING::from(std::env::current_exe()?.as_path());
    let args = HSTRING::from(command);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    println!("Requesting administrator rights...");
    unsafe {
        ShellExecuteExW(&mut info)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        let r = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        r?;
        match code {
            0 => Ok(true),
            1 => Err("the elevated step failed".into()),
            c => Err(windows::core::Error::from(HRESULT(c as i32)).into()),
        }
    }
}

fn set_value(key: &str, name: Option<&str>, value: &str) -> Result<()> {
    let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let name = name.map(HSTRING::from);
    let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            name,
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
        .ok()?;
    }
    Ok(())
}

fn virtual_camera() -> Result<IMFVirtualCamera> {
    Ok(unsafe {
        MFCreateVirtualCamera(
            MFVirtualCameraType_SoftwareCameraSource,
            MFVirtualCameraLifetime_System,
            MFVirtualCameraAccess_AllUsers,
            &HSTRING::from(FRIENDLY_NAME),
            &HSTRING::from(clsid()),
            None,
        )?
    })
}

/// Stops Frame Server so that it releases the DLL. Windows restarts it on demand.
fn stop_frame_server() {
    unsafe {
        let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return };
        for name in [w!("FrameServerMonitor"), w!("FrameServer")] {
            if let Ok(service) =
                OpenServiceW(manager, name, SERVICE_STOP | SERVICE_QUERY_STATUS)
            {
                let mut status = SERVICE_STATUS::default();
                let _ = ControlService(service, SERVICE_CONTROL_STOP, &mut status);
                for _ in 0..50 {
                    if QueryServiceStatus(service, &mut status).is_err()
                        || status.dwCurrentState == SERVICE_STOPPED
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = CloseServiceHandle(service);
            }
        }
        let _ = CloseServiceHandle(manager);
    }
}

pub fn install() -> Result<()> {
    let dll = source_dll()?;
    if elevate("install")? {
        println!("Installed. \"{FRIENDLY_NAME}\" is now available to camera apps.");
        return Ok(());
    }
    mf::startup()?;
    let dir = target_dir()?;
    if registered_dll().is_some() {
        if let Ok(camera) = virtual_camera() {
            let _ = unsafe { camera.Remove() };
        }
        stop_frame_server();
    }
    std::fs::create_dir_all(&dir)?;
    copy(&dll, &dir.join(DLL))?;
    copy(&std::env::current_exe()?, &dir.join(EXE))?;

    if let Err(e) = register(&dir) {
        // Do not leave half an installation behind.
        let _ = remove();
        return Err(e);
    }
    println!("Installed to {}", dir.display());
    Ok(())
}

fn register(dir: &Path) -> Result<()> {
    let class = class_key();
    let server = format!(r"{class}\InprocServer32");
    let path = dir.join(DLL);
    set_value(&class, None, FRIENDLY_NAME)?;
    set_value(&server, None, path.to_str().ok_or("unexpected install path")?)?;
    set_value(&server, Some("ThreadingModel"), "Both")?;

    unsafe { virtual_camera()?.Start(None)? };
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    // Running the installed copy itself: nothing to replace.
    if to.exists() && from.canonicalize()? == to.canonicalize()? {
        return Ok(());
    }
    discard(to)?;
    std::fs::copy(from, to)?;
    Ok(())
}

/// Deletes a file. If it is in use it is renamed first and deleted at the next
/// boot, so that a file installed under the same name before then survives.
fn discard(path: &Path) -> Result<()> {
    if !path.exists() || std::fs::remove_file(path).is_ok() {
        return Ok(());
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis();
    let aside = path.with_extension(format!("{stamp}.old"));
    std::fs::rename(path, &aside)?;
    unsafe { MoveFileExW(&HSTRING::from(aside.as_path()), None, MOVEFILE_DELAY_UNTIL_REBOOT)? };
    Ok(())
}

pub fn uninstall() -> Result<()> {
    if elevate("uninstall")? {
        println!("Uninstalled.");
        return Ok(());
    }
    mf::startup()?;
    remove()?;
    println!("Uninstalled.");
    Ok(())
}

/// Undoes every installation step, even if some fail, and reports the first error.
fn remove() -> Result<()> {
    let camera = if registered_dll().is_some() {
        virtual_camera().and_then(|c| Ok(unsafe { c.Remove()? }))
    } else {
        Ok(())
    };
    stop_frame_server();
    let class = match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(class_key())) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        r => r.ok().map_err(Into::into),
    };
    let dir = target_dir()?;
    let files = [DLL, EXE].map(|name| discard(&dir.join(name)));
    if dir.exists() && std::fs::remove_dir(&dir).is_err() {
        // Still holds files awaiting the next boot. Windows only removes it if empty.
        let _ = unsafe {
            MoveFileExW(&HSTRING::from(dir.as_path()), None, MOVEFILE_DELAY_UNTIL_REBOOT)
        };
    }
    [camera, class].into_iter().chain(files).collect()
}
