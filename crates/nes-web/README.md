# nes-web

Web 前端（F2）的 WebAssembly 导出层。只负责把 `nes-core` 暴露给浏览器：

- `WebEmulator::new(rom, region, sample_rate)`、`run_frame`、`frame_ptr`/`frame_len`、
  `set_buttons`、`drain_audio`、`save_state`/`load_state`、`reset`、ROM 信息等。
- 不含 DOM/Canvas/音频/输入/持久化逻辑；这些在仓库根目录的 `web/` JS 薄壳里。

构建（需 `wasm-bindgen` CLI 0.2.130 与 `wasm32-unknown-unknown` target）：

```bash
./scripts/build-web.sh
./scripts/serve-web.sh
```

方案与放弃 Emscripten 的原因见 [ADR 0002](../../docs/adr/0002-web-frontend.md)，
功能/测试/限制见 [docs/f2-web.md](../../docs/f2-web.md)。
