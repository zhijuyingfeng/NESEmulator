# ADR 0002：Web 前端（wasm32-unknown-unknown + wasm-bindgen + JS 薄壳）

- 日期：2026-12-19
- 状态：已采纳（F2）
- 相关：[F2 Web 前端](../f2-web.md)、[技术选型](../tech-selection.md)

## 背景

`docs/roadmap.md` 的 F2 首选方案是 `wasm32-unknown-emscripten` + SDL3 的
Emscripten 端口，复用桌面的 `nes-app`（SDL3 窗口/输入/音频 + egui UI），并明确
允许在集成成本高时退化为 `wasm32-unknown-unknown` + `wasm-bindgen` + web-sys
薄壳（核心不变），同时写 ADR 记录结论。

实现前评估了 Emscripten 路线：

1. **工具链成本**：需要安装 Emscripten SDK（数 GB，独立于 Rust 工具链），并为
   `wasm32-unknown-emscripten` 重新编译 SDL3；`sdl3-sys` 的 `build-from-source`
   文档说明 Web 构建依赖已激活的 emsdk，但其 CMake 配置在 Rust 构建脚本中没有
   显式的 Emscripten 工具链表传递，需要额外的构建集成。
2. **主循环**：`nes-app` 当前是阻塞式 `while` 循环 + `std::thread::sleep` 节奏；
   Emscripten 上必须改为 `emscripten_set_main_loop` 或 SDL3 的
   `SDL_MAIN_USE_CALLBACKS`（`SDL_AppInit`/`SDL_AppIterate`/`SDL_AppEvent`/
   `SDL_AppQuit`），需要重构应用入口并维护两套循环。
3. **egui 集成**：桌面 UI 走 `egui-sdl3` 的 glow 后端；`egui_glow` 的 Web 支持基于
   `web-sys`/`wasm-bindgen`（`wasm32-unknown-unknown`），与
   `wasm32-unknown-emscripten` 的 JS 绑定模型不同。在 Emscripten 上让
   glow/egui-sdl3 正常链接与渲染需要额外适配或换 UI 方案。
4. **体积/迭代速度**：Emscripten 输出包含 SDL3 的 C 运行时与 JS 胶水，构建慢、
   体积大；而核心已经可以在 `wasm32-unknown-unknown` 上编译（CI 早已检查）。

## 决策

采用退化方案：**核心复用（F2 仅新增 `Emulator::set_audio_sample_rate` 加性 API），新增 `crates/nes-web`（`wasm-bindgen` 导出）+
`web/` 下的 JavaScript/DOM 薄壳**，不引入 SDL3、egui 或 Emscripten：

- `crates/nes-web` 是 `cdylib + rlib`，只依赖 `nes-core` 与 `wasm-bindgen`；
  暴露 `WebEmulator`：构造/加载 ROM、`run_frame`、帧缓冲指针、按钮位掩码、
  `drain_audio`、`save_state`/`load_state`、`reset`、区域/采样率/ROM 信息。
- `web/` 是纯静态前端（`index.html`、`style.css`、`app.js`、`audio-worklet.js`），
  只用标准 DOM/Canvas/WebAudio/IndexedDB API，没有引入 web-sys（路线图允许的
  “薄壳”在实现上是普通 JS，比 web-sys 绑定更少依赖、也便于直接调试）：
  - Canvas 2D `putImageData` 渲染 256×240 帧（CSS `image-rendering: pixelated`）；
  - `requestAnimationFrame` + 按区域帧率的累加器（每 UI 帧最多 4 帧）；
  - `<input type=file>` + 拖放加载 ROM；
  - 键盘（方向键/WASD、Z/X、Enter、Tab/RightShift）、Gamepad API（标准映射 +
    左摇杆）、触屏虚拟按键；
  - WebAudio `AudioWorklet` 播放核心的单声道 f32 采样，首次用户手势解锁；
  - IndexedDB 持久化最近 ROM 与 6 个存档槽（按 ROM FNV-1a 哈希 + 槽号），
    `localStorage` 保存音量/区域/触屏开关；
  - 按钮/状态面板与 `window.__nes` 测试钩子。
- 构建：`scripts/build-web.sh` → `wasm32-unknown-unknown` release + `wasm-bindgen
  --target web` +（可选）`wasm-opt -O3`；`scripts/serve-web.sh` 本地服务。
- CI：新增 `web` job（安装 wasm-bindgen 0.2.130、binaryen 134、Node 22、Playwright
  Chromium/Firefox/WebKit），构建并用真实浏览器跑冒烟测试；`pages` job 在 main 上
  部署 `dist/web` 到 GitHub Pages。

## 理由

- 保持 `nes-core` 平台无关；Web 与桌面共用同一核心与存档格式 v4。F2 只给核心新增
  了一个加性 API `Emulator::set_audio_sample_rate`（Web 读档/音频就绪时对齐
  AudioContext 采样率），不改变既有行为、序列化格式或既有调用方。
- 依赖少、构建快（wasm 约 121 KB 未压缩 + 约 23 KB 的 `app.js` + 13 KB 的
  wasm-bindgen 胶水），可直接用 GitHub Pages 托管，也便于将来套上 Service Worker
  做离线。
- 标准浏览器 API（Canvas/AudioWorklet/IndexedDB/Gamepad）即可满足“可玩、60fps、
  存档”的 F2 退出标准，且 Chromium/Firefox/WebKit 都有成熟支持。

## 代价与后续

- Web 端不使用 egui，UI 与桌面不共享代码（仅共享核心与存档格式）；这符合
  “平台层可不同、核心复用”的原则，但两套 UI 需要分别维护。
- 键盘映射固定（与桌面默认一致），Web 暂不提供键位重绑定与设置页面里的手柄映射。
- 浏览器兼容性依赖 Canvas 2D + AudioWorklet + IndexedDB + Gamepad API，以及 wasm
  的 reference-types/bulk-memory 与 CSS `aspect-ratio`：因此是 **Safari/iOS 15+、
  Chrome 96+、Firefox 79+**（AudioWorklet 的 Safari 14.1 下限不是瓶颈）。首次交互
  前 AudioContext 保持挂起。
- 不使用 Emscripten 也意味着不产出 `.html`/`.js` 单文件或原生 SDL3 窗口；如果后续
  需要 WebGL 滤镜/Shader，可在 `web/` 增加 WebGL 渲染路径，或重新评估
  `wasm32-unknown-emscripten` + SDL3（届时 ADR 更新）。
