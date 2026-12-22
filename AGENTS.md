# VoxiType - Agent Instructions

## Stack
| Layer | Tool | File Pattern |
|-------|------|-------------|
| Desktop | Tauri 2.x | src-tauri/ |
| Frontend | React 19 + Vite 7 + Tailwind 4 | src/ |
| Frontend testing | Vitest + React Testing Library | vitest.config.ts, src/test/ |
| Backend | Rust 1.90+ | src-tauri/src/ |
| State | Zustand 5.x | src/stores/ |
| Storage | SQLite 3.54.1 via rusqlite 0.43.0 | src-tauri/src/storage/ |
| Audio | cpal + rubato; symphonia 0.6.1 for file decode; generation-guarded onboarding microphone meter | src-tauri/src/audio/ |
| VAD | None; block-level noise gate + post-hoc voice check (no VAD module) | src-tauri/src/audio/capture.rs |
| STT | Cloud providers (Groq, ElevenLabs, Deepgram, OpenAI, Custom OpenAI-Compatible) + whisper.cpp (app-managed loopback `whisper-server` or BYO `whisper-cli`) | src-tauri/src/stt/ |
| Offline Manager | Pinned whisper.cpp `b5907` runtime and GGML model manifest, resumable SHA-256-verified downloader, safe zip/tar.gz extractor | src-tauri/src/offline/, src-tauri/src/commands/offline.rs |
| LLM | Ollama Qwen2.5 3B, Groq Llama 3.1 8B, rule-based fallback, Off mode | src-tauri/src/llm/ |
| Dictionary | Word/replacement pairs with hotword boosting | src-tauri/src/storage/dictionary.rs |
| Snippets | Trigger phrase expansion | src-tauri/src/storage/snippets.rs |
| Translation | Optional LLM-based translation pipeline | src-tauri/src/llm/ |
| Command Mode | Voice commands → keystroke macros | src-tauri/src/injection/command.rs |
| Text Injection | enigo + arboard (clipboard paste + keystroke fallback) | src-tauri/src/injection/ |
| Hotkey | Tauri global-shortcut plugin | src-tauri/src/hotkey/ |
| Crypto | AES-256-GCM API key encryption at rest | src-tauri/src/crypto.rs |
| Logging | tracing to stderr + daily-rotated files (14-file retention, active data directory) | src-tauri/src/logging.rs |
| Active Window | Win32 foreground process and window detection | src-tauri/src/active_window.rs |
| Overlay | Floating widget window control | src-tauri/src/overlay.rs |
| Sound Cues | Start/stop tones | src-tauri/src/sound.rs |
| Updater | GitHub Releases version checker | src-tauri/src/updater.rs |
| Util | Shared HTTP client, retry/backoff, atomic file writes | src-tauri/src/util.rs |
| Tray | System tray icon + menu | src-tauri/src/tray/ |
| Data Directory | Marker resolution, copy-on-migrate, Windows ACL validation and one-click restriction for custom directories | src-tauri/src/data_dir.rs, src-tauri/src/data_dir_acl.rs |
| File Transcription | Batch queue (max 20, frontend-driven), one backend job at a time | src-tauri/src/commands/file_transcription.rs, src/stores/fileTranscriptionStore.ts |
| Export | TXT, DOCX (`zip` 9.0.5 pinned, stored entries), PDF (hand-written, built-in Helvetica, WinAnsi with defined CP1252 characters) | src-tauri/src/export.rs |
| Platform Bundles | macOS `.dmg` (ad-hoc signed), Linux `.AppImage` and `.deb`; per-platform Tauri config and Info.plist. The deb declares explicit runtime dependencies because the bundler does not run `dpkg-shlibdeps` | src-tauri/tauri.macos.conf.json, src-tauri/tauri.linux.conf.json, src-tauri/Info.plist |
| Non-Windows Pickers | tauri-plugin-dialog Rust API (`blocking_pick_folder`, `blocking_pick_files`) behind `#[cfg(not(windows))]` | src-tauri/src/commands/misc.rs |
| Single Instance | Windows named mutex in main.rs; tauri-plugin-single-instance on macOS and Linux | src-tauri/src/main.rs, src-tauri/src/lib.rs |

Dictionary uniqueness uses SQLite NOCASE, which folds ASCII only; non-ASCII case variants are not deduped (`src-tauri/src/storage/db.rs` is the source of truth).

## Global Rules

### RTK Proxy
Always use **RTK (Rust Token Killer)** as a proxy for all terminal commands. RTK saves 60-90% tokens by filtering unnecessary output. Examples: `rtk cargo build`, `rtk git status`, `rtk npm run dev`. Use `rtk gain` to view token savings analytics.

### Ask When Uncertain
If you encounter unclear, ambiguous instructions or anything that needs clarification, **ASK ME FIRST**. Do not proceed on assumptions. This includes:
- Incomplete or contradictory feature specifications
- Design/architecture choices not explicitly stated
- Priorities between implementation options
- Whether a change is safe to make without side effects
- Whether to use cloud vs local for a component

### Clean Code
All code in this project must follow **Clean Code** principles:
- Clean, readable, and self-documenting code
- Descriptive and meaningful variable, function, and type names
- Small functions with a single responsibility
- No magic numbers or string literals without named constants
- Explicit and meaningful error handling, not panic
- Comments only for "why", not "what" or "how"
- DRY (Don't Repeat Yourself): avoid code duplication
- Testing as part of the definition of "done"

## Commands
| Task | Command |
|------|---------|
| Dev server | rtk npm run tauri dev |
| Build app | rtk npm run tauri build |
| Rust tests | rtk cargo test --no-default-features (in src-tauri/) |
| Rust lint | rtk cargo clippy --no-default-features -- -D warnings |
| TypeScript check | rtk npx tsc --noEmit |
| Frontend build | rtk npm run build |
| Frontend tests | rtk npm run test |
| Rust build check | rtk cargo check (in src-tauri/) |
| Rust single test | rtk cargo test test_name |

## IPC Commands (70 total across 12 modules)
Commands are registered in `src-tauri/src/commands/mod.rs` and exposed via `lib.rs`.

| Module | Commands |
|--------|----------|
| `recording` | `start_recording`, `stop_recording` |
| `settings` | `get_settings`, `update_setting`, `set_floating_widget_enabled` |
| `history` | `get_history`, `search_history`, `delete_history`, `pin_history`, `clear_history`, `re_inject`, `export_history` |
| `dictionary` | `get_dictionary`, `add_dictionary_word`, `update_dictionary_word`, `set_dictionary_active`, `delete_dictionary_word`, `export_dictionary`, `import_dictionary` |
| `snippets` | `get_snippets`, `add_snippet`, `set_snippet_active`, `delete_snippet` |
| `per_app` | `get_per_app_modes`, `set_per_app_mode`, `delete_per_app_mode`, `get_active_app`, `list_running_apps` |
| `custom_modes` | `get_custom_modes`, `create_custom_mode`, `update_custom_mode`, `delete_custom_mode`, `test_custom_mode_prompt` |
| `providers` | `test_stt_provider`, `test_llm_provider`, `fetch_llm_models` |
| `offline` | `get_offline_catalog`, `download_offline_item`, `cancel_offline_download`, `delete_offline_item`, `activate_offline_item`, `stop_whisper_server` |
| `misc` | `get_microphones`, `set_hotkey`, `get_app_info`, `check_updates`, `open_url`, `reveal_floating_widget`, `reset_widget_idle_timer`, `ack_widget_hide`, `ack_widget_reveal`, `pick_setup_file`, `set_whisper_cpp_paths`, `pick_data_directory`, `set_data_directory`, `restrict_data_directory`, `get_data_directory`, `restart_app`, `test_groq_api`, `test_whisper_cpp`, `set_mic_meter` |
| `stats` | `get_usage_stats` |
| `file_transcription` | `pick_audio_files`, `register_dropped_audio_files`, `remove_queued_audio_file`, `clear_queued_audio_files`, `transcribe_file`, `cancel_file_transcription`, `pick_export_directory`, `export_transcripts` |

## Critical Files
- `src-tauri/src/main.rs` - Tauri entry, plugin registration
- `src-tauri/src/lib.rs` - Module declarations, AppStateInner, Tauri builder setup
- `src-tauri/src/commands/mod.rs` - IPC handler registration (70 commands)
- `src-tauri/src/export.rs` - Transcript export writers (TXT, DOCX via `zip`, hand-written PDF with built-in Helvetica and defined CP1252 WinAnsi mappings)
- `src-tauri/src/pipeline/state_machine.rs` - Idle→Recording→Processing→Error (Error→Recording)
- `src-tauri/src/pipeline/batch.rs` - run_batch: STT → LLM → translate → replacements → snippets → injection
- `src-tauri/src/pipeline/file_job.rs` - File transcription: chunked STT tracks completed chunks; non-empty partial text is retained after later STT or decode failures, with incomplete stages reported. Segmented LLM formatting preserves raw text for failed segments; replacements. Runs outside the state machine, parallel to dictation.
- `src-tauri/src/commands/file_transcription.rs` - File transcription command: retains non-empty partial transcripts after decode failures and returns completed results when history insertion fails
- `src-tauri/src/audio/file_decode.rs` - symphonia decode to 16 kHz mono, silence-aware chunk splitting, 60-minute cap.
- `src-tauri/src/audio/meter.rs` - generation-guarded onboarding microphone capture state.
- `src-tauri/src/stt/mod.rs` - SttEngine trait + factory (cloud providers, whisper.cpp CLI, managed whisper-server)
- `src-tauri/src/stt/whisper_server.rs` - Managed loopback `whisper-server` supervisor: lazy start on `127.0.0.1`, health polling, idle unload, and `stop()`/`shutdown()` that reap both running and cold-starting children
- `src-tauri/src/offline/` - `manifest.rs` (pinned runtime/model URLs and SHA-256), `downloader.rs` (resumable `.part` downloads, disk-space check, path-safe extraction)
- `src-tauri/src/commands/offline.rs` - Offline catalog, download, cancel, delete, activate, and server stop commands; model activation keeps `byo_cli` when no managed runtime is installed
- `src-tauri/src/llm/mod.rs` - LlmFormatter trait + factory with FallbackFormatter
- `src-tauri/src/storage/db.rs` - SQLite schema migrations (current schema v3) + pre-migration backup
- `src-tauri/src/events.rs` - Event emitters (state_changed, transcription_complete, transcription_error, audio_level, notice, file_transcription_progress, navigate, floating_widget_hide_requested, floating_widget_reveal_requested, theme_changed, offline_download_progress)
- `src-tauri/src/crypto.rs` - AES-256-GCM API key encryption
- `src-tauri/src/data_dir.rs` - Data-directory marker resolution, validation, and copy-on-migrate (offline assets staged before the DB/key commit, with full rollback on failure)
- `src-tauri/src/data_dir_acl.rs` - Windows ACL validation and one-click restriction for custom data directories
- `src-tauri/src/util.rs` - Shared HTTP client, retry/backoff, and atomic file writes
- `src-tauri/src/error.rs` - Unified AppError with typed ErrorCode
- `src-tauri/src/injection/mod.rs` - TextInjector trait (clipboard, keystroke, command)
- `src-tauri/src/active_window.rs` - Win32 foreground process and window detection
- `src-tauri/src/logging.rs` - tracing init (stderr + file rotation)
- `tauri.conf.json` - Tauri config, capabilities, windows (main: 900x600 default / 680x520 min; floating-widget: 180x88)
- `vite.config.ts` - Vite + Tailwind + React plugin config

## Frontend Components
| Module | Files |
|--------|-------|
| `ui/` | Button, IconButton, Input, Keycap, Select, StatusBadge, Switch, Toast, AclRestrictPrompt |
| `common/` | FloatingDock, HomeView, PanelHeader, WpmHalfRing |
| `floating-widget/` | FloatingWidget, Waveform |
| `settings/` | SettingsLayout, SettingsPanel, GeneralTab, AudioTab, STTTab, OfflineModelManager, LLMTab, ModesTab, PerAppTab, ShortcutsTab, AboutTab, HotkeyRecorder |
| `history/` | HistoryPanel |
| `dictionary/` | DictionaryPanel, SnippetsPanel |
| `file-transcription/` | FileTranscriptionPanel, FileQueueItem |
| `onboarding/` | `OnboardingFlow.tsx`, `types.ts`, `shared/` (`StepShell`, `StepProgress`), `steps/` (`WelcomeStep`, `QuickSettingsStep`, `MicrophoneStep`, `SttSetupStep`, `DataDirectoryStep`, `HotkeyStep`, `SmokeTestStep`, `CompleteStep`) |
| root | ErrorBoundary |

## Settings (key-value, JSON-encoded)
| Key | Type | Description |
|-----|------|-------------|
| `floating_widget` | bool | Show floating widget overlay |
| `mic_device` | string | Selected microphone device ID |
| `stt_language` | string | STT language code (e.g. "id", "en") |
| `groq_api_key` | string | Encrypted at rest via AES-256-GCM |
| `llm_engine` | string | "off", "ollama", "groq", "rule_based" |
| `llm_model` | string | Model name for the selected engine |
| `active_mode` | string | "dictation", "message", "email", or custom |
| `sound_cues` | bool | Play start/stop sounds |
| `translation_enabled` | bool | Enable LLM-based translation |
| `translation_target` | string | Target language code for translation |
| `command_mode` | bool | Enable voice command mode |
| `stt_engine` | string | "groq" (default) or "whisper_cpp" |
| `whisper_cpp_binary_path` | string | Path to whisper-cli executable |
| `whisper_cpp_model_path` | string | Path to GGML model file (e.g. ggml-base.bin) |
| `whisper_cpp_threads` | number | Thread count for whisper.cpp (default: 4) |
| `whisper_cpp_mode` | string | "managed_server" (app-managed `whisper-server`) or "byo_cli" (manual `whisper-cli`) |
| `whisper_server_idle_unload_minutes` | number | Idle minutes before the managed server unloads (0 disables) |
| `whisper_server_runtime_id` | string | Active managed runtime ID |
| `whisper_server_model_id` | string | Active managed model ID |
| `whisper_server_binary_path`, `whisper_server_binary_token`, `whisper_server_model_path` | string | Backend-written anchored paths and protected binary token; re-sealed after data-directory migration |
| `telemetry` | bool | Opt-in local usage statistics |
| `per_app_mode` | bool | Enable per-app mode routing |
| `hotkey` | HotkeyConfig | Global hotkey key + modifiers |
| `floating_widget_auto_hide_seconds` | number | Idle seconds before the floating widget auto-hides (0 disables) |
| `floating_widget_pos` | object | Persisted floating widget screen position |
| `onboarding_completed` | bool | First-run onboarding completion flag |
| `onboarding_resume_step` | string | Persisted step ID to resume after data-directory restart during onboarding |
| `language` | string | UI language code ("en" or "id") |
| `theme` | string | Appearance theme ("dark", "light", or "system") |
| `history_retention_days` | number | Days to keep history entries (30, 90, 180, or 0 for forever) |
| `stt_model` | string | Model name for the selected STT engine |
| `auto_start` | bool | Launch VoxiType at sign-in (Windows Run key, macOS LaunchAgent, Linux XDG autostart) |
| `auto_update` | bool | Check for updates automatically |

Data-directory selection is not a key-value setting. The marker file `data_dir.txt` lives in the default app-data directory; it stores JSON `current`/`pending` paths, while plain-path markers remain supported for backward compatibility. On first use, migration copies the active previous directory's DB, `master.key`, logs, and `offline/` (`runtimes/` and `models/`, skipping `downloads/*.part`, preserving Unix executable bits); DB/key copies use SHA-256 verification and atomic rename. Remote, removable, and UNC targets are rejected. A selected directory takes effect after restart.

A custom directory is rejected when its DACL grants write access to any principal other than the current user, SYSTEM, Administrators, or CREATOR OWNER. `FILE_GENERIC_WRITE` carries `READ_CONTROL` and `SYNCHRONIZE`, so read grants such as `BUILTIN\Users:(RX)` are rejected too, by design: the database and wrapped key must not be readable by other local accounts. Every fresh folder on a non-system drive inherits `Authenticated Users:(M)` and `Users:(RX)` from the volume root, so the picker fails there by default. `restrict_data_directory` offers the repair: it resets the DACL, then grants the current user, SYSTEM, and Administrators, recursively. The repair must stay recursive and must give each trustee both an `(OI)(CI)` entry and a bare `F` entry, because `(OI)(CI)` never applies to an existing file and a non-recursive run leaves every existing file with an empty DACL.

## Events (backend → frontend)
| Event | Payload | Description |
|-------|---------|-------------|
| `state_changed` | `{ state: "idle"\|"recording"\|"processing"\|"error" }` | Pipeline state transition |
| `transcription_complete` | `{ id, text, word_count, duration_ms, injected, app_context }` | Successful transcription result; `injected` is false when the text never reached the focused app, `app_context` names that app when known |
| `transcription_error` | `{ message, code }` | Transcription failure |
| `audio_level` | `{ level: f32 }` | Real-time microphone input level (0.0 to 1.0) |
| `floating_widget_hide_requested` | `{ id }` | Overlay requests animated hide before window hide |
| `floating_widget_reveal_requested` | `{ id }` | Overlay requests animated reveal after window show |
| `navigate` | `string` | System tray route navigation request for main window |
| `file_transcription_progress` | `{ stage: "transcribing"\|"formatting", done, total }` | File job progress; `total` is 0 when the file reports no duration |
| `notice` | `{ code, message }` | User-visible notice; `code` identifies the notice and `message` provides fallback text |
| `theme_changed` | `{ theme }` | Synchronized theme preference broadcast to secondary windows |
| `offline_download_progress` | `{ item_id, kind, downloaded_bytes, total_bytes, speed_bps, status, error? }` | Offline runtime or model download progress |

## Architecture Rules
1. **Modules = traits + factories** - SttEngine, LlmFormatter, TextInjector
2. **Pipeline orchestrates** - state_machine.rs controls all flow, modules do not call each other
3. **IPC only** - frontend uses invoke/events, never touches system APIs
4. **Storage isolated** - only `storage/` module accesses SQLite
5. **Module error types** - unified `AppError` in `error.rs` with typed `ErrorCode`
6. **Post-processing pipeline** - dictionary replacements → snippet expansion applied after LLM + translation
7. **Per-app mode routing** - active window detection overrides default mode when `per_app_mode` enabled

## State Machine
```
IDLE -(hotkey press)> RECORDING -(stop)> PROCESSING -(done)> IDLE
  ^                        |                                               |
  |                        '--(cancel)--> IDLE                             |
  '----(start_recording)---<---- ERROR <------------(fail)-----------------'
```
Transitions: Idle→Recording, Recording→Processing, Recording→Idle (cancel), Processing→Idle, Processing→Error, Error→Recording (retry).

Recording ends on PTT release, toggle press, UI stop, or the 300 s capture cap; there is no automatic VAD stop.

## Storage Module (`src-tauri/src/storage/`)
```
mod.rs exports:
  Database, SettingsManager, HistoryRepository, DictionaryRepository,
  SnippetRepository, PerAppModeRepository, StatsRepository
  HistoryFilter, HistoryTotals, TranscriptionEntry, DictFilter, DictionaryEntry,
  Snippet, PerAppMode, DailyStats, EngineKind
  apply_replacements(), expand_snippets()
```

## Conventions
- Rust: snake_case files/fns, PascalCase types/traits
- React: PascalCase components, camelCase hooks (prefix `use`)
- Tauri: camelCase commands, snake_case events
- SQL: snake_case columns, plural tables
- TypeScript strict - no `any`, prefer `unknown`
- Frontend stores: Zustand with `create<T>((set, get) => ({...}))` pattern
- Clean Code: functions ≤ 30 lines, one level of abstraction per function
- Rust: use `Result<T, AppError>` over `unwrap()`/`expect()`, provide context with `.context()` or `.map_err()`
- Rust: prefer `match` or `if let` over panic macros (`unwrap`, `expect`, `panic!`)
- React: extract logic into custom hooks, keep components pure for UI
- TypeScript: avoid `as` casting, use type guards or assertion functions
- Imports: group by (standard library → third-party → internal), separate with blank lines

## Cloud APIs (Free Tier)
| Endpoint | Model | API Key |
|----------|-------|---------|
| `api.groq.com/openai/v1/audio/transcriptions` | whisper-large-v3-turbo | `VX_GROQ_KEY` (encrypted at rest) |
| `api.groq.com/openai/v1/chat/completions` | llama-3.1-8b-instant | `VX_GROQ_KEY` (encrypted at rest) |
| `localhost:11434/api/generate` (Ollama) | qwen2.5:3b | none |

## CI/CD
| Workflow | Trigger | Steps |
|----------|---------|-------|
| CI | Push/PR to `main` | `frontend` job on ubuntu-latest (tsc, build, tests) and `rust` matrix on windows-latest, macos-latest, ubuntu-22.04 (fmt, clippy, test); Linux tests run under `xvfb-run` |
| Build Test | Manual `workflow_dispatch` | Four build jobs (Windows NSIS, macOS aarch64 dmg, macOS x64 dmg, Linux AppImage and deb); uploads artifacts, never touches a release |
| Release | Push tag `v*` | `create-release` creates the draft once, then four build jobs upload installers with `gh release upload`; macOS ad-hoc signed; manual publish required |

Linux CI and release jobs install `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf libxdo-dev libxkbcommon-dev libasound2-dev`. `libxdo-dev` is required by enigo's default `xdo` feature; `libxkbcommon-dev` is explicit so a GTK package split cannot break the build silently.

## Release Procedure

### Versioning and prep
- Bump version in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` in one commit `chore: bump version to X.Y.Z`.
- Fold `## [Unreleased]` CHANGELOG into `## [X.Y.Z] - YYYY-MM-DD` before tagging.
- Run `npm ci` so `package-lock.json` updates; verify CI gates (tsc, build, fmt, clippy, test) green on main.

### Primary path (CI)
1. Create annotated tag: `git tag -a vX.Y.Z -m "VoxiType vX.Y.Z"`
2. Push tag: `git push origin main vX.Y.Z`
3. Tag `v*` triggers Release workflow (`.github/workflows/release.yml`): creates a GitHub Release DRAFT named "VoxiType vX.Y.Z", then four build jobs upload `VoxiType_X.Y.Z_x64-setup.exe`, `VoxiType_X.Y.Z_aarch64.dmg`, `VoxiType_X.Y.Z_x64.dmg`, `VoxiType_X.Y.Z_amd64.AppImage`, and `VoxiType_X.Y.Z_amd64.deb`. macOS builds are ad-hoc signed.
4. Monitor: `gh run list --workflow=Release --limit 3` or `gh run watch <id>`.
5. Publish draft: `gh release edit vX.Y.Z --draft=false`.
6. Verify: `gh release view vX.Y.Z --json isDraft,assets --jq '{draft:.isDraft,assets:[.assets[].name]}'`.

### Fallback path (manual, used when CI Release workflow fails; precedent: v0.4.3)
1. Build locally: `rtk npm run tauri build` (output in `src-tauri/target/release/bundle/nsis/`).
2. Create release: `gh release create vX.Y.Z "src-tauri/target/release/bundle/nsis/VoxiType_X.Y.Z_x64-setup.exe" --title "VoxiType vX.Y.Z" --notes-file <file>` (or `gh release upload vX.Y.Z <file> --clobber` if draft exists).
3. Publish if created as draft: `gh release edit vX.Y.Z --draft=false`.

### Writing the release description
- Source: `git log <previous tag>..HEAD --oneline` plus CHANGELOG section for this version.
- Format follows previous releases: heading `### VoxiType vX.Y.Z`, then subsections `#### New Features`, `#### Bug Fixes`, `#### Improvements` (add `#### Security` only if relevant).
- One bullet per user-facing change; use past tense ("Fixed...", "Added..."); mention source version if fixing regression.
- Professional English, no emoji, prose uses only single ASCII hyphen. Do not add an unsigned-builds or SmartScreen note.
- Save notes in temporary file and use `--notes-file` to avoid shell quoting issues.

### Post-release
- Add `SESSION.md` handoff note.
- Run `graphify update .` only if code changed (docs do not require).

## Git Workflow

### Branch & Commit Rules

| Change Type | Branch | Commit | Push | Merge |
|---|---|---|---|---|
| **Significant** (new features, refactoring, architecture changes) | `<type>/<kebab-case-slug>` | Automatic | User approval required | User approval required |
| **Minor** (documentation, typos, comments) | Direct to `main` | Automatic | User approval required | User approval required |

#### Criteria:
1. **New branch required** for: adding features, refactoring, API changes, modifying business logic, significant UI changes. Branch names use Conventional Commits types (`feat`, `fix`, `refactor`, `docs`, `chore`, `test`, `perf`, `ci`), e.g. `feat/onboarding-smoke-test`.
2. **Direct to `main`** for: documentation fixes, typos, comments, README updates, changelog updates.
3. **When in doubt whether a change is minor, create a branch.**
4. **Commit automatically** whenever meaningful progress exists so the full development journey stays documented.
5. **Push & Merge** always require explicit user approval; task completion and passing all gates do not constitute approval.

### Commit Format
- Conventional Commits with scope in lowercase imperative without trailing period: `feat(stt): ...`, `fix(injection): ...`, `chore(release): ...`.

### Granular Commits
- Commit each logical change as a separate commit while working; never batch an entire feature, its tests, and unrelated edits into one commit.
- Split by type and scope, e.g. `fix(audio): drop partial frame on stop` stays separate from `chore(ci): pin actions to sha`.
- Stage files explicitly per commit; never use `git add -A` or `git add .` when composing commits. A single commit mixing layers (Rust, TypeScript, config) is allowed only when splitting would break compilation; explain that coupling in the commit body.
- The ban applies at commit composition time; `git add -A` remains acceptable for scratch flows such as stashing a WIP snapshot.

### Merge Gates
Before reporting results and requesting merge approval, all checks must pass cleanly on the branch:
- `rtk cargo fmt --check`, `rtk cargo clippy --no-default-features -- -D warnings`, `rtk cargo test --no-default-features` (in `src-tauri/`)
- `rtk npx tsc --noEmit`, `rtk npm run test`, `rtk npm run build`
Never merge to `main` until user explicitly approves.

### Prohibitions
- Never `push --force`, never `reset --hard` on published branches, never delete branches (`branch -D`), never rewrite history.

### Workflow:
1. Agent determines whether changes are *significant* or *minor*
2. If *significant*: create `<type>/<kebab-case-slug>` branch from `main`, work on that branch, commit granularly and automatically
3. If *minor*: commit directly to `main`, commit automatically
4. Run merge gates on the branch, report results, request approval
5. Agent **never** pushes or merges without user approval

## Session Handoff
After completing a phase or significant task:
- Save all changes, commit if applicable
- Log key decisions, blockers, and partial progress in `SESSION.md`
- Report summary: what was built, what is pending, known issues
- Signal: `HANDOFF: [phase] completed - ready for next session`
- Wait for user confirmation before starting the next phase

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

When the user types `/graphify`, use the installed graphify skill or instructions before doing anything else.

Routing table (pick the command by situation):

| Situation | Command |
|---|---|
| Orienting on "where/how does X work" at session start | `graphify query "<question>"` |
| Refactoring or changing an API - find what a symbol impacts | `graphify affected "X" --depth 2` |
| Relationship between two specific modules or components | `graphify path "<A>" "<B>"` |
| Understanding one concept plus its neighbors | `graphify explain "<X>"` |
| Planning architecture work or assessing module coupling | `graphify god-nodes --top 15` |

Rules:
- For codebase questions, run `graphify query "<question>"` first when graphify-out/graph.json exists. These commands return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- Before any cross-module refactor or signature change, run `graphify affected "<symbol>"` first, then grep. Treat its output as the impact set to verify.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost). After refactors that delete code, use `graphify update . --force` so removed symbols drop out of the graph.
- Dirty graphify-out/ files are expected after hooks or incremental updates; dirty graph files are not a reason to skip graphify. Only skip graphify if the task is about stale or incorrect graph output, or the user explicitly says not to use it.

## Documentation Style

- In prose, use ONLY single ASCII hyphens (`-`). Never use em dashes (U+2014), en dashes (U+2013), or double hyphens (`--`) as punctuation or parenthetical separators; replace them with periods, commas, colons, or parentheses. Machine rule: `test/i18n.test.ts` rejects U+2013/U+2014 in catalogs, extended here repo-wide.
- CRITICAL EXCEPTION: the dash rule applies ONLY to prose. In inline code, code blocks, commands, and argv, keep `--` intact. `--` before user paths in `src/git.ts` is a security invariant; CLI flags (`--noEmit`, `--watch`, `--production`, `--cached`) must remain intact. NEVER run a global find-replace for `--`.
- Zero emojis, zero stickers, zero decorative ASCII art, zero badges. Plain Markdown only.
- Professional English, declarative sentences, high density over expressiveness (tables and bullets over paragraphs). No hype, no pleasantries ("we are excited to"), no filler words (very, really, simply, just, obviously).
- Write instructions in imperative mood ("Run X", "Never import Y"), not narrative or optional advice.
- Scope: applies to `AGENTS.md`, `README.md`, `CHANGELOG.md`, `dokumen/**`, code docblocks, commit messages, and PR descriptions.