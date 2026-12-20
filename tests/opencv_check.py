"""Checks the installed camera through OpenCV's standard VideoCapture API.

usage: python tests/opencv_check.py [--backend msmf|dshow] [--index N] [--save DIR]

Opens camera 0 unless --index is given, requests several resolution / frame-rate
pairs, and compares what was requested with what arrives. Exposure is changed with
"ps3eyecam set" during capture, because Windows does not pass OpenCV's own exposure
properties on to a virtual camera.
"""

import argparse
import subprocess
import sys
import time
from pathlib import Path

import cv2

CLI = Path(__file__).parent.parent / "target/release/ps3eyecam.exe"
BACKENDS = {"msmf": cv2.CAP_MSMF, "dshow": cv2.CAP_DSHOW}
MODES = [
    (640, 480, 30),
    (640, 480, 60),
    (640, 480, 75),
    (640, 480, 15),
    (320, 240, 60),
    (320, 240, 125),
    (320, 240, 187),
]


def open_camera(index, api):
    if api != cv2.CAP_MSMF:
        return cv2.VideoCapture(index, api)
    # OpenCV's GPU colour conversion would limit the rate, not the camera.
    return cv2.VideoCapture(index, api, [cv2.CAP_PROP_HW_ACCELERATION, cv2.VIDEO_ACCELERATION_NONE])


def check_mode(index, api, w, h, fps, save):
    cap = open_camera(index, api)
    cap.set(cv2.CAP_PROP_FRAME_WIDTH, w)
    cap.set(cv2.CAP_PROP_FRAME_HEIGHT, h)
    cap.set(cv2.CAP_PROP_FPS, fps)
    try:
        if not cap.isOpened():
            return False, "cannot open"
        for _ in range(10):  # let the stream settle
            cap.read()
        n, start = max(fps * 2, 30), time.perf_counter()
        frame = None
        for _ in range(n):
            ok, frame = cap.read()
            if not ok:
                return False, "read failed"
        measured = n / (time.perf_counter() - start)
        size = frame.shape[1], frame.shape[0]
        reported = cap.get(cv2.CAP_PROP_FPS)
        if save:
            cv2.imwrite(str(save / f"{index}_{api}_{w}x{h}_{fps}.png"), frame)
        good = size == (w, h) and abs(measured - fps) <= fps * 0.05 and frame.std() > 1
        return good, f"got {size[0]}x{size[1]}, reported {reported:.1f}, measured {measured:.1f} fps"
    finally:
        cap.release()


def check_controls(index, api):
    """A longer manual exposure, set from another process, must brighten the picture."""
    cap = open_camera(index, api)
    try:
        means = []
        for exposure in ("-11", "-5"):
            done = subprocess.run([CLI, "set", "exposure", exposure], capture_output=True, text=True)
            if done.returncode:
                return False, done.stderr.strip()
            for _ in range(30):
                ok, frame = cap.read()
                if not ok:
                    return False, "read failed"
            means.append(frame.mean())
        return means[1] > means[0] + 5, f"mean brightness {means[0]:.1f} -> {means[1]:.1f}"
    finally:
        subprocess.run([CLI, "set", "exposure", "auto"], capture_output=True)
        cap.release()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--backend", choices=BACKENDS, action="append")
    ap.add_argument("--index", type=int, default=0)
    ap.add_argument("--save", type=Path)
    args = ap.parse_args()
    if args.save:
        args.save.mkdir(parents=True, exist_ok=True)
    failed = 0
    for name in args.backend or BACKENDS:
        api = BACKENDS[name]
        print(name)
        for w, h, fps in MODES:
            ok, text = check_mode(args.index, api, w, h, fps, args.save)
            failed += not ok
            print(f"  {'ok  ' if ok else 'FAIL'} {w}x{h}@{fps}: {text}")
        ok, text = check_controls(args.index, api)
        failed += not ok
        print(f"  {'ok  ' if ok else 'FAIL'} exposure: {text}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
