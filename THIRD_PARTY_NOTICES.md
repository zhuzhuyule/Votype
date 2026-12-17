# Third-Party Notices & Attributions

Votype v2 is an independent clean-room rewrite licensed under the **MIT License**.
It links and builds upon permissive open-source software and acknowledges design inspirations from the broader local-first voice typing ecosystem.

## 1. Direct Open-Source Dependencies

| Component | License | Project / Purpose |
| :--- | :--- | :--- |
| **Tauri 2** | MIT / Apache-2.0 | Cross-platform desktop shell (`https://github.com/tauri-apps/tauri`) |
| **llama.cpp** | MIT | Local Metal/CPU LLM inference engine (`https://github.com/ggml-org/llama.cpp`) |
| **llama-cpp-rs** | MIT / Apache-2.0 | Rust FFI bindings for `llama.cpp` (`https://github.com/henjicc/llama-cpp-rs`, forked from `utilityai/llama-cpp-rs`) |
| **transcribe-cpp** | MIT | Local C++/Rust speech-to-text inference bindings for SenseVoice / Qwen3-ASR / Fun-ASR / Whisper (`https://crates.io/crates/transcribe-cpp`) |
| **React** | MIT | Desktop workbench UI framework (`https://github.com/facebook/react`) |
| **Tailwind CSS** | MIT | Utility-first CSS styling (`https://github.com/tailwindlabs/tailwindcss`) |
| **Lucide** | ISC | Interface icon set (`https://github.com/lucide-icons/lucide`) |
| **rusqlite / SQLite** | MIT / Public Domain | Embedded single-connection WAL storage (`https://github.com/rusqlite/rusqlite`) |
| **cpal / symphonia / rubato** | Apache-2.0 / MPL-2.0 / MIT | Cross-platform audio capture, decoding, and resampling |
| **axum / reqwest / tokio** | MIT / Apache-2.0 | Async runtime, downloader, and OpenAI-compatible local API |

Each third-party crate and npm package retains its original copyright and license terms as distributed in `Cargo.lock` and `apps/desktop/package.json`.

## 2. Optional User-Downloaded Model Weights

Votype does **not** bundle any neural network model weights in this repository or in application releases.
Users may optionally download third-party open-weight models directly from Hugging Face, ModelScope, or custom endpoints (including SenseVoice, Qwen3-ASR, Fun-ASR-Nano, Whisper, and `SayIt-Polish-v2.2`).
All model weights remain governed solely by their respective upstream model licenses (e.g. Apache-2.0, MIT, or Qwen License).

## 3. Ecosystem & Design Acknowledgements

- **Votype v1 / Handy & `transcribe-rs` (MIT)**: We thank CJ Pais and the Handy / `transcribe-rs` community (`https://github.com/cjpais/transcribe-rs`), whose MIT-licensed work inspired the early evolution of Votype v1.
- **SayIt / 说吧！ (GPL-3.0)**: We thank the SayIt project (`https://github.com/henjicc/say-it`) for inspiring ideas around native lightweight floating feedback, local prefix KV pre-warming, and dual-reference speculative polishing workflows. **Votype v2 does not copy or include any GPL-3.0 source code from SayIt**; all runtime code in this repository (core pipeline, native `objc2` overlay renderer, isolated Rust sidecars, speculative draft proposer, and Tauri React workbench) was written independently from scratch.
