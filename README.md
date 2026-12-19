# NESEmulator

跨平台 NES 模拟器（Rust 核心，计划使用 SDL3 + egui 前端）。当前处于 **C5**，
core v0.1 API 已冻结：iNES/NES 2.0、NROM/UxROM/CNROM/MMC1/MMC3、2A03 CPU、
2C02 PPU、APU 2A03、区域调度（NTSC/PAL/Dendy 数据接口）、完整版本化存档/读档与
帧循环已完成；前端尚未实现。

## 构建与测试

```bash
cargo test --workspace
cargo run -p nes-headless -- --nestest --rom tests/roms/nestest.nes
cargo run -p nes-headless -- --rom tests/roms/nestest.nes --frames 1 --out /tmp/frames
cargo run -p nes-headless -- --rom tests/roms/nestest.nes --frames 60 --wav /tmp/audio.wav
```

## 测试 ROM

第三方测试 ROM 不提交到仓库，用脚本下载并校验：

```bash
./scripts/fetch-test-roms.sh
./scripts/fetch-ppu-test-roms.sh
./scripts/fetch-mapper-test-roms.sh
```

## 文档

- [技术选型](docs/tech-selection.md)
- [演进路线图](docs/roadmap.md)
- [架构](docs/architecture.md)
- [PPU 测试记录](docs/ppu-tests.md)
- [APU 测试记录](docs/apu-tests.md)
- [Mapper 测试记录](docs/mapper-tests.md)
- [Core v0.1 验收记录](docs/core-v0.1.md)
