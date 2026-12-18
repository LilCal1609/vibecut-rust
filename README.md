# VibeCut Studio — Native Rust GPU Video & Kinetic Lyrics Editor

[![Tải VibeCut.exe (Windows x64)](https://img.shields.io/badge/Download-VibeCut.exe%20(Windows%20x64)-00c7ce?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/LilCal1609/vibecut-rust/releases/latest/download/VibeCut.exe)
[![Latest Release](https://img.shields.io/github/v/release/LilCal1609/vibecut-rust?style=for-the-badge&color=1e1e24)](https://github.com/LilCal1609/vibecut-rust/releases/latest)

> **Tải nhanh:** Bấm nút **Download VibeCut.exe** ở trên để tải trực tiếp file chạy mới nhất (không cần cài đặt). Trong app có sẵn **Menu → Cập nhật bản mới (tự đè)** để tự tải & cập nhật đè lên file cũ không cần xóa tay.

A fast, standalone Windows `.exe` video & kinetic lyrics editor styled like CapCut Desktop, built in **100% Native Rust** with GPU rendering (`eframe` + `egui` + `wgpu` DX12/Vulkan), pure-Rust font rasterization (`fontdue`), WASAPI audio playback (`rodio`), FFmpeg video decoding/export, and live AI co-editing over HTTP/MCP.

## Features
- **GPU Native UI (`wgpu` DX12/Vulkan):** CapCut-inspired dark workspace, 60–120fps timeline & preview canvas.
- **Kinetic Lyrics & 379+ Vietnamese/Japanese Fonts:** Straight baseline alignment, per-word fonts/colors/bold/italic/underline/uppercase/stroke/letter-spacing, neon glow, calligraphy background overlay, CapCut text plates, and In/Out/Loop animations.
- **Multi-Layer Magnetic Timeline:** Drag-to-add rows (`T1/T2`, `V1/V2`, `A1/A2`), edge snapping, magnetic push, split (`Ctrl+B` / `S`), duplicate (`Ctrl+D`), freeze frame, draggable keyframe diamonds, and real 180-bar FFmpeg audio waveforms.
- **Direct Canvas Editing:** Drag lyrics/video directly on the preview player with CapCut cyan alignment guides and coordinate readouts.
- **Custom FFmpeg Export Sliders:** Quick presets (`720p / 1080p / 2K / 4K`, `24 / 30 / 60 fps`, `10 / 20 / 50 / 100 Mbps`) plus free-drag sliders (`480p–2160p`, `15–120 fps`, `2–150 Mbps`), `H.264 / HEVC`, video FX & audio FX.
- **One-Click Self-Update:** `Menu → Cập nhật bản mới (tự đè)` downloads the latest `VibeCut.exe` from GitHub Releases and replaces the running executable in place.
- **Live AI Co-Editing (`127.0.0.1:4319`):** Embedded HTTP API + `--mcp` stdio mode and ADB Android phone media pull.

## Build (Windows)
Requires Rust (`stable`) and `ffmpeg` / `ffprobe` in `PATH`:
```powershell
cargo build --release
```
Output executable: `target/release/VibeCut.exe`.
