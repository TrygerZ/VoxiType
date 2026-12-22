# Offline Dictation with whisper.cpp

This guide configures VoxiType to transcribe locally with whisper.cpp. Cloud
providers are not used for speech-to-text in this mode. Two setups exist:

| Setup | Platforms | What you provide |
| --- | --- | --- |
| Managed (recommended) | Windows x64 (CPU or CUDA 12.4), Windows ARM64, Linux x64 and ARM64 | Nothing. VoxiType downloads the runtime and model. |
| Bring Your Own `whisper-cli` | All platforms, required on macOS and for Vulkan | A `whisper-cli` binary and a GGML model file |

A fully offline setup also needs the LLM engine set to `Off`, `Rule-based`,
or local `Ollama`, with translation disabled unless the selected translator is
local.

Sources checked: the official whisper.cpp README and CLI help document:
- https://github.com/ggml-org/whisper.cpp
- https://github.com/ggml-org/whisper.cpp/blob/master/examples/cli/README.md

## Managed setup (Offline Model Manager)

On first launch, choose `Offline Local` in the setup wizard STT step. If the
app is already configured, open `Settings -> STT` and select `Offline Local`.

1. Pick an accelerator: `CPU`, or `CUDA` on Windows x64 with an NVIDIA GPU.
2. Download the `whisper-server` runtime (official whisper.cpp `b5907` build).
3. Download a model and click `Activate`. `Large v3 Turbo (Q5_0)` is
   recommended; `Tiny` and `Base` suit low-end hardware.
4. Set `Language` and `Threads`, then dictate.

Behavior:

- Downloads resume after interruption, are verified against pinned SHA-256
  checksums, and are refused when free disk space is too low. One download runs
  at a time and can be cancelled.
- Files live under `{data directory}/offline/runtimes/` and
  `{data directory}/offline/models/`. Changing the data directory copies them
  on the next restart, so large models may slow that restart.
- VoxiType starts `whisper-server` on demand, bound to `127.0.0.1` only, and
  keeps the model loaded between dictations. The status bar shows the port,
  `Idle auto-unload` (`Never`, `5`, `15`, `30`, or `60` minutes) stops it after
  inactivity, and `Stop Server` stops it immediately. The server also stops
  when VoxiType exits.
- Deleting a model or runtime asks for confirmation first.

On macOS (Metal) and for Vulkan, no official prebuilt archive exists. Use the
Bring Your Own setup below.

## Bring Your Own whisper-cli

Expand `Advanced: Bring Your Own whisper-cli` in `Settings -> STT` (or the
onboarding STT step) and turn on manual mode. VoxiType needs two local paths:

| Field | Choose this file |
| --- | --- |
| `whisper-cli path` | `whisper-cli.exe` on Windows, or `whisper-cli` on macOS/Linux |
| `Model path` | A GGML model file such as `ggml-base.bin` |

Use the `Browse` buttons in onboarding or `Settings -> STT` whenever possible.
They open the native file picker and reduce path typing mistakes. VoxiType verifies
the selected binary against a protected token, so installs already configured for
whisper.cpp must re-select the binary in Settings once after updating.

## 1. Install whisper.cpp

### Windows

#### Option A: Use a prebuilt release

This is the easiest Windows setup and does not require CMake.

1. Open the official whisper.cpp releases page:
   https://github.com/ggml-org/whisper.cpp/releases
2. Download the Windows x64 release archive.
3. Extract it to a stable folder.
4. In VoxiType, browse to the extracted `whisper-cli.exe` file.

#### Option B: Build from source (Windows)

Install Git, CMake, and a C++ compiler first. Visual Studio Build Tools with
the C++ workload is the simplest option.

```powershell
git clone https://github.com/ggml-org/whisper.cpp.git
cd whisper.cpp
cmake -B build
cmake --build build -j --config Release
```

The binary is usually one of these:

```text
Windows MSVC: build\bin\Release\whisper-cli.exe
Windows MinGW: build\bin\whisper-cli.exe
```

### macOS

Install with Homebrew, which provides a `whisper-cli` on `PATH`:

```bash
brew install whisper-cpp
```

Alternatively download a prebuilt release from the releases page and use the
binary inside the extracted folder. If you build from source:

```bash
git clone https://github.com/ggml-org/whisper.cpp.git
cd whisper.cpp
cmake -B build
cmake --build build -j
```

The binary is `build/bin/whisper-cli` (no `.exe`).

### Linux

Use a distro package when available (for example `whisper.cpp`), or download a
prebuilt release. If you build from source, install `build-essential` and
CMake, then run the same commands as macOS. The binary is
`build/bin/whisper-cli`.

If `whisper-cli` is already in `PATH`, VoxiType can use `whisper-cli` as the
binary path. If not, use the full path.

## 2. Download a model

Download a GGML model from:
https://huggingface.co/ggerganov/whisper.cpp/tree/main

`base` is a good first choice for Indonesian and English dictation. `small`
is usually more accurate but slower.

If you built whisper.cpp from source, you can also download a model from the
`whisper.cpp` folder:

```bash
sh ./models/download-ggml-model.sh base
```

The model file will be similar to:

```text
models/ggml-base.bin
```

Quick model guide:

| Model | Use when |
| --- | --- |
| `tiny` | Fastest test on low-end hardware |
| `base` | Balanced first setup |
| `small` | Better accuracy if the machine is fast enough |
| `medium` or larger | Accuracy matters more than speed |

## 3. Verify outside VoxiType

Run one direct CLI test before configuring the app.

Windows example:

```powershell
.\build\bin\Release\whisper-cli.exe -m .\models\ggml-base.bin -f .\samples\jfk.wav -l auto
```

macOS/Linux example:

```bash
./build/bin/whisper-cli -m ./models/ggml-base.bin -f ./samples/jfk.wav -l auto
```

If this works, the binary and model are usable.

## 4. Configure VoxiType

Use either the first-run setup wizard or `Settings -> STT`.

1. Select `Offline Local` and expand `Advanced: Bring Your Own whisper-cli`.
2. Set `whisper-cli path`.
   - Click `Browse` and choose `whisper-cli.exe` or `whisper-cli`.
   - Use `whisper-cli` only if it is already available in `PATH`.
3. Set `Model path`.
   - Click `Browse` and choose the downloaded `ggml-*.bin` file.
4. Set `Threads`.
   - Start with `4`.
   - Increase only if transcription is slow and the CPU has spare cores.
5. Set `Language`.
   - Use `Auto detect` for mixed languages.
   - Use `Bahasa Indonesia` or `English` for more predictable dictation.
6. Click `Test Offline Engine`.

The test runs a short silent WAV through the configured binary and model. If
it passes, VoxiType can execute whisper.cpp and load the model. A passing test
does not verify microphone volume, so check `Settings -> Audio` if real
dictation is empty.

## 5. Use offline dictation

After the test passes:

1. Press the configured VoxiType hotkey.
2. Speak normally.
3. Release the hotkey or stop recording.
4. VoxiType transcribes with local whisper.cpp, applies the selected LLM mode,
   applies dictionary replacements and snippets, injects the text, and saves
   history.

LLM behavior:

| Engine | Offline? | Behavior |
| --- | --- | --- |
| `Off` | Yes | Leaves STT text unchanged before dictionary and snippets |
| `Rule-based` | Yes | Applies local punctuation and cleanup rules |
| `Ollama` | Yes, if Ollama is local | Formats text through a local Ollama model |
| `Groq` | No | Sends text to Groq for formatting |

For a fully offline flow, use `Off`, `Rule-based`, or local `Ollama`, and keep
translation disabled unless the selected translation path is local.

## Troubleshooting

| Symptom | Fix |
| --- | --- |
| `whisper.cpp binary not found` | Use the full path to `whisper-cli.exe`, or add its folder to `PATH`. |
| `model not found` | Use the full path to the downloaded `ggml-*.bin` file. |
| Browse does not show the file | For the binary, choose `whisper-cli.exe`. For the model, choose a `ggml-*.bin` file. |
| Test is slow the first time | This is normal; the model is loaded from disk. |
| Test passes but dictation is empty | Speak longer than one second, select the right microphone in `Settings -> Audio`, and check input volume. |
| Wrong language | Pick `Bahasa Indonesia` or `English` instead of auto-detect. |
| Fully offline still contacts cloud | Set STT to `Offline Local`, set LLM to `Off`, `Rule-based`, or local `Ollama`, and disable cloud translation. |
| `Not enough disk space` during download | Free disk space on the data-directory drive, then click `Retry`. |
| Download fails checksum verification | Click `Retry`; the partial file is discarded and downloaded again. |
| Managed server does not start | Click `Stop Server`, re-download the runtime, or switch to the Bring Your Own setup. |
