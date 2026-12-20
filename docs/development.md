# 仕組みと開発

```
アプリ (カメラ / OpenCV など)
   │  Media Foundation または DirectShow
Windows Camera Frame Server
   │  ps3eye_source.dll (Media Source)
WinUSB または libusbK
   │
PS3 Eye
```

Windows の仮想カメラ API (`MFCreateVirtualCamera`) で登録します。映像は NV12 と YUY2 で出力します。

| クレート | 内容 |
|---|---|
| `ps3eye-core` | USB 通信、センサーの設定、Bayer からの変換 |
| `ps3eye-source` | Frame Server が読み込む Media Source (DLL) |
| `ps3eye-cli` | `ps3eyecam.exe` |

## install がすること

- `C:\Program Files\PS3EyeCam` に DLL と EXE をコピー。サービスが読み込む DLL なので、
  一般ユーザーが書き換えられない場所に置きます。
- `HKLM\Software\Classes\CLSID` に COM クラスを登録
- 仮想カメラ `PS3 Eye Camera` を作成

更新も同じ `install` です。`uninstall` はこれらを取り除きます。

## 診断

| コマンド | 内容 |
|---|---|
| `ps3eyecam status` | USB デバイス、登録、カメラ一覧 |
| `ps3eyecam inspect` | アプリから見えるコントロールと形式 |
| `ps3eyecam probe [W H FPS]` | USB から直接受信して fps を測る |
| `ps3eyecam check-dll [W H FPS]` | 登録せずに DLL 経由で受信する |
| `python tests/opencv_check.py` | 登録済みのカメラを OpenCV で確認する |

`probe` と `check-dll` は、ほかのカメラアプリを閉じてから実行してください。
DLL のログは Sysinternals DebugView で見られます (`ps3eye:` で始まる行、Global Win32 を有効化)。

## コントロール

| 名前 | 範囲 | 自動 |
|---|---|---|
| `exposure` | -12 〜 -3 (log2 秒) | あり |
| `gain` | 0 〜 63 | あり (露出が自動のときだけ有効) |
| `white-balance` | 2800 〜 6500 (色温度はおおよその値) | あり |
| `brightness` / `contrast` / `sharpness` | 0-255 / 0-255 / 0-63 | なし |

値は保存されません。Windows のカメラサービスが再起動すると既定値に戻ります。

### 露出を OpenCV から変えられない理由

OpenCV は `IAMCameraControl` / `IAMVideoProcAmp` を使いますが、Windows の Frame Server は仮想カメラについて
この2つをアプリに渡さず、`IKsControl` だけを中継します (Windows 11 build 26300 で確認)。
`ps3eyecam set` は `IKsControl` を使います。

## そのほか

- OpenCV の `CAP_DSHOW` は、`VideoCapture` の引数に渡した fps を使いません。`cap.set()` で設定してください。
- OpenCV の `CAP_MSMF` は既定で色変換に GPU を使い、60 fps を超えると 65 fps 前後に落ちることがあります。
  `CAP_PROP_HW_ACCELERATION` を `VIDEO_ACCELERATION_NONE` にして開くと、ほぼ起きません
  (OpenCV 5.0 で 0.5 秒ごとに測り、公称の 90% を下回ったのは既定で 200 区間中 76、GPU なしで 4)。
- 別のアプリが使用中だと、OpenCV (MSMF) は `0xC00D3704` で失敗します。
- Linux ドライバーにある 640x480@83 と 320x240@205/290 は、画面の右端が壊れるので公開していません。

## リリース

`Cargo.toml` の `version` を上げ、同じ番号のタグ (`v0.1.0` など) を push すると、
GitHub Actions がビルドして zip を Releases に載せます。
