# F2：Web（wasm32-unknown-unknown + wasm-bindgen）

- 状态：实现完成（Chromium/Firefox 冒烟通过；WebKit 由 CI 用 Playwright 验证，
  Safari 真机建议在 macOS 上确认）
- 方案：按 [ADR 0002](./adr/0002-web-frontend.md) 采用退化方案（核心不变 +
  `wasm-bindgen` 导出 + JS/DOM 薄壳），未使用 Emscripten/SDL3。
- 在线版本：<https://zhijuyingfeng.github.io/NESEmulator/>（main 分支自动部署）
- 范围：`crates/nes-web`、`web/`、`scripts/build-web.sh`、`scripts/serve-web.sh`、
  CI `web`/`pages` job

## 功能

- 打开 ROM：`<input type=file>`、拖放到画面、最近 ROM 自动恢复（IndexedDB）。
- 画面：Canvas 2D，256×240 原始分辨率最近邻放大，全屏按钮。
- 输入：键盘（方向键/WASD = D-pad，Z = A，X = B，Enter = Start，Tab/右 Shift =
  Select）、Gamepad API（标准映射：A/Cross、B/Circle、Back/Share、Start/Options、
  D-pad、左摇杆 50% 死区）、触屏虚拟按键（触屏设备默认显示，可开关）。
- 音频：`AudioWorklet`（单声道 f32，音量在发往 worklet 前缩放）；首次点击/触摸/
  按键解锁 AudioContext；Worklet 内 ring buffer 约 0.5 秒，欠载输出静音。
- 存档：6 个存档槽，按 ROM FNV-1a 哈希 + 槽号存 IndexedDB；保存/读档结果与桌面
  一致的 core v4 状态；刷新页面后最近 ROM、音量、区域、触屏设置和存档仍在。
- 区域：NTSC/PAL/Dendy 切换即用同一 ROM 重建模拟器（`localStorage` 持久化）。
- 状态：FPS、ms/frame、mapper/PRG/CHR、battery、音频状态。
- 无网络上传：ROM 与存档仅保存在本机浏览器；页面为纯静态文件。

## 架构

```text
web/index.html + app.js + style.css + audio-worklet.js
        │  (DOM/Canvas/WebAudio/IndexedDB/input/loop)
        ▼
crates/nes-web (wasm-bindgen, WebEmulator)
        │
        ▼
crates/nes-core (unchanged, core v0.1)
```

`WebEmulator` 暴露：`new(rom, region, sampleRate)`、`run_frame`、`frame_ptr`/
`frame_len`、`set_buttons(bits)`、`drain_audio()`、`save_state()`、`load_state(bytes)`、
`reset()`、`rom_hash()`、`region()`、`frames_per_second()`、`mapper()`、
`prg_rom_size()`、`chr_rom_size()`、`battery()`、`cpu_cycles()`。
帧缓冲通过 `frame_ptr()` 指向 wasm 内存，JS 每帧用 `Uint8ClampedArray` 视图复制到
`ImageData`；不经过逐像素的 JSON 序列化。

## 构建与本地运行

前置：Rust `wasm32-unknown-unknown` target、`wasm-bindgen` CLI 0.2.130（与
`crates/nes-web/Cargo.toml` 中的 crate 版本一致）、可选 `wasm-opt`（binaryen 134）。

```bash
rustup target add wasm32-unknown-unknown
# 预编译 wasm-bindgen（也可 cargo install wasm-bindgen-cli --version 0.2.130）
curl -L -o /tmp/wb.tar.gz \
  https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-aarch64-unknown-linux-gnu.tar.gz
# （macOS 用 aarch64/x86_64-apple-darwin 包；解压后把 wasm-bindgen 放进 PATH）

./scripts/build-web.sh      # 输出 dist/web（index.html、app.js、pkg/、icon.png）
./scripts/serve-web.sh      # http://localhost:8080/
```

`OUT=dist/web`、`SKIP_WASM_OPT=1` 可覆盖输出目录/跳过优化。首次构建 `nes-web` 较慢；
之后增量很快。`dist/web` 是纯静态目录，可直接放到任何静态服务器（注意
`Content-Type: application/wasm` 由服务器正确设置；GitHub Pages 已满足）。

## 浏览器测试

`web/test/smoke.mjs` 使用 Playwright 驱动真实浏览器：

```bash
cd web/test
npm ci
npx playwright install chromium firefox webkit   # Linux 需 --with-deps
cd ../..
./scripts/fetch-test-roms.sh
python3 -m http.server 8099 --directory dist/web &
cd web/test
NES_WEB_URL=http://127.0.0.1:8099/ NES_ROM=$PWD/../../tests/roms/nestest.nes \
  node smoke.mjs chromium,firefox,webkit
```

覆盖：通过文件输入加载 nestest、渲染出非黑帧、moon信息、暂停/恢复、存档→继续
30 帧→读档→再 30 帧的帧哈希一致、触屏按键位、键盘位、Gamepad API 映射、音频
解锁、NTSC/PAL 帧率切换、刷新页面后最近 ROM/区域/存档槽恢复、无 console/page
错误。CI 的 `web` job 运行同一脚本（Chromium/Firefox/WebKit）。

本机（Pi 4，arm64，无 GPU/音频设备）实测：Chromium 核心帧耗时约 9.9 ms/帧，
Firefox 约 11.7 ms/帧（nestest，headless；均为 release+wasm-opt），约 100 fps 的
核心预算，60 fps 有余量；桌面级 x86/Apple Silicon 会更快。帧渲染/音频/存档逻辑
与浏览器相关，真机 Safari 建议按下面的清单确认。

## 目录与部署

- `crates/nes-web`：Rust 导出层（无 DOM/JS 逻辑）。
- `web/`：静态页面与 JS 壳（`app.js` 含 canvas/audio/input/IndexedDB/loop）。
- `scripts/build-web.sh` / `scripts/serve-web.sh`。
- GitHub Pages：仓库 Settings → Pages 已配置为 “GitHub Actions”；`pages` job 在
  main 分支 push 时下载 `web-app` 产物并部署到
  <https://zhijuyingfeng.github.io/NESEmulator/>。PR 只构建+冒烟，不部署。

## 已知限制（F2）

- 未使用 Emscripten/SDL3/egui；Web UI 与桌面 UI 不共享代码（核心与存档格式共享）。
- Web 暂不提供键位重绑定、手柄映射自定义、键位/手柄设置持久化；键盘映射固定为
  桌面默认布局。
- 没有 Service Worker 离线缓存/安装到主屏（页面本身可被浏览器缓存，但离线索要
  网络可用；后续可加）。
- 存档槽/最近 ROM 存在浏览器 IndexedDB；清除站点数据会清除它们。
- 音频仅在用户手势后启动；Safari 对 AudioWorklet 的版本要求为 14.1+。无音频设备
  或自动播放策略会保持 `suspended`（页面会显示 “click to enable”）。
- 帧缓冲复制方式为 Canvas 2D `putImageData`，未使用 WebGL；CRT/扫描线滤镜未实现。
- `--smoke` 等桌面 CLI 不适用于 Web；Web 只有页面 UI 与 `window.__nes` 测试钩子。
