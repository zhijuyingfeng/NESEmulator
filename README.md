# NESEmulator

跨平台 NES 模拟器（Rust 核心，计划使用 SDL3 + egui 前端）。当前处于 **C0**：
工程地基、iNES/NES 2.0 解析、NROM 映射、总线和无头验证工具已完成，
CPU/PPU/APU 尚未实现。

## 构建与测试

```bash
cargo test --workspace
cargo run -p nes-headless -- --rom tests/roms/nestest.nes --frames 1
```

## 测试 ROM

第三方测试 ROM 不提交到仓库，用脚本下载并校验：

```bash
./scripts/fetch-test-roms.sh
```

## 文档

- [技术选型](docs/tech-selection.md)
- [演进路线图](docs/roadmap.md)
- [架构](docs/architecture.md)
