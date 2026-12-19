# tests

单元/集成测试与测试 ROM 运行器。

`tests/roms/` 用于存放本地下载的第三方测试 ROM（不提交到仓库）：
`nestest.nes` 与 `nestest.log` 已在 `.gitignore` 中。用
`./scripts/fetch-test-roms.sh` 下载并校验（SHA-256 + 镜像回退）。

`tests/roms/ppu/` 存放 CI 使用的 NROM PPU 测试 ROM 集合，同样不入库；
用 `./scripts/fetch-ppu-test-roms.sh` 下载，用
`./scripts/run-ppu-test-roms.sh` 运行。

`tests/roms/mapper/` 存放 MMC1/CNROM/MMC3 mapper 测试 ROM 子集；
用 `./scripts/fetch-mapper-test-roms.sh` 下载，用
`./scripts/run-mapper-test-roms.sh` 运行。
