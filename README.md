# badapple

端末で `badapple` と打つと、**Bad Apple!!** を端末サイズに合わせた白黒の四角で再生する Rust 製 CLI です。音声も同時に再生され、映像と同期します。

```
$ badapple
動画を取得しています: https://www.youtube.com/watch?v=FtutLA63Cp8
[■■■■■■■□■□■■■□■■■■■■■]  ← 端末いっぱいの白黒四角で再生
```

- 端末の桁数・行数から、動画のアスペクト比を崩さない最大の解像度を自動計算します（1 ピクセル＝横 2 文字 × 縦 1 行の四角）。
- 既定は軽量なモノクロ再生（グレースケール 1 バイト／ピクセル）。`--color` を付けたときだけ、動画本来の色で描画します。
- リサイズにも追従します。
- 音声は `ffmpeg` で WAV に抽出して `rodio` で再生します。
- 動画・音声・抽出フレームはリポジトリに含めません（初回にローカルへ取得してキャッシュします）。

## 必要なツール

| ツール | 用途 |
| --- | --- |
| [`ffmpeg`](https://ffmpeg.org/)（`ffprobe` 含む） | フレーム抽出・音声の WAV 化・動画のアスペクト比取得 |
| [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) | 初回の動画取得（`--file` を使う場合は不要） |

導入例:

```bash
# Windows
winget install Gyan.FFmpeg
winget install yt-dlp.yt-dlp

# macOS
brew install ffmpeg yt-dlp

# Ubuntu / Debian
sudo apt install ffmpeg
uv tool install yt-dlp
```

導入後は `ffmpeg -version` と `yt-dlp --version` で確認してください。見つからない場合は、実行時に導入方法を表示して終了します。

## インストール

```bash
cargo install --path .
```

`badapple` コマンドとして起動できます。

## 使い方

```bash
badapple                                  # キャッシュがあれば即再生、初回は取得してから再生
badapple --file ~/Videos/bad_apple.mp4    # ローカル動画を直接再生
badapple --no-audio                       # 映像だけ
badapple --color                          # カラー再生（指定したときだけ重い処理）
badapple --refresh                        # キャッシュを取り直す
badapple --url "https://www.youtube.com/watch?v=..."   # 取得元を変える
BADAPPLE_URL="https://..." badapple       # 環境変数でも指定できる
```

### オプション

| オプション | 既定 | 説明 |
| --- | --- | --- |
| `--file <PATH>` | なし | 任意のローカル動画を再生（キャッシュ・ネット取得を使わない） |
| `--url <URL>` | 元の Bad Apple!! | 取得元 URL。環境変数 `BADAPPLE_URL` でも指定可。キャッシュと URL が違えば取得し直す |
| `--fps <F64>` | `30.0` | 再生フレームレート |
| `--threshold <U8>` | `128` | 白黒二値化のしきい値（`0..=255`、大きいほど黒が増える。モノクロ再生時のみ有効） |
| `--color` | 無効 | 動画本来の色（24bit カラー）で再生。既定のモノクロより負荷が高い |
| `--no-audio` | 無効 | 音声なしで再生 |
| `--volume <F32>` | `0.4` | 初期音量（`0.0..=1.0`） |
| `--refresh` | 無効 | 取得し直す（成功後に置き換え、失敗時は既存キャッシュを維持。`--file` とは併用不可） |

### キー操作

| キー | 動作 |
| --- | --- |
| `q` / `Esc` / `Ctrl+C` | 即時停止（音声停止・端末復元） |
| `Space` | 一時停止 / 再開（映像・音声とも） |
| `m` | ミュート切替 |
| `+` / `Up` | 音量を上げる（0.0〜1.0 にクランプ） |
| `-` / `Down` | 音量を下げる（0.0〜1.0 にクランプ） |

## キャッシュ

- 保存先: `$XDG_DATA_HOME/badapple`（未設定なら OS 標準のデータディレクトリ、例: `~/.local/share/badapple`、Windows は `%APPDATA%\badapple`）。
- 中身: 取得した動画（`video.mp4` など）、抽出した音声（`audio.wav`）、取得元 URL の記録（`source.txt`）。
- キャッシュは取得元 URL ごとに 1 本だけ保持します。`--url` / `BADAPPLE_URL` で別の URL を指定すると、古い動画と音声を捨てて取得し直し、新しい動画から音声を抽出し直します。URL が一致するときだけ再利用します。
- `source.txt` が無い旧キャッシュは、既定の URL で再生するときだけ再利用します（既定ユーザーに再ダウンロードを強制しないため）。明示的に別 URL を指定した場合は取得し直します。
- 取得に失敗したときは既存のキャッシュを壊しません（`--refresh` も含めて、一時フォルダー `.download-*` に取得し、成功後に置き換えます）。
- 初回だけ `yt-dlp` で動画を取得し、`ffmpeg` で WAV を抽出します。2 回目以降はキャッシュから即再生します。
- `source.txt` の書き込みに失敗した場合は新しい動画を取り消し、旧動画と旧 `source.txt` に戻します（動画と取得元の食い違いを残さないため）。
- `--refresh` で取り直せます。キャッシュは `.gitignore` 済みで、リポジトリには入りません。中断した取得の一時フォルダーは次回起動時に掃除します。

## 動きの仕組み

1. `ffprobe` で動画のアスペクト比を測る（失敗時は 4:3）。
2. `crossterm::terminal::size()` の桁数・行数から、`(grid_w, grid_h)` を計算する。1 ピクセル = 横 2 文字 × 縦 1 行。
3. `ffmpeg` から 320 幅の生フレーム（`rawvideo`）を流し、描画解像度へ縮小＋二値化する。既定はグレースケール（`-pix_fmt gray`、1 ピクセル 1 バイト）、`--color` 指定時のみ RGB（`-pix_fmt rgb24`、1 ピクセル 3 バイト）。
4. しきい値以上のピクセルを白、それ以外を黒の背景色で「2 文字分の空白」として描画する（Alternate Screen・カーソル非表示）。`--color` 時は各ピクセルの 24bit 背景色（`\x1b[48;2;R;G;Bm`）で描画し、同じ色が続く区間はエスケープを省略する。
5. 再生位置（一時停止を除く経過時間）と `frame_index / fps` を比べ、遅れていればフレームを捨て、進んでいればスリープして音ズレを抑える。
6. 終了・`Ctrl+C`・パニック時も、RAII ガードで端末状態（Alternate Screen・カーソル・行折り返し・raw モード）を戻す。

## 開発

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI（GitHub Actions、ワークフロー名 `ci`）で fmt / clippy / test を実行します。

テストは解像度・アスペクト比の計算、グレースケール→白黒四角の変換と二値化、RGB のボックス平均リサイズと 24bit カラー描画、キャッシュパスの解決と取得元 URL の照合・旧キャッシュの扱い・メディアの置き換え、フレーム同期、CLI 引数パース、キー割り当てを対象にしています。

### 動作確認の例（テスト動画はリポジトリ外に作る）

```bash
ffmpeg -y -f lavfi -i "testsrc=size=320x240:rate=30:duration=1" -c:v libx264 -pix_fmt yuv420p /tmp/test.mp4
cargo run -- --file /tmp/test.mp4 --no-audio           # モノクロ
cargo run -- --file /tmp/test.mp4 --no-audio --color   # カラー
```

## 注意

- 元動画・音声は各自の環境で取得するもので、このリポジトリには含まれません。取得元の利用条件に従ってください。
- 音量は既定で低め（`0.4`）です。イヤホン使用時は注意してください。

## ライセンス

MIT
