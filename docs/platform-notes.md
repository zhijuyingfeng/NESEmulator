# 平台预检记录

记录 Android / Web / HarmonyOS / iOS / macOS / Windows 交叉编译验证时所用的
工具链版本与踩坑。见 [roadmap.md](./roadmap.md) 的“平台预检”一节。

## F2 Web 工具链（2026-12-19）

- Rust: `wasm32-unknown-unknown` target（rustc 1.100.1）。
- wasm-bindgen CLI 0.2.130（与 `crates/nes-web` 的 `wasm-bindgen` crate 版本一致，
  预编译包 `wasm-bindgen-0.2.130-<host>.tar.gz`）。
- binaryen 134 的 `wasm-opt`（`-O3 --enable-bulk-memory
  --enable-nontrapping-float-to-int`），把 wasm 从约 153 KB 降到约 121 KB。
- Playwright 1.66.1 + Chromium 1260 / Firefox 1589 / WebKit 2413（Node 22.14）。
- 本机（Pi 4，arm64，无 GPU/音频设备）测试：
  - Chromium 加 `--autoplay-policy=no-user-gesture-required` 时 AudioContext 可运行；
    headless Firefox 没有音频后端，即使有用户手势 AudioContext 也保持 `suspended`
    （不是页面逻辑问题）；headless WebKit (WPE) 需要 EGL/DRM，在无 GPU 的无头
    Pi 上无法创建 EGL display，Safari/WebKit 以 CI 的 `--with-deps` 环境或 macOS
    真机为准（CI 的 web job 已用 Playwright WebKit 跑通）。
  - wasm 特性（`wasm-opt --print-features`）：reference-types、bulk-memory、
    nontrapping-float-to-int、multivalue、sign-ext；因此浏览器下限为
    Safari/iOS 15+、Chrome 96+、Firefox 79+（不是 AudioWorklet 的 14.1）。
  - `web/test/node_modules` 是本地开发用的符号链接，不纳入版本库（`.gitignore`
    使用不带斜杠的 `node_modules` 以同时匹配目录和符号链接）。
  - 核心帧耗时（nestest，release + wasm-opt，headless）：Chromium 约 9.9 ms/帧，
    Firefox 约 11.7 ms/帧，约 100 fps 预算，60 fps 有余量。
- Emscripten 路线未采用（原因见 ADR 0002）：需要 emsdk 与 Emscripten 主循环重构，
  且 `egui-sdl3`/glow 的 Web 支持面向 `wasm32-unknown-unknown`。
