# tests

单元/集成测试与测试 ROM 运行器。

`tests/roms/` 用于存放本地下载的第三方测试 ROM（不提交到仓库）：
`nestest.nes` 与 `nestest.log` 已在 `.gitignore` 中。用
`./scripts/fetch-test-roms.sh` 下载并校验（SHA-256 + 镜像回退）。
