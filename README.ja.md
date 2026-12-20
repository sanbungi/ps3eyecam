![PS3 Eye shows up as a normal webcam: Discord, Windows 11 Camera and OpenCV. Written in Rust, no kernel driver.](assets/banner.png)

# ps3eyecam

[English](README.md) | 日本語

PlayStation Eye (PS3 Eye) を Windows 11 の標準カメラとして使うためのドライバーです。

- Windows の「カメラ」アプリ、Discord、OpenCV など、普通のカメラ用アプリからそのまま使えます
- 解像度と fps を標準の API で設定できます (最大 640x480@75、320x240@187)
- カーネルドライバーではないので、テストモードは不要です

## インストール

Windows 11 (x64) が必要です。

1. PS3 Eye をつなぎ、[Zadig](https://zadig.akeo.ie/) で `USB Camera-B4.09.24.1 (Interface 0)` に **WinUSB** を入れます
   (すでに WinUSB か libusbK が入っていれば不要です)。
2. [Releases](https://github.com/sanbungi/ps3eyecam/releases/latest) から `ps3eyecam-windows-x64.zip` を落として展開します。
3. 展開したフォルダーの PowerShell で次を実行し、管理者の確認に「はい」と答えます。

```powershell
.\ps3eyecam.exe install
```

カメラ一覧に `PS3 Eye Camera` が出れば完了です。消すときは `.\ps3eyecam.exe uninstall` を実行します。

## Python (OpenCV) で使う

```bash
pip install opencv-python
```

```python
import cv2

# GPU での色変換を切ると、高い fps が安定します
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

カメラが複数あるときは `0` を変えてください。60 fps を超えるときは、`waitKey(1)` の代わりに待ち時間のない `pollKey()` を使います。
実測の fps も表示する例が [examples/preview.py](examples/preview.py) にあります。

## 対応モード

| 解像度 | fps |
|---|---|
| 640x480 | 10, 15, 20, 25, **30** (既定), 40, 50, 60, 75 |
| 320x240 | 10, 15, 30, 40, 50, 60, 75, 94, 100, 125, 140, 150, 187 |

## 露出やゲインの調整

`ps3eyecam set` で変えます。アプリがカメラを使っている最中でも効きます。

```powershell
.\ps3eyecam.exe set                        # 現在の値と範囲
.\ps3eyecam.exe set exposure -8 gain 20
.\ps3eyecam.exe set exposure auto gain auto
```

OpenCV の `CAP_PROP_EXPOSURE` などでは変えられません ([理由](docs/development.md#露出を-opencv-から変えられない理由))。

## 制限

- 使えるカメラは 1 台、同時に映像を使えるアプリは 1 つです。
- PS3 Eye を抜いていても、カメラ一覧には残ります。
- マイクは対象外です。

## ソースからビルド

[Rust](https://rustup.rs/) と Visual Studio の C++ ビルドツールが必要です。

```powershell
cargo build --release
.\target\release\ps3eyecam.exe install
```

仕組みと診断方法は [docs/development.md](docs/development.md) にあります。

## ライセンス

[GPL-2.0-or-later](LICENSE)。レジスター設定値は Linux カーネルの gspca `ov534` ドライバーと
[inspirit/PS3EYEDriver](https://github.com/inspirit/PS3EYEDriver) に由来します。
