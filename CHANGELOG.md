# Changelog

All notable changes to VoxiType are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.0] - 2026-12-22

### New Features
- Added a 1-click Offline Model Manager in `Settings -> STT -> Offline Local`: download pinned GGML models (`Tiny`, `Base`, `Small`, `Medium (Q5_0)`, `Large v3 Turbo (Q5_0)`, and `Large v3 Turbo (Q8_0)`) and official whisper.cpp `b5907` `whisper-server` runtimes (Windows x64 CPU, Windows x64 CUDA 12.4, Windows ARM64 CPU, Linux x64 CPU, and Linux ARM64 CPU), with resumable downloads, SHA-256 verification, free disk space checks, safe archive extraction, live progress and speed, cancel, activate, and two-step delete confirmation.
- Added an app-managed `whisper-server` runtime that starts on demand on a loopback-only `127.0.0.1` port, keeps the active model warm between dictations, unloads after a configurable idle period (`Never`, `5`, `15`, `30`, or `60` minutes), exposes a live status bar with a `Stop Server` action, and shuts down with the app.
- Added a compact Offline Model Manager to the onboarding STT setup step with three starter models (`Tiny`, `Base`, and `Large v3 Turbo (Q5_0)`).

### Improvements
- Kept the manual `whisper-cli` setup available as a collapsed `Advanced: Bring Your Own whisper-cli` section, and showed Homebrew or BYO guidance on macOS (Metal) and for Vulkan, where no official prebuilt runtime archive exists.
- Extended data-directory migration to copy downloaded offline runtimes and models (skipping partial downloads), preserve Unix executable permissions, roll back cleanly on failure, and re-anchor managed runtime and model paths on restart, with a notice in General settings and onboarding that large models may slow the first restart.
- Updated Home and File Transcription readiness checks to recognize a configured managed offline runtime and model.
- Added English and Indonesian translations for the Offline Model Manager, runtime status, download errors, and data-directory notice.
- Expanded automated test coverage to 601 Rust tests and 386 frontend tests across 50 suites.

### Security
- Restricted the managed `whisper-server` to loopback, pinned every runtime and model download to a fixed URL and SHA-256 checksum, rejected archive entries that escape the extraction directory, and verified managed runtime binaries against a protected token before launch.

## [0.10.0] - 2026-12-21

### New Features
- Added Timestamp Mode across all five Speech-to-Text providers: Groq Whisper (`verbose_json` segment parsing), offline `whisper.cpp` (JSON output via `-oj`), ElevenLabs Scribe (word-to-segment grouping by pause and sentence boundaries), Deepgram Nova (utterance timestamps), and OpenAI / Custom OpenAI-Compatible endpoints (`verbose_json` segments).
- Added sample-counted audio chunk timing offsets and dual-track numbered-segment LLM formatting for file transcription, with strict alignment validation that falls back safely to raw timestamped segments when an LLM alters segment structure while keeping live dictation injection plain-text without timestamps.
- Added seven transcript export formats for file transcription (`TXT`, `DOCX`, `PDF`, `Markdown`, `SRT`, `VTT`, and `JSON`), with optional `[MM:SS]` timestamps on document formats, standard subtitle cue formatting (`HH:MM:SS,mmm` for SRT and `HH:MM:SS.mmm` for VTT) with blank-line and arrow sanitization, and per-item or bulk export controls.
- Added Custom Formatting Modes backed by SQLite schema v4 (`custom_modes` table and WAL-truncated, SHA-256-verified `.bak-v3` pre-migration backup): create, edit, and delete modes in Modes settings with five opt-in starter templates (`Meeting Notes`, `Technical Doc`, `LinkedIn / Social`, `Bullet Summary`, and `Casual Indonesian`), an inline `Test Prompt` sandbox against the active LLM provider, transactional cleanup of `active_mode` and per-app rules on deletion, and custom mode selection across Home, App Rules, File Transcription, and History.
- Added a shared `TranscriptView` reader with a formatted and timestamped (`[MM:SS]`) view toggle across File Transcription result cards and the History Editorial Reader.

### Improvements
- Persisted timestamped transcript segments (`segments_json`) in History for file transcriptions and live dictation when provided by the STT engine, and extended History mode filtering to custom modes with fallback labels for deleted modes.
- Expanded English and Indonesian translations across Custom Modes, starter templates, Timestamp Mode controls, `TranscriptView`, and 7-format export options.
- Expanded automated test coverage to 570 Rust tests and 361 frontend tests across 48 suites.

## [0.9.0] - 2026-12-18

### New Features
- Added multi-provider Speech-to-Text (STT) support behind `SttEngine`: Groq Whisper, ElevenLabs Scribe, Deepgram Nova (Nova-3 `keyterm` and Nova-2 `keywords` boosting), OpenAI Audio (`gpt-4o-mini-transcribe`, `gpt-4o-transcribe`, `whisper-1`, and custom model IDs), Custom OpenAI-Compatible endpoints, and Offline `whisper.cpp`, with provider tier badges and live connection tests.
- Replaced dedicated Ollama and Groq LLM engines with a unified OpenAI-Compatible adapter (12 cloud and local presets including Groq, OpenRouter, OpenAI, Gemini, DeepSeek, Cerebras, Together, Ollama, LM Studio, llama.cpp, vLLM, and Custom endpoints) and a native Anthropic Claude adapter, complete with live model fetching (`fetch_llm_models`), provider testing (`test_llm_provider`), and optional STT API key reuse for Groq and OpenAI.
- Expanded dictation, translation, dictionary, file transcription, Home, and onboarding language selection from 3 options to a 30-language ISO 639-1 catalog powered by a searchable `LanguageSelect` combobox, and bypassed EN/ID-specific transcription heuristics and translation skip guards for other languages.
- Added Universal (`all`) dictionary entries with hybrid hotword boosting and an opt-in `hotwords_on_auto_all` setting with a language-bias warning when using auto-detect.
- Redesigned Onboarding into an adaptive 7-step flow (`Welcome`, `Microphone`, `Data Directory`, `STT Setup`, `Hotkey`, `Smoke Test`, `Complete`): merged quick language, theme, and sound-cue toggles into Welcome, moved Data Directory before STT setup with persisted resume at `stt_setup`, added Cloud vs. Offline provider setup with inline AI formatting selection, and added a Manual Record/Stop fallback with a distinct processing state in Smoke Test.

### Improvements
- Set fresh-install default LLM formatting to `off` while automatically migrating legacy `"ollama"` and `"groq"` installations at startup to their equivalent `openai_compatible` presets without data loss.
- Upgraded File Transcription and Home setup readiness guards to support all 6 STT providers, unified LLM engines, isolated per-job provider/model overrides, and the 30-language catalog.
- Expanded English and Indonesian translations across all new provider controls, language pickers, dictionary universal badges, and onboarding steps.
- Expanded automated test coverage to 542 Rust tests and 323 frontend tests across 45 suites.

### Security
- Added SSRF-safe API base URL validation (`validate_api_base_url`) that enforces HTTPS for remote endpoints while allowing HTTP only on loopback addresses (`127.0.0.1`, `localhost`, `[::1]`), paired with same-origin redirect protection on shared API HTTP clients.
- Pinned fixed-host cloud STT and LLM providers to their official endpoints on the backend so stored API keys cannot be exfiltrated via overridden base URLs, and extended AES-256-GCM at-rest encryption and UI masking across all 14 provider API key settings.
- Updated `serde_json` to `1.0.157` to clear three RustSec security advisories (`RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0659`).

## [0.8.1] - 2026-12-18

### Bug Fixes
- Fixed the floating overlay widget showing "Saved to History" on transcription failures; transcription errors now render a distinct red error state while missed text injections render a warning state with "Saved to History".
- Fixed the floating overlay widget staying in English after switching the UI language by hydrating the saved locale on mount and broadcasting live `language_changed` events from the backend.
- Fixed `"file"` appearing as a selectable dictation mode in Modes settings, Home, and per-app rules; `"file"` is now rejected on write and legacy stored values safely coerce to dictation at runtime.
- Fixed Groq translation requests prepending the formatting wrapper prompt, preventing instruction conflicts during LLM translation.
- Fixed Groq LLM configuration ignoring custom `llm_model` settings by honoring the configured model (with a legacy Ollama seed guard), exposing a debounced Groq model input in LLM settings, resetting the default model on engine switch, and rejecting blank `llm_model` values.
- Fixed dictation and command-mode completions dropping active application context when recording `app_context` in history and emitting completion events.
- Fixed file transcription drag-and-drop accepting unsupported `.opus`, `.webm`, and `.wma` files that fail decoding.
- Fixed completed multi-file transcription cards ignoring their collapsed default state by wiring an accessible expand/collapse accordion toggle on both completed and partial-issue cards.
- Fixed History mode and pinned filters operating only on client-loaded rows by moving filtering and pagination to backend `get_history` and FTS5 `search_history` queries.
- Fixed Onboarding Groq setup allowing users to click Save without an API key when no key is stored, and aligned Quick Settings immediate and Continue persistence across language, theme, and sound cues.
- Fixed macOS voice command shortcuts so Delete Word sends Option+Backspace and Redo sends Command+Shift+Z, with RAII modifier cleanup on keystroke errors.
- Fixed cancelling a `whisper.cpp` file transcription leaving the `whisper-cli` child process running; cancellation now terminates and reaps the subprocess immediately and aborts partial completion.
- Fixed missing backend type validation on boolean settings (`floating_widget`, `sound_cues`, `translation_enabled`, `command_mode`, `telemetry`, `per_app_mode`, `auto_start`, `auto_update`, `onboarding_completed`).

### Improvements
- Removed unused dead code and dependencies (`PanelHeader`, three unused SVG icon assets, unreachable standalone `about` view, and `vite-plugin-svgr`), and updated read-only `whisper.cpp` path hints and placeholders to reflect Browse-only selection.
- Expanded automated test coverage to 514 Rust tests and 291 frontend tests across 44 suites.

## [0.8.0] - 2026-11-27

### New Features
- Added Dark (Warm Obsidian), Light (Warm Paper), and System theme modes in General settings, synchronized automatically across the main window and the floating widget overlay.
- Redesigned the entire desktop interface with a warm monochrome matte design system, ember focus accents, directional page transitions, sliding tab/mode indicators, tactile button feedback, and full `prefers-reduced-motion` support.
- Redesigned the Home workspace with a split left stack pairing a compact 4-state Voice Console card (clean idle button, audio-reactive recording ripples with Stop morph, orbiting processing ring, and brief success confirmation flash) with an Active Setup card (microphone and Speech & LLM quick links, 1-click Auto / EN / ID dictation language switcher, and live active dictionary term and snippet counts), alongside a calibrated WPM semicircle gauge in Lifetime Telemetry and a sliding mode selector.
- Upgraded the Floating Dock into three hairline-separated navigation groups with a synchronized sliding active indicator pill and expanding active labels, and redesigned toast notifications as top-right elevated cards with optional descriptions and persistent dismiss buttons.
- Redesigned the floating overlay widget into an ultra-compact morphing pill (`92x34` idle with logo and dormant bars, expanding smoothly across recording, formatting, success, and error states) with capsule auto-hide and spring-bloom reveal choreography.
- Redesigned History into a two-column split layout with search, mode filter, All/Pinned segmented toggle, and an Editorial Reader featuring Formatted and Raw STT tabs alongside Pin, Copy, Re-inject, and Delete actions.
- Added multi-folder file appending (up to 20 deduplicated files), native webview drag-and-drop with backend path authorization, per-item queue controls, partial-result retry, and export toast feedback in File Transcription.
- Added search, All/Active/Replacements filter chips, and inline editing to Dictionary, plus search, inline editing, an active trigger count badge, and per-snippet active toggles to Snippets.
- Redesigned all 8 Settings tabs with a sliding vertical navigation rail and added history retention options (30, 90, 180 days, or Forever), an Ollama endpoint and model readiness test, a live Audio microphone level meter with device refresh, and a running-applications picker with a 3-second active-app countdown in App Rules.
- Redesigned the 8-step Onboarding wizard with an updated progress layout and persisted resume-step support across data-directory restarts.
- Added responsive layouts across all desktop views (Home, File Transcription, History, Dictionary, Snippets, all 8 Settings tabs with collapsible horizontal tab navigation on narrow windows, and Onboarding) plus a `680x520` minimum window size guard so both compact (`900x600`) and full-screen windows render without clipping or dock overlap.

### Bug Fixes
- Fixed duplicate controls in General settings and routed the system tray About action directly into the Settings About tab.
- Fixed inline dictionary edits to update records atomically by ID so entry identity and usage counts are preserved instead of replacing rows.
- Fixed onboarding navigation when returning from STT setup to the Microphone step and ensured persisted resume state clears cleanly on completion.
- Fixed a non-Windows Clippy `needless_bool` failure in data-directory network path detection on macOS and Linux.

### Improvements
- Added English and Indonesian translations across all redesigned v2 screens, settings controls, Active Setup quick-switcher, and compact widget states.
- Expanded automated test coverage across UI primitives, theme synchronization, FloatingDock, HomeView, FloatingWidget, History, Dictionary, Snippets, File Transcription, Settings tabs, and Onboarding (265 frontend tests and 488 Rust tests).

### Security
- Upgraded `rusqlite` to 0.43.0 (bundled SQLite 3.54.1) and updated `cookie`, `rustls-webpki`, and `url` to clear four RustSec security advisories (`RUSTSEC-2026-0382`, `RUSTSEC-2026-0459`, `RUSTSEC-2026-0592`, and `RUSTSEC-2026-0594`).

## [0.7.1] - 2026-10-19

### Bug Fixes
- Fixed the floating widget never appearing on macOS and Linux. The overlay window is created hidden and waited for a frontend readiness signal that ran inside `requestAnimationFrame`, which WebKit suspends while the window is hidden. The backend now reveals the window from its page-load hook, so the white-flash mitigation is preserved on all platforms.
- Fixed the reveal IPC documentation describing the frontend as the driver of window visibility.

### New Features
- Added a Debian package for Linux alongside the AppImage. It installs a binary under `/usr/bin`, adds an app menu entry, and uninstalls through the package manager.

### Improvements
- Added a regression test asserting the widget entry point never gates the reveal on `requestAnimationFrame`.

## [0.7.0] - 2026-10-18

### New Features
- Added macOS support: `.dmg` installers for Apple Silicon and Intel, ad-hoc signed.
- Added Linux support: `.AppImage` installer for x86_64, X11 sessions only.
- Added native file and folder pickers on macOS and Linux.
- Added single-instance guard on macOS and Linux.
- Added dock-reopen handling on macOS (clicking the dock icon restores the main window).
- Added a startup notice when the Linux session is Wayland, where dictation is not available yet.

### Bug Fixes
- Fixed text paste on macOS to use Command+V instead of Control+V.
- Fixed the default hotkey on macOS to Super+Shift+Space (Ctrl+Space is reserved for input-source switching).
- Fixed the active-window and clipboard tests so they compile and pass on macOS and Linux.
- Fixed voice command letter shortcuts failing to compile outside Windows.

### Improvements
- CI now runs the full check suite on Windows, macOS, and Linux.
- Startup setting label is no longer Windows-specific.
- Onboarding whisper.cpp instructions match the host platform.
- Upgraded `zip` to 9.0.5 and `rustls` to 0.23.46 to clear seven security advisories.

## [0.6.23] - 2026-10-18

### Added
- Added a recovery path when a chosen data directory grants write access to another local account. The app explains the problem and, with confirmation, restricts the folder to the current user, SYSTEM, and Administrators, then continues. A fresh folder on any non-system drive inherits that broader access, so the feature was previously unusable there.

### Fixed
- Fixed the data directory permission check reporting a valid database as invalid when its files were unreadable. The ACL failure now carries its own error code instead of a generic data directory error.

## [0.6.22] - 2026-10-18

### Added
- Added a recovery action to error toasts. A transcription error offers the settings tab that fixes the reported cause, and a hotkey conflict offers the shortcuts tab.
- Added the injection result to the `transcription_complete` event. Home and the floating widget now name the application that received the text, and show the error tint instead of a success tint when it never arrived. The toast in that case offers a copy action.
- Added a banner on Home when no transcription engine is configured, with a button that reopens setup.
- Added a plain-language startup failure screen with a retry action. The raw message moved behind an expandable technical details section.

### Fixed
- Fixed duplicate toasts keeping the first toast's action, which could copy an older transcript. The newest action now wins, and an existing action is kept when a repeated toast arrives without one.
- Fixed success and info toasts announcing their type only through color and icon. A screen-reader-only prefix now names it.
- Fixed the greeting rendering a hardcoded ", User!" or ", Pengguna!" suffix.
- Fixed the floating dock covering the bottom hint at short window heights.
- Fixed the Home greeting rendering as a second-level heading with no first-level heading on the page.

## [0.6.21] - 2026-10-18

### Fixed
- Fixed body and placeholder text failing the WCAG AA contrast minimum. The dim text token moved from `#7a7268` to `#9a938a`, raising contrast from 3.95:1 to 6.16:1 on the primary background.
- Fixed the focus indicator failing the non-text contrast minimum. The ring moved from 40 percent accent to full accent, raising contrast from 1.93:1 to 5.99:1.
- Fixed reduced-motion preferences being honored only for the widget pill. Every animation and transition now collapses under `prefers-reduced-motion: reduce`.
- Fixed row actions in History, Dictionary, and Snippets being invisible until hover. They now render at 40 percent opacity by default.
- Fixed filtered-empty History showing the first-use empty message. It now names the search that matched nothing and offers a clear filters button.
- Fixed the Dictionary empty state not pointing at the add row above it.
- Fixed the file selection count reading "{count} file(s) selected".
- Fixed the Indonesian statistics empty state using the informal "statistikmu" beside formal "Anda" elsewhere.
- Fixed icon sizing using fractional spacing values inconsistent with the rest of the app.

## [0.6.20] - 2026-10-11

### Fixed
- Fixed a lock-order inversion between push-to-talk dispatch and hotkey rebinding that could deadlock. Dispatch now acquires the event lock without blocking and skips the press on contention.
- Fixed the tray record item update blocking the hotkey thread while the shortcut plugin lock was held. The update is now queued to the main thread.
- Fixed the translation fallback notice appearing when the output was empty and nothing was inserted.
- Fixed the target language being recorded when translation fell back to the original text.
- Fixed the history search input lacking an accessible name.
- Fixed the Home screen translation target option carrying an inconsistent label.
- Fixed interrupted data-directory migration recovery aborting when the source directory had no master key.
- Fixed `auto_start` and `auto_update` accepting non-boolean values before they were persisted.
- Fixed Settings status timers (pending hotkey status and shortcuts applied reset) surviving unmount, reschedule, or a repeated hotkey apply.
- Fixed the onboarding STT language select lacking an accessible name.
- Fixed the updater reading the latest version and the release body without size limits.
- Fixed event listener cleanup stopping at the first rejected registration, and unhandled promise rejections from listener registration and unlisten chains.
- Fixed the hotkey recorder consuming Tab and Escape. Escape now cancels recording and Tab moves focus.
- Fixed the data-directory onboarding step leaving its primary button disabled after a failed attempt.
- Fixed duplicate identical toasts stacking while an earlier copy was still visible.
- Fixed the sound module decoding WAV samples with a deprecated iterator.

### Changed
- Raised the declared minimum Rust version to 1.90, required by the autostart plugin.
- Corrected the ring buffer description in the agent instructions and README.

### Security
- Upgraded rustls to 0.23.45, fixing RUSTSEC-2026-0285, a TLS 1.3 handshake issue.

## [0.6.19] - 2026-10-10

### Changed
- Removed dead overlay and hotkey helpers.
- Removed the unused raw response field from the speech-to-text engine.

### Fixed
- Fixed usage statistics applying stale load results. Loads now carry a monotonic request token.
- Fixed dictionary batch upserts reporting the wrong number of changed entries.
- Fixed the tray Toggle Recording item staying enabled while a transcription was processing.
- Fixed re-inject reporting a generic error when refused during recording or processing. It now reports an invalid state transition.
- Fixed history pruning deleting entries when retention was set to zero days. Zero now disables pruning.
- Fixed snippet expansion re-expanding text inserted by an earlier trigger. Triggers now expand in a single left-to-right pass.
- Fixed translation requests using the formatting prompt prefix instead of a dedicated translation prefix.

### Security
- Capped HTTP response bodies before buffering in the Groq STT, Groq LLM, and Ollama clients.

## [0.6.18] - 2026-10-10

### Added
- Added clipboard image restore. An image on the clipboard now survives dictation and is restored after the text is injected.

### Changed
- Reused capture and resample buffers in the audio hot path, reducing per-callback allocations.

### Fixed
- Fixed the microphone meter holding its lock while joining the capture thread, which could stall a device change.
- Fixed file-transcription chunk boundaries cutting through words. Chunks now cut at windows below a silence threshold and extend up to 5 seconds through uniform speech before a forced cut at the quietest window.

## [0.6.17] - 2026-10-10

### Changed
- Corrected the agent instructions and README claims about VAD, STT, and feature gates to match the code.
- Removed the empty `local-stt` and `local-vad` Cargo features and the unused unix `libc` dependency.
- Declared backend-written settings keys (`stt_model`, `auto_start`, `auto_update`, `floating_widget_pos`) in the frontend types.
- Extended the i18n test to reject en and em dashes across the whole catalog source.
- Documented the accepted prerelease comparison edge in the updater and the ASCII-only behavior of dictionary uniqueness.

## [0.6.16] - 2026-10-10

### Added
- Added a Load more control to history, using the existing limit and offset support.

### Changed
- Moved hardcoded UI strings into the i18n catalogs (en and id).

### Fixed
- Fixed onboarding not rendering the toast container, hiding notices during first-run setup.
- Fixed unnamed switches and selects in Settings and History lacking accessible names.
- Fixed onboarding primary actions accepting repeated dispatch while an action was in flight.
- Fixed the whisper.cpp binary path defaulting to a seeded placeholder value that could be treated as a real path. The path now defaults to empty with a placeholder hint, and existing seeded values are cleared on startup.

## [0.6.15] - 2026-10-10

### Added
- Added automatic startup registration for the `auto_start` setting through the Tauri autostart plugin.
- Added a startup update check when `auto_update` is enabled. An available update now shows a notice with the new version.

### Changed
- Release builds now log at info level by default. `RUST_LOG` opts into debug.
- CI now runs the frontend test suite after the frontend build.

### Fixed
- Capped the release body the updater surfaces to the frontend.

## [0.6.14] - 2026-10-10

### Changed
- Set a 5-second SQLite busy timeout on every connection.

### Fixed
- Fixed dictation injecting into the wrong window when the user switched windows while the text was processing. The target window is re-verified immediately before injection and injection aborts with a visible error on mismatch.
- Fixed hotkey rebinding racing a push-to-talk press. Rebinding now verifies the old binding is released, retries once, and rolls back on failure, and the press path is serialized with rebind.
- Fixed a stale audio level emitter surviving a stop and start within one tick.

## [0.6.13] - 2026-10-10

### Added
- Added a user-visible notice when translation is skipped because the selected engine does not support it, or falls back to the original text.

### Changed
- Moved transcript export, history export, and dictionary import off the main thread so large operations no longer freeze the window.

### Fixed
- Fixed file-transcription jobs continuing to format later segments after an STT timeout. Remaining segments keep their raw text.
- Fixed file-transcription progress not advancing on stopped segments after a cancellation.

## [0.6.12] - 2026-10-10

### Changed
- API keys are now trimmed of surrounding whitespace before they are encrypted. Keys saved before this version with surrounding whitespace must be re-entered.

### Fixed
- Fixed the keystroke fallback not handling tabs. Text is now split at tabs as well as newlines, a Tab key is emitted between segments, and the character count matches the injected text.
- Fixed list loading indicators staying active when a mutation failed.
- Fixed data-directory migration failing when the master key is absent. The database now migrates independently and a missing key is logged as a warning.
- Fixed corrupt setting values reading back differently through the two settings readers.

### Security
- Fixed an `open_url` allowlist bypass where crafted URLs could present a different authority than the one opened. URLs are now parsed with the `url` crate.

## [0.6.11] - 2026-10-07

### Fixed
- Opened external URLs through `open::that_detached` so Windows uses ShellExecuteW as intended, instead of the `cmd /c start` path.
- Closed a race where the onboarding microphone meter could start beside an active recording. The meter now refuses to install a capture once recording has begun, and stopping the meter is always allowed.
- Clamped the `test_whisper_cpp` thread count to the supported range, matching the setting used during transcription.
- Routed dictionary import through the shared case-insensitive conflict target, so imported words differing only by letter case collapse into one entry.
- Guarded dictionary and snippet deletion against a stale list reload, so a late-resolving load no longer resurrects a removed entry.

## [0.6.10] - 2026-10-06

### Changed
- Preserved supported audio formats while adapting file decoding to symphonia 0.6.1. Files with a default audio track now select it preferentially.
- Upgraded rusqlite from 0.32 to 0.40.2 and bundled SQLite from 3.46.0 to 3.53.2. Existing storage behavior remained unchanged.
- Completed the final dependency upgrade in the 0.6.x remediation plan.

### Removed
- Removed the unused `@tauri-apps/plugin-log` package.

## [0.6.9] - 2026-10-06

### Fixed
- Fixed dictionary words differing only by letter case coexisting and one silently shadowing the other within the same language. The schema now keeps the most-used entry for each case-insensitive word and language, then enforces a matching unique index. Each transactional migration step now writes its schema version in the same transaction.
- Fixed history pages duplicating or skipping rows with the same timestamp. Pagination now breaks ties by ID.
- Fixed usage statistics assigning daily totals by UTC instead of the user's local date. Daily buckets now use local dates, and recent statistics cover a calendar range.

### Changed
- Checkpointed the write-ahead log before creating the pre-migration backup, preserving committed rows left by an unclean previous session. Remaining sidecars are copied best-effort.

## [0.6.8] - 2026-10-06

### Added
- Added a `set_mic_meter` command, increasing the IPC command count from 48 to 49.

### Fixed
- Fixed the onboarding microphone level meter staying at zero because audio levels were only emitted during recording. The selected device now streams levels while the onboarding step is open.
- Fixed onboarding meter emitters remaining active after a rapid device change. Generation checks stop superseded emitters and cancel stale captures.

## [0.6.7] - 2026-10-06

### Fixed
- Fixed API keys typed shortly before leaving Settings being dropped within the debounce window. The pending value is now saved on unmount.
- Fixed file-transcription batches remaining locked in the running state when progress-listener subscription failed. The failure now resets the batch state and shows an error.
- Fixed history rows reverting to stale data when an in-flight fetch completed after a delete, clear, or pin action. History mutations now invalidate older fetches, and dictionary and snippet stores reject out-of-order load results.
- Fixed list loading indicators remaining active after successful mutations invalidated an in-flight fetch. Mutations now clear the loading state.
- Fixed waveform listener failures producing unhandled promise rejections.
- Fixed unknown mode IDs displaying raw translation keys. External IDs now display as readable labels.
- Fixed onboarding language-save failures providing no user feedback.
- Fixed copy buttons showing a success indicator when the clipboard write failed.

### Changed
- Kept error toasts visible for 8 seconds and announced them to screen readers. Success and info toasts remain visible for 3 seconds.
- Delayed downloaded file cleanup by one second so WebView2 can commit the download.
- Consolidated six local error-code helpers into one shared helper, removing duplicate code and type casts.
- Removed unused audio-level state and the waveform level prop.

## [0.6.6] - 2026-10-06

### Fixed
- Fixed mid-file audio decode failures discarding completed transcript text. Non-empty partial transcripts are now retained, with the decode reason reported unless an earlier STT issue already explains the incomplete result. Failures before any text is transcribed still return the decode error.
- Fixed history insert failures discarding completed file transcripts. The failure is logged, and the result is still returned.
- Fixed the resampler flush appending raw interleaved samples from an incomplete frame to mono audio. The incomplete frame is now dropped.
- Fixed PDF exports replacing 18 defined CP1252 WinAnsi characters with question marks. The mapping now covers all defined characters in the 0x80-0x9F range; undefined positions still export as question marks.

## [0.6.5] - 2026-10-06

### Fixed
- Fixed clipboard restoration replacing content copied while dictated text was on the clipboard. Restoration now skips when the clipboard no longer contains the dictated text.
- Fixed quiet speech passing the noise gate only to be discarded by the voice threshold without notice. The gate now derives from the voice threshold, and discarded no-speech recordings show an informational notice.
- Fixed captured audio growing without bound if the level-emitter task failed. A 300-second sample cap now bounds the capture ring independently; resampler flush can add at most one block beyond the cap.
- Fixed command-mode verification accepting an unknown recording target or confusing two windows in the same process. It now checks the exact window handle and fails closed when verification is unavailable.
- Fixed command-mode keystrokes running on an asynchronous runtime worker. Command execution now runs on the blocking pool.
- Fixed startup hotkey conflicts leaving the app without a working hotkey or user-visible feedback. The failure is persisted and shown once as an error toast; rebinding clears it only after registration succeeds.
- Fixed process paths longer than the 260-character buffer disabling per-app mode detection. The process path buffer now supports up to 1024 UTF-16 units.

### Changed
- Logged sound cue playback and stream failures at warn level instead of debug.
- Renamed the tray item to "Toggle Recording" to reflect that it toggles recording.

## [0.6.4] - 2026-10-06

### Fixed
- Fixed the rule-based cleaner inserting spaces inside numbers, times, and web addresses. `3.14` became `3. 14`, `12:30` became `12: 30`, and `example.com` became `example. Com`.
- Fixed the default filler list removing the legitimate words "like" and "you know" from dictated text.
- Fixed long dictations silently falling back to the rule-based cleaner because the Groq completion limit was fixed at 500 tokens. The limit now scales with the input length up to 8192 tokens.
- Fixed an empty whisper.cpp transcription being saved as an empty history entry instead of reporting an error.
- Fixed history and telemetry crediting the selected engine when the rule-based fallback actually produced the text.
- Fixed missing confidence data from Groq silently skipping the English verification pass. Unknown confidence now triggers verification.
- Fixed whisper.cpp failure output reaching logs and the UI unsanitized.

### Security
- Redacted Groq API keys from debug output and stored a SHA-256 hash instead of the raw key in the speech-to-text engine cache key.

### Changed
- Honored server Retry-After headers on Groq rate limits and added jitter to exponential retry backoff.
- Added an explicit 30-second timeout to Groq LLM requests.
- Returned an error instead of panicking when building the shared HTTP client fails.

## [0.6.3] - 2026-10-06

### Fixed
- Fixed unknown engine, language, and hotkey mode values being silently accepted or coerced. Settings are now validated when written and when read; an unrecognized value is rejected instead of falling back to a different engine.
- Fixed whisper.cpp thread counts above 32 being persisted. Thread counts are now clamped to 1 through 32 in both the settings inputs and the backend.
- Fixed `re_inject` inserting text while a dictation was still recording or processing. Re-injection is now rejected unless the pipeline is idle or in the error state.
- Fixed restarting the app while a recording or file transcription was active. Restart now asks for confirmation before interrupting the work.
- Fixed concurrent file dialogs opening twice on rapid double-click. The export directory and data directory pickers now share the same single-dialog guard as the audio picker.
- Added length limits to all IPC inputs that previously accepted unbounded text, including dictionary, snippet, per-app, settings, search, and export fields.

### Security
- Escaped leading `=`, `+`, `-`, `@`, tab, and carriage return characters in exported CSV history, preventing spreadsheet formula injection.
- Restricted the update release link to `https://github.com/` URLs; other schemes and hosts are discarded.
- Opened external URLs through ShellExecuteW instead of `cmd /c start`, removing the command-line percent-expansion surface.

## [0.6.2] - 2026-10-04

### Fixed
- Fixed data-directory recovery treating a graduated JSON marker as a filesystem path, which could replace a valid database with an empty one when the target master key was missing. Migration now uses the marker's active directory as its source.
- Fixed interrupted master key writes corrupting `master.key` and making stored API keys unreadable. Key files are now written atomically.

### Security
- Rejected custom data directories whose ACL grants write or control rights to an unapproved principal. Common read grants are also rejected when they overlap those rights. The error identifies the offending account; allowed principals are the current user, SYSTEM, Administrators, CREATOR OWNER, and OWNER RIGHTS.
- Required the whisper.cpp binary path to match a token written when the binary is selected in Settings. Existing whisper.cpp setups must re-select the binary once after updating.
- Restricted legacy unencrypted `master.key` files to the default data directory. A raw key in a custom directory now fails closed and requires the API key to be entered again in Settings; migration re-wraps legitimate legacy keys.

### Changed
- Limited log retention to 14 daily files and stored logs under the active data directory.

## [0.6.1] - 2026-10-04

### Fixed
- Fixed dictated text going to the floating widget instead of the target app after the widget reappeared. The widget window no longer takes keyboard focus.
- Fixed duplicate start or stop requests causing an "Invalid state transition" error. The losing request is now ignored.
- Fixed a late result from an earlier dictation forcing a newer recording into the error state. Results from older sessions are now ignored.
- Fixed the keystroke fallback cutting text at the first line break. Multi-line text is now typed in full, and the recorded character count matches the injected text.
- Fixed paste and voice command shortcuts failing on non-Latin keyboard layouts. Shortcuts now use layout-independent keys.

### Security
- Restricted the Content Security Policy `connect-src` directive to the app's own origin. The UI makes no direct network calls, so the Groq and Ollama endpoints were removed.

## [0.6.0] - 2026-10-03

### Added
- Added file transcription for MP3, WAV, M4A, AAC, FLAC, and OGG files up to 60 minutes. Users choose Groq Whisper or whisper.cpp and the audio language per job, can toggle LLM cleanup with a selectable engine and dictionary replacements, and can cancel a running job. An STT failure partway through keeps the finished part of the transcript and reports what was skipped. Results are saved to History under the File mode. Dictation keeps working while a file is processed.
- Added bulk file transcription: up to 20 files per batch, processed one at a time. A failed file is reported and the batch continues; cancel stops the remaining files. Each file shows a live processing timer and its final duration.
- Added transcript export as TXT, Word (DOCX), or PDF, one file per audio file, named after the audio and never overwriting existing files. PDF uses a built-in Latin font; characters outside the supported WinAnsi set print as `?`.

### Changed
- whisper.cpp process timeout now scales with audio length (minimum 300 s) instead of a fixed 300 s.
- Usage totals and the WPM gauge exclude file transcriptions.

## [0.5.2] - 2026-10-02

### Fixed
- Fixed the floating widget remaining invisible after a long idle period with auto-hide enabled. The WebView2 renderer could stop responding while hidden. The widget now acknowledges reveal requests, and the backend reloads the widget webview when no acknowledgement arrives within 1.5 s, then resynchronizes pipeline state.
- Fixed short utterances of 1 s or less being discarded by the accidental-tap guard. The guard now discards only recordings without at least 250 ms of sustained voice.
- Fixed the stop cue peaking above the 0.4 playback limit. The cue is now normalized to a -9 dBFS peak and its DC offset is removed; duration, sample rate, and timbre are unchanged.

### Changed
- Split the start sound cue into a two-stage woodblock pair: a deep press cue plays the moment the hotkey registers, and a consonant ready cue a perfect fifth higher plays once the microphone stream is live, signaling when speech can begin. Hotkey-to-ready latency was logged at debug level.

## [0.5.1] - 2026-09-18

### Fixed
- Fixed the first launch showing "Failed to load settings" because the application window loaded before the backend was ready
- Fixed the microphone remaining active after recording stopped and stale audio appearing in a later session when stop or cancel overlapped audio device initialization
- Fixed history and dictionary exports failing to save without showing an error
- Fixed long recordings failing on slow connections after audio was uploaded up to four times; upload timeouts now match the maximum recording duration and timed-out uploads are not retried
- Fixed log files not being written when the selected data directory failed validation and the app fell back to the default directory
- Fixed a stored Groq API key being reported as unset when decryption failed after a data directory migration or backup restore; the error now identifies the decryption problem
- Fixed the History search keyword being cleared when a transcription completed while the user was typing
- Fixed failed history searches showing no error while retaining the previous results
- Fixed a manually selected onboarding microphone being replaced by the default device when device scanning finished late
- Fixed dictated text remaining in the clipboard when the previous clipboard content was not text

### Changed
- Reduced Indonesian transcription retries by running second-language verification only when confidence in the first result is low; explicitly selecting Indonesian skips verification
- Read settings once per transcription instead of approximately fifteen times, reducing repeated database blocking on the interface
- Stopped the floating widget from loading unused history and statistics data for each transcription
- Moved audio device initialization off the application runtime so level indicators and the overlay remain responsive when a device responds slowly
- Debounced floating widget position saves until dragging stops instead of scheduling a database write for every movement
- Stopped the widget idle monitor cleanly during application shutdown and removed its twice-per-second duplicate database read
- Versioned database schema migrations and ran them in transactions so failures are surfaced; existing databases remain readable without data loss

### Security
- Removed the unused permission that allowed the web interface to emit forged internal events
- Tightened the Content Security Policy with `object-src`, `base-uri`, and `frame-ancestors`
- Pinned runtime dependency versions exactly so lockfile updates cannot introduce untested versions into release builds

## [0.5.0] - 2026-09-16

### Added
- Floating widget auto-hide after configurable idle period (3-60 seconds or disabled, default off)
- Animated widget visibility transitions with capsule shrink, fade out, and reverse reveal sequence
- Auto-hide setting with duration input in General tab Appearance section
- Idle timer reset on hover, click, or hold interactions with the floating widget
- Auto-hide suspension during recording and processing states
- Reduced-motion preference support for widget visibility animations

## [0.4.10] - 2026-09-13

### Security
- Pin all GitHub Actions to immutable commit SHAs in CI and release workflows
- Add cargo audit to the CI pipeline
- Upgrade h2 past RUSTSEC-2026-0258 and quick-xml past RUSTSEC-2026-0194 and RUSTSEC-2026-0195
- Stop echoing the decrypted Groq API key to the UI and expose a configured indicator instead

## [0.4.9] - 2026-09-13

### Fixed
- Reveal hover action rows on keyboard focus across history, dictionary, snippets, and home views
- Add accessible labels to icon-only buttons and restore focus-visible rings on interactive controls
- Cancel stale test status timers on retest in STT settings, onboarding, and LLM settings
- Clear copy feedback and toast timers on unmount and cleanup
- Cancel debounced API key updates when their component unmounts
- Move i18n locale mutation out of the render path into store subscriptions
- Guard dictionary, snippet, shortcut, and per-app mutations against duplicate in-flight submissions
- Scope audio level updates to the waveform so HomeView no longer rerenders at 20 Hz
- Wrap onboarding in the application error boundary
- Replace blind settings casts with type guards across all settings tabs and onboarding
- Route dictionary panel strings through the i18n catalog
- Detach the waveform audio listener reliably on fast unmount
- Normalize empty usage statistics to zeroed defaults to avoid error boundary crashes

### Changed
- Document that CSP style-src unsafe-inline remains required for the WebView2 transparency workaround

## [0.4.8] - 2026-09-13

### Fixed
- Expose load errors with a retry action in history, dictionary, snippets, and stats panels instead of rendering empty states
- Surface mutation failures across settings, history, dictionary, snippets, and per-app actions through a shared invoke wrapper and toast
- Sequence settings loads so a slow earlier response can no longer overwrite newer state
- Reload settings after a failed optimistic update to reconcile displayed values
- Surface recording start and stop failures instead of leaving the button silent
- Re-check the foreground window before command-mode injection and abort when focus drifted

## [0.4.7] - 2026-09-13

### Fixed
- Preserve non-text clipboard content such as images during injection
- Restore the original clipboard content on every paste outcome through an RAII guard
- Release modifier keys when keystroke paste errors mid-sequence
- Persist whisper binary and model paths atomically in one transaction
- Reject non-string API key values instead of silently clearing the stored key
- Create the encryption master key exclusively and re-read on concurrent first-run conflicts
- Checkpoint the source WAL file before data-directory migration copies the database
- Reject history exports above the record cap instead of silently truncating
- Use an LLM-specific error code for missing LLM API keys so frontend labels are correct
- Cap the whisper initial prompt to its effective context window
- Serialize start and stop sound cues so they no longer overlap
- Fail closed when plaintext legacy API keys cannot be encrypted during migration
- Bind whisper execution to the canonical binary path selected in the picker

### Changed
- Drop redundant snippets trigger index covered by the unique constraint

## [0.4.6] - 2026-09-13

### Fixed
- Cancel partially initialized audio capture on startup failure instead of leaving it orphaned
- Kill hung whisper-cli processes on timeout and return a typed error instead of wedging the pipeline in Processing
- Serialize clipboard injection transactions process-wide to prevent concurrent read, write, paste, and restore races
- Keep stop and cancel responsive while the audio device initializes by invalidating aborted sessions via generation IDs

## [0.4.5] - 2026-09-13

### Fixed
- Prevent recovery-path panic by making logging initialization idempotent
- Reject truncated LLM responses with finish_reason length instead of injecting incomplete text
- Stop recordings at the exact 300-second cap boundary
- Reject backslash URL authority ambiguity in open_url allowlist
- Sanitize Ollama provider error bodies before logging
- Resolve npm audit advisories in dev dependencies (esbuild, postcss, browserslist, nanoid, js-yaml, baseline-browser-mapping)

### Security
- Ignore local master key, database, and data marker files in git
- Set explicit least-privilege permissions in CI workflows
- Remove unused asset protocol entry from CSP

## [0.4.4] - 2026-09-12

### Fixed
- Surface settings load failure and gate onboarding on clean state
- Serialize hotkey dispatch and guard PTT key-down state
- Persist data directory active location label in Settings after Apply
- Record data directory fallback errors in diagnostic file with recovery path
- Clear stale diagnostic errors on healthy startup

### Added
- Add RCA report for v0.4.3 onboarding and PTT race bugs
- Add MIT LICENSE file and rewrite README for v0.4.3 accuracy
- Add Restart now button in Settings General and onboarding after data directory change

### Changed
- Update AGENTS.md documentation

## [0.4.3] - 2026-08-24

### Added
- Modularize onboarding flow with step-by-step configuration
- Configurable data directory with validated migration (DB, master key, logs)
- DPAPI-backed encryption hardening for Windows
- Offload text injection to background thread

### Fixed
- Recover from custom data directory failures and graduate marker
- Resolve clipboard injection race condition
- Eliminate white flash on floating widget overlay (workaround for Tauri issue 14515)

### Changed
- Harden IPC input validation
- Improve security, safety, and frontend robustness
- Secure whisper paths with validation

## [0.4.2] - 2026-07-12

### Added
- Prevent white-square flash and handle 404 gracefully
- Navigation controls, how-it-works section, and next-steps guidance in onboarding
- Language-aware STT re-verification, LLM prompting, and translation guard

### Changed
- Enhance onboarding UX with improved flow and refined transitions
- Redesign onboarding welcome step
- Extract debounced API key input into reusable hook

## [0.4.1] - 2026-07-08

### Added
- Full i18n system with Indonesian and English translations

### Changed
- Improve accessibility in UI components and onboarding UX

## [0.4.0] - 2026-07-07

### Added
- Offline whisper.cpp STT engine with multi-engine support (feature-gated)
- Off LLM engine mode (pass-through without formatting)
- Native file picker for whisper binary and model paths
- Toast notification system and Groq API test connection command
- Custom NSIS installer with custom icons and shortcut repair hooks

### Fixed
- Add error-safe store operations and UI fallbacks for error states
- Fix WAV odd chunk padding

### Changed
- Hook optimizations
- Update README and all Tauri icons with new VoxiType icon
- Update offline whisper.cpp documentation

## [0.3.2] - 2026-07-03

### Added
- Usage statistics dashboard with server-side aggregation
- Redesign dashboard stat cards with custom SVG icons and WPM half-ring gauge
- Compute usage stats from full transcription history instead of telemetry rollup
- Localize hardcoded unit strings in HomeView stats

### Fixed
- Hardening, filler cleanup, and state hygiene

### Changed
- Align stat card values and units with CSS grid layout

## [0.3.1] - 2026-06-30

### Added
- Recording timeout, prefix FTS5 search in history, and debounced history updates
- CSP hardening

### Fixed
- Improve clipboard injection reliability with retry backoff
- Improve silence trimming

## [0.3.0] - 2026-06-27

### Added
- 5-step onboarding flow with Groq API test and hotkey setup
- I18n keys for all onboarding steps
- Test Groq API command to verify API key and IPC wrapper
- Prevent double instance with named mutex (WebView2 conflict prevention)

### Removed
- Remove local Whisper STT (simplify to Groq-only engine)
- Remove VAD and ring buffer
- Cleanup dead code and unused commands

### Fixed
- Add error handling to all save functions, i18n features, and hotkey operations
- Add i18n for onboarding labels

### Changed
- Improve onboarding UX, modularize commands structure, and replace sound files with WAV format

## [0.2.0] - 2026-06-25

### Added
- Persistent floating widget, home dashboard redesign, and STT engine caching

### Fixed
- Prevent double STT transcription in command mode
- Fix Unicode panic in dictionary replacement

### Changed
- Complete visual redesign of UI
- Improve resilience with mutex poisoning recovery and processing timeout
- Apply cargo fmt across audio/capture, commands, lib, and overlay

## [0.1.0] - 2026-06-21

### Added
- Initial VoxiType foundation with Tauri 2.x voice-to-text desktop app
- API key encryption with AES-256-GCM
- Per-app formatting modes with active window detection
- Voice command mode for keystroke macros
- Enhanced UI with settings panels
- Clear history with keep-pinned option
- Groq STT language parameter support
- Harden LLM prompts
- State machine error handling overhaul
- Overlay positioning improvements
- I18n reactivity

[unreleased]: https://github.com/TrygerZ/VoxiType/compare/v0.6.11...HEAD
[0.6.11]: https://github.com/TrygerZ/VoxiType/compare/v0.6.10...v0.6.11
[0.6.10]: https://github.com/TrygerZ/VoxiType/compare/v0.6.9...v0.6.10
[0.6.9]: https://github.com/TrygerZ/VoxiType/compare/v0.6.8...v0.6.9
[0.6.8]: https://github.com/TrygerZ/VoxiType/compare/v0.6.7...v0.6.8
[0.6.7]: https://github.com/TrygerZ/VoxiType/compare/v0.6.6...v0.6.7
[0.6.6]: https://github.com/TrygerZ/VoxiType/compare/v0.6.5...v0.6.6
[0.6.5]: https://github.com/TrygerZ/VoxiType/compare/v0.6.4...v0.6.5
[0.6.4]: https://github.com/TrygerZ/VoxiType/compare/v0.6.3...v0.6.4
[0.6.3]: https://github.com/TrygerZ/VoxiType/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/TrygerZ/VoxiType/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/TrygerZ/VoxiType/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/TrygerZ/VoxiType/compare/v0.5.2...v0.6.0
[0.5.2]: https://github.com/TrygerZ/VoxiType/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/TrygerZ/VoxiType/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/TrygerZ/VoxiType/compare/v0.4.10...v0.5.0
[0.4.10]: https://github.com/TrygerZ/VoxiType/compare/v0.4.9...v0.4.10
[0.4.9]: https://github.com/TrygerZ/VoxiType/compare/v0.4.8...v0.4.9
[0.4.8]: https://github.com/TrygerZ/VoxiType/compare/v0.4.7...v0.4.8
[0.4.7]: https://github.com/TrygerZ/VoxiType/compare/v0.4.6...v0.4.7
[0.4.6]: https://github.com/TrygerZ/VoxiType/compare/v0.4.5...v0.4.6
[0.4.5]: https://github.com/TrygerZ/VoxiType/compare/v0.4.4...v0.4.5
[0.4.4]: https://github.com/TrygerZ/VoxiType/compare/v0.4.3...v0.4.4
[0.4.3]: https://github.com/TrygerZ/VoxiType/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/TrygerZ/VoxiType/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/TrygerZ/VoxiType/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/TrygerZ/VoxiType/compare/v0.3.2...v0.4.0
[0.3.2]: https://github.com/TrygerZ/VoxiType/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/TrygerZ/VoxiType/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/TrygerZ/VoxiType/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/TrygerZ/VoxiType/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/TrygerZ/VoxiType/releases/tag/v0.1.0
