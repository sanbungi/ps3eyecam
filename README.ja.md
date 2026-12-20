![PS3 Eye shows up as a normal webcam: Discord, Windows 11 Camera and OpenCV. Written in Rust, no kernel driver.](assets/banner.png)

# ps3eyecam: PS3 Eye カメラの Windows 11 用ドライバー

[English](README.md) | 日本語

PlayStation Eye (PS3 カメラ) を、Windows 11 の普通のウェブカメラとして使うためのオープンソースドライバーです。
従来の DirectShow 系ドライバーでは届かなかった Windows 標準の「カメラ」アプリと、最大 187 fps に対応します。Rust 製です。

- **普通のウェブカメラとして認識。** Discord、Windows の「カメラ」アプリ、OpenCV などからそのまま使えます
- **アプリがセンサーのモードを選べる。** 標準の API で 22 モード、最大 640x480@75 と 320x240@187
- **露出、ゲイン、ホワイトバランスをその場で調整。** アプリが使用中でもコマンドで変えられます
- **常駐アプリなし。** カーネルドライバーもテストモードも不要です

## ほかのドライバーとの比較

| | **ps3eyecam** | [PS3EyeDirectShow](https://github.com/jkevin/PS3EyeDirectShow) | [PSCam4Windows](https://github.com/BumbleTree/PSCam4Windows) |
|---|---|---|---|
| 最新リリース | 2026 年 | 2019 年 (ベータ) | 2026 年 |
| Windows の「カメラ」アプリ | 対応 | 非対応 (DirectShow のみ) | 対応 |
| センサーのモードを決めるもの | アプリ | アプリ | トレイの設定 (アプリの要求には拡大縮小で対応) |
| PS3 Eye のモード | 22、最大 187 fps | 6、最大 60 fps | 13、最大 187 fps |
| 露出とゲイン | コマンド | なし | 設定画面 |
| 常駐アプリ | なし | なし | トレイアプリ |
| 複数台の同時使用 | 非対応 | 非対応 | 対応 (最大 8 台) |

<sub>2026 年 12 月時点の各プロジェクトの文書とソースコードによる (PSCam4Windows は v4.1.0)。</sub>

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

## よくある質問

### PS3 カメラを Windows 11 で使うには?

[インストール](#インストール)の手順どおり、WinUSB を一度入れてコマンドを 1 つ実行し、アプリで `PS3 Eye Camera` を選びます。

### 「USB Camera-B4.09.24.1」と表示されるのは PS3 Eye?

はい。Windows には映像用の標準ドライバーがないため、ドライバーを入れるまではこの名前で表示されます。

### PS3EyeDirectShow から乗り換えられる?

はい。両方を入れたままでも使えます。`.\ps3eyecam.exe status` で USB device が `ok` なら、Zadig の手順は不要です。

### Windows 10 で使える?

使えません。Windows 11 で追加された仮想カメラ API を使っています。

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

Sony とは無関係の非公式プロジェクトです。PlayStation は Sony Interactive Entertainment の商標です。
