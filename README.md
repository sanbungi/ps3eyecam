![PS3 Eye shows up as a normal webcam: Discord, Windows 11 Camera and OpenCV. Written in Rust, no kernel driver.](assets/banner.png)

# ps3eyecam

English | [日本語](README.ja.md)

Use the PlayStation Eye (PS3 Eye) as a regular Windows 11 camera. Written in Rust.

- Works in the Windows Camera app, Discord, OpenCV and other ordinary camera apps
- Choose resolution and frame rate through the standard APIs (up to 640x480@75 and 320x240@187)
- No kernel driver, so no test mode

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
