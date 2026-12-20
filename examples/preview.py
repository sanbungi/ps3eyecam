"""Shows the PS3 Eye with the measured frame rate. Press Esc to quit.

usage: python preview.py [--index 0] [--size 640x480] [--fps 60]
"""

import argparse
import time

import cv2


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--index", type=int, default=0, help="camera number")
    parser.add_argument("--size", default="640x480", help="640x480 or 320x240")
    parser.add_argument("--fps", type=int, default=60)
    args = parser.parse_args()
    width, height = map(int, args.size.split("x"))

    # Converting colours on the GPU, OpenCV's default, often holds MSMF to about 65 fps.
    no_gpu = [cv2.CAP_PROP_HW_ACCELERATION, cv2.VIDEO_ACCELERATION_NONE]
    cap = cv2.VideoCapture(args.index, cv2.CAP_MSMF, no_gpu)
    cap.set(cv2.CAP_PROP_FRAME_WIDTH, width)
    cap.set(cv2.CAP_PROP_FRAME_HEIGHT, height)
    cap.set(cv2.CAP_PROP_FPS, args.fps)

    frames, measured, start = 0, 0.0, time.perf_counter()
    while True:
        ok, frame = cap.read()
        if not ok:
            raise SystemExit("cannot read from the camera: is another app using it?")
        frames += 1
        elapsed = time.perf_counter() - start
        if elapsed >= 1:
            measured, frames, start = frames / elapsed, 0, time.perf_counter()
        text = f"{frame.shape[1]}x{frame.shape[0]} {measured:.1f} fps"
        cv2.putText(frame, text, (8, 24), cv2.FONT_HERSHEY_SIMPLEX, 0.6, (0, 255, 0), 2)
        cv2.imshow("PS3 Eye", frame)
        # waitKey(1) can block for about 15 ms on Windows, which would cap the rate.
        if cv2.pollKey() == 27:
            break
    cap.release()
    cv2.destroyAllWindows()


if __name__ == "__main__":
    main()
