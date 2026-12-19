# F2：Web（wasm32-unknown-unknown + wasm-bindgen）

- 状态：实现完成（Chromium/Firefox 自动化与线上验证通过；WebKit 由 CI 用
  Playwright 验证）。Safari 真机与持续 60 fps 的最终验收仍需人工确认。
- 方案：按 [ADR 0002](./adr/0002-web-frontend.md) 采用退化方案（核心复用，仅新增
  加性的采样率切换 API + `wasm-bindgen` 导出 + JS/DOM 薄壳），未使用 Emscripten/SDL3。
- 在线版本：<https://zhijuyingfeng.github.io/NESEmulator/>（main 分支自动部署）
- 范围：`crates/nes-web`、`web/`、`scripts/build-web.sh`、`scripts/serve-web.sh`、
  CI `web`/`pages` job

## 功能

- 打开 ROM：`<input type=file>`、拖放到画面、最近 ROM 自动恢复（IndexedDB）。
- 画面：Canvas 2D，256×240 原始分辨率最近邻放大，全屏按钮。
- 输入：键盘（方向键/WASD = D-pad，Z = A，X = B，Enter = Start，右 Shift = Select；
  不拦截 Tab，键盘用户仍可用 Tab 在控件间切换焦点）、Gamepad API（标准映射：
  A/Cross、B/Circle、Back/Share、Start/Options、D-pad、左摇杆 50% 死区；前两个已
  连接的手柄分别驱动端口 0/1，键盘/触屏属于玩家 1，玩家分配在连接期间保持稳定，
  一个手柄断开不会把另一个手柄换到玩家 1，重新连接后回到原端口）、触屏
  虚拟按键（触屏设备默认显示，可开关）。打开 ROM、点击按钮/滑条/下拉框后焦点会
  释放回页面，游戏按键立即可用。
- 音频：`AudioWorklet`（单声道 f32，音量在发往 worklet 前缩放）；首次点击/触摸/
  按键解锁 AudioContext（初始化失败会在下一次手势重试）；Worklet 内 ring buffer
  约 0.5 秒，欠载输出静音；换 ROM/重置/读档时清空队列并丢弃核心缓冲。读档时若
  状态记录的采样率与当前 AudioContext 不同，会让核心改用当前 AudioContext 的
  采样率（保持音高与速度），不重置机器状态。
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
crates/nes-core (reused; adds Emulator::set_audio_sample_rate)
```

`WebEmulator` 暴露：`new(rom, region, sampleRate)`、`run_frame`、`frame_ptr`/
`frame_len`、`set_buttons(port, bits)`、`drain_audio()`、`save_state()`、`load_state(bytes)`、
`reset()`、`rom_hash()`、`region()`、`frames_per_second()`、`sample_rate()`/
`set_sample_rate()`、`mapper()`、`prg_rom_size()`、`chr_rom_size()`、`battery()`、
`cpu_cycles()`、`buffered_audio_samples()`。
帧缓冲通过 `frame_ptr()` 指向 wasm 内存，JS 每帧用 `Uint8ClampedArray` 视图复制到
`ImageData`；不经过逐像素的 JSON 序列化。

## 构建与本地运行

前置：Rust `wasm32-unknown-unknown` target、`wasm-bindgen` CLI 0.2.130（与
`crates/nes-web/Cargo.toml` 中固定为 `=0.2.130` 的 crate 版本一致；脚本会校验 CLI
版本）、`python3`（脚本用它解析路径，`serve-web.sh` 也用它起服务）、可选
`wasm-opt`（binaryen 134）。

```bash
rustup target add wasm32-unknown-unknown
# 预编译 wasm-bindgen（也可 cargo install wasm-bindgen-cli --version 0.2.130）
curl -L -o /tmp/wb.tar.gz \
  https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-aarch64-unknown-linux-gnu.tar.gz
# （macOS 用 aarch64/x86_64-apple-darwin 包；解压后把 wasm-bindgen 放进 PATH）

./scripts/build-web.sh      # 输出 dist/web（index.html、app.js、pkg/、icon.png）
./scripts/serve-web.sh      # http://localhost:8080/
```

`OUT=dist/web`（相对路径相对仓库根解析；脚本拒绝删除仓库根、家目录及其祖先目录）、
`SKIP_WASM_OPT=1` 可跳过优化。`cargo build --locked` 保证可复现。首次构建 `nes-web`
较慢；之后增量很快。`dist/web` 是纯静态目录，可直接放到任何静态服务器（注意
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

覆盖：通过真实 “Open ROM” 控件的文件选择加载 nestest、打开后焦点释放且键盘/手柄
输入生效、渲染出非黑帧、mapper 信息、暂停/恢复、Tab 不被当作游戏键且能移动焦点、
用界面存档按钮保存后 `step(30)` 与读档后再 `step(30)` 的帧哈希一致、界面读档按钮、
触屏按键位、双 Gamepad 端口映射与断开/重连后的玩家稳定性、音频解锁与采样产生、320/360/430 px 竖屏下触屏控件
不被裁切、全屏时触屏控件仍在、NTSC/PAL 帧率切换、刷新后最近 ROM/区域/存档槽恢复、
跨采样率读档（状态为 48 kHz、AudioContext 为 44.1 kHz 时核心改用 44.1 kHz）、无
console/page 错误。CI 的 `web` job 运行同一脚本（Chromium/Firefox/WebKit），且不再
用 `--autoplay-policy` 绕过音频解锁。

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
- 浏览器下限实际由 wasm 特性决定：产物使用 reference types / bulk memory 等
  （`wasm-opt` 特性报告：reference-types、bulk-memory、nontrapping-float-to-int、
  multivalue、sign-ext），且 CSS 使用 `aspect-ratio`，因此需要 **Safari/iOS 15+、
  Chrome 96+、Firefox 79+**（AudioWorklet 的 14.1 只是更松的下限）。
- 音频仅在用户手势后启动；无音频设备或自动播放策略会保持 `suspended`（页面会
  显示 “click to enable”）。worklet 的 ring buffer 约 0.5 秒，超出部分丢弃；核心
  自身的音频缓冲最多保留 2 秒（换 ROM/重置/读档时清空）。
- 帧缓冲复制方式为 Canvas 2D `putImageData`，未使用 WebGL；CRT/扫描线滤镜未实现。
- 全屏使用 `.stage`（含触屏控件）；iOS Safari 不支持元素全屏，此时按钮无效。
- 键位固定，Tab 保留给焦点导航（Select 在 Web 为右 Shift，与桌面默认的 Tab 不同）。
- 浏览器 Gamepad API 依赖操作系统/浏览器把设备暴露为标准 Gamepad；Switch 2 手柄
  （专有 BLE 协议）目前无法在 macOS/浏览器中直接使用。
- `--smoke` 等桌面 CLI 不适用于 Web；Web 只有页面 UI 与 `window.__nes` 测试钩子。
