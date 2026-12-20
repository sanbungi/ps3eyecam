# ps3eyecam: PS3 Eye camera driver for Windows 11

![PS3 Eye shows up as a normal webcam: Discord, Windows 11 Camera and OpenCV. Written in Rust, no kernel driver.](assets/banner.png)

English | [日本語](README.ja.md)

A modern, open-source driver that turns the PlayStation Eye (the PS3 camera) into a normal Windows 11 webcam.
It goes where the older DirectShow drivers stop: the Windows Camera app and frame rates up to 187 fps. Written in Rust.

- **Works like any webcam** in Discord, the Windows Camera app, OpenCV and other camera apps
- **Your app picks the sensor mode.** 22 native modes, up to 640x480@75 and 320x240@187, through the standard APIs
- **Live exposure, gain and white balance** from the command line, even while an app is streaming
- **Nothing running in the background.** No tray app, no kernel driver, no test mode

## How it compares

| | **ps3eyecam** | [PS3EyeDirectShow](https://github.com/jkevin/PS3EyeDirectShow) | [PSCam4Windows](https://github.com/BumbleTree/PSCam4Windows) |
|---|---|---|---|
| Latest release | 2026 | 2019 (beta) | 2026 |
| Windows Camera app | Yes | No (DirectShow only) | Yes |
| Sensor mode chosen by | The app | The app | Tray settings; the app's size is scaled to fit |
| PS3 Eye modes offered | 22, up to 187 fps | 6, up to 60 fps | 13, up to 187 fps |
| Exposure and gain | Command line | No | Settings window |
| Background app | None | None | Tray app |
| Several cameras at once | No | No | Yes, up to 8 |

<sub>From each project's documentation and source code, December 2026 (PSCam4Windows v4.1.0).</sub>

## Install

Requires Windows 11 (x64).

1. Plug in the PS3 Eye and use [Zadig](https://zadig.akeo.ie/) to install **WinUSB** for
   `USB Camera-B4.09.24.1 (Interface 0)`. Skip this if it already uses WinUSB or libusbK.
2. Download `ps3eyecam-windows-x64.zip` from [Releases](https://github.com/sanbungi/ps3eyecam/releases/latest) and extract it.
3. Open PowerShell in the extracted folder, run this, and accept the administrator prompt:

```powershell
.\ps3eyecam.exe install
```

`PS3 Eye Camera` now appears in your camera list. To remove it, run `.\ps3eyecam.exe uninstall`.

## Use it from Python (OpenCV)

```bash
pip install opencv-python
```

```python
import cv2

# Turning off GPU color conversion keeps high frame rates steady
cap = cv2.VideoCapture(0, cv2.CAP_MSMF, [
    cv2.CAP_PROP_HW_ACCELERATION, cv2.VIDEO_ACCELERATION_NONE,
])
cap.set(cv2.CAP_PROP_FRAME_WIDTH, 640)
cap.set(cv2.CAP_PROP_FRAME_HEIGHT, 480)
cap.set(cv2.CAP_PROP_FPS, 60)

while True:
    ok, frame = cap.read()
    if not ok:
        break
    cv2.imshow("PS3 Eye", frame)
    if cv2.waitKey(1) == 27:  # Esc
        break

cap.release()
cv2.destroyAllWindows()
```

Change `0` if you have more than one camera. Above 60 fps, use `pollKey()` instead of `waitKey(1)`, which waits too long.
[examples/preview.py](examples/preview.py) also shows the measured frame rate.

## Supported modes

| Resolution | fps |
|---|---|
| 640x480 | 10, 15, 20, 25, **30** (default), 40, 50, 60, 75 |
| 320x240 | 10, 15, 30, 40, 50, 60, 75, 94, 100, 125, 140, 150, 187 |

## Exposure, gain and more

Use `ps3eyecam set`. It works even while an app is using the camera.

```powershell
.\ps3eyecam.exe set                        # show current values and ranges
.\ps3eyecam.exe set exposure -8 gain 20
.\ps3eyecam.exe set exposure auto gain auto
```

OpenCV's `CAP_PROP_EXPOSURE` and similar properties have no effect, because Windows does not pass
those controls on to virtual cameras.

## FAQ

### How do I use a PS3 camera on Windows 11?

Follow [Install](#install): bind WinUSB once, run one command, then pick `PS3 Eye Camera` in your app.

### Windows only shows "USB Camera-B4.09.24.1". Is that the PS3 Eye?

Yes. Windows has no built-in driver for its video, so the camera appears under that name until you install one.

### I already use PS3EyeDirectShow. Can I switch?

Yes. Both can be installed side by side. Run `.\ps3eyecam.exe status`: if the USB device says `ok`, you can skip Zadig.

### Does it work on Windows 10?

No. It uses the virtual camera API that arrived with Windows 11.

## Limitations

- One camera, and one app receiving video at a time.
- The camera stays in the list even when the PS3 Eye is unplugged.
- The microphone is not covered.

## Build from source

Requires [Rust](https://rustup.rs/) and the Visual Studio C++ build tools.

```powershell
cargo build --release
.\target\release\ps3eyecam.exe install
```

See [docs/development.md](docs/development.md) (in Japanese) for internals and diagnostics.

## License

[GPL-2.0-or-later](LICENSE). Register values come from the Linux kernel's gspca `ov534` driver and
[inspirit/PS3EYEDriver](https://github.com/inspirit/PS3EYEDriver).

Not affiliated with Sony. PlayStation is a trademark of Sony Interactive Entertainment.
