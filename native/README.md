# SoundCloud Native — Phase 1

Standalone, experimental Rust desktop client. Windows x64 is the first release target; Linux and macOS are build targets from day one. The existing Tauri application remains untouched.

## Scope

- No WebView, JavaScript, Node.js, SoundCloud account, API key, private crates, remote backend or telemetry at runtime.
- Local audio files only in this milestone: MP3, AAC/M4A/MP4 (audio), FLAC, OGG Vorbis and WAV. Actual codec support and seeking depend on the decoder and file.
- Native file picker, deduplicated paginated queue, playback, pause/resume, stop, previous/next, volume, seek when duration is known, automatic progression.
- No SoundCloud online catalog or account integration yet. Without authorized API access there is no guaranteed way to offer native SoundCloud streaming. No scraping of credentials, access-control bypass, DRM circumvention or unofficial proprietary endpoints are planned.
- The design permits adding permitted media providers later; they must not be hard-wired to the core.
- No persistence, DSP migration, system tray, device hotplug recovery or installer yet. This is an initial prototype, not a production replacement.

## Build on Windows

Install Rust via rustup and Visual Studio Build Tools with the Desktop development with C++ workload (MSVC and Windows SDK).

From PowerShell:

    git clone -b rust-native https://github.com/v-zenin/SoundCloud-Desktop.git
    cd SoundCloud-Desktop/native
    cargo +stable run --release -p soundcloud-native

Executable: target/release/soundcloud-native.exe

No WebView2 runtime or Node.js is required. Cargo requires network access on a first build to resolve/download open-source dependencies.

## Linux / macOS

Linux: install the distribution C/C++ toolchain, pkg-config, ALSA development headers and the desktop libraries for Iced/winit and rfd (Wayland/X11 and desktop portal). macOS: install Xcode Command Line Tools.

    cd native
    cargo +stable run --release -p soundcloud-native

Native GUI, file picker and output device must be tested on each OS. Build success is not evidence of successful playback.

## Architecture

    player-core  -> pure queue/domain logic; no GUI, OS audio or network
    native-audio -> bounded command channel, audio worker and snapshots; Rodio/CPAL
    desktop      -> Iced GUI, file chooser and presentation-only state

The audio device opens lazily and is released on stop/end; no GUI polling while idle/paused. File decoding and seek commands run outside the GUI thread. The 50-item page bounds view construction; this is not yet full list virtualization.

The playback baseline uses the same Rodio release as the old client. It does NOT yet port the old DSP chain: EQ, effects, pitch, normalization, crossfade, Opus and device-recovery logic will be extracted in later steps, with tests.

## Checks

    cargo +stable test --workspace
    cargo +stable check --workspace --all-targets
    cargo +stable build --release -p soundcloud-native

Manual Windows smoke test:
1. Launch with no device attached; file chooser must still open and errors be visible.
2. Add several supported files and an unsupported file; check duplicates and pagination.
3. Play a file, pause/resume, seek, adjust volume, switch tracks, stop.
4. Let a track end; check next track and final queue end.
5. Repeat with damaged files, long files, Unicode paths and another audio output.
6. Confirm no remote network calls by the app and no WebView processes.
7. Record cold start, idle CPU/RAM and playback CPU/RAM before optimizing.

## Next milestones

1. Verify Windows release and manual audio smoke tests; commit a generated Cargo.lock and enforce locked CI builds.
2. Extract reusable legacy audio modules, replace Tauri adapters, retain regression tests; migrate EQ, normalization, pitch and crossfade one at a time.
3. Persistent local library/queue/settings, metadata/artwork, incremental scan and bounded cache.
4. Native design system, waveform, virtualized library, media keys, tray, accessibility and localization.
5. Add optional authorized sources only when their access and usage rights are known. No server or OAuth required for local mode.
6. Linux and macOS smoke tests and packaging; installer/signing decisions for our own distribution.
