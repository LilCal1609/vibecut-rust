# VibeCut Studio — Native Rust GPU Video & Kinetic Lyrics Editor

A fast, standalone Windows `.exe` video & kinetic lyrics editor styled like CapCut Desktop, built in **100% Native Rust** with GPU rendering (`eframe` + `egui` + `wgpu` DX12/Vulkan), pure-Rust font rasterization (`fontdue`), WASAPI audio playback (`rodio`), FFmpeg video decoding/export, and live AI co-editing over HTTP/MCP.

## Features
- **GPU Native UI (`wgpu` DX12/Vulkan):** CapCut-inspired dark workspace, 60–120fps timeline & preview canvas.
- **Kinetic Lyrics & 379+ Vietnamese/Japanese Fonts:** Straight baseline alignment, per-word fonts/colors/bold/italic/underline/uppercase/stroke/letter-spacing, neon glow, calligraphy background overlay, CapCut text plates, and In/Out/Loop animations.
- **Multi-Layer Magnetic Timeline:** Drag-to-add rows (`T1/T2`, `V1/V2`, `A1/A2`), edge snapping, magnetic push, split (`Ctrl+B` / `S`), duplicate (`Ctrl+D`), freeze frame, draggable keyframe diamonds, and real 180-bar FFmpeg audio waveforms.
- **Direct Canvas Editing:** Drag lyrics/video directly on the preview player with CapCut cyan alignment guides and coordinate readouts.
- **Native FFmpeg Export:** 720p / 1080p / 4K, 30 / 60 fps, H.264 / HEVC (`libx265`), video FX (flip, reverse, blur, RGB glitch, blend modes, color grading), and audio FX (bass boost, slowed+reverb, denoise, telephone, chipmunk).
- **Live AI Co-Editing (`127.0.0.1:4319`):** Embedded HTTP API + `--mcp` stdio mode (`preview_frame`, `set_animation`, `split_video_clip`, `freeze_frame`, `import_subtitles`, `export_video`, etc.) and ADB Android phone media pull.

## Build (Windows)
Requires Rust (`stable`) and `ffmpeg` / `ffprobe` in `PATH`:
```powershell
cargo build --release
```
Output executable: `target/release/VibeCut.exe`.
