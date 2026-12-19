# scripts

测试与构建辅助脚本。

## fetch-test-roms.sh

下载第三方 nestest 测试 ROM 与 golden log 到 `tests/roms/`，带 SHA-256
校验和多镜像回退；文件不入库（见 `.gitignore`）。

```bash
./scripts/fetch-test-roms.sh            # 缺什么下什么；已有且校验通过则跳过
./scripts/fetch-test-roms.sh --force    # 强制重新下载
./scripts/fetch-test-roms.sh --out-dir /tmp/roms
https_proxy=http://proxy.example.com:8080 ./scripts/fetch-test-roms.sh  # 走代理
```

镜像：qmtpro.com（作者原始站点）、christopherpow/nes-test-roms 镜像、
RustyNES 镜像。`nestest.log` 会先去除 CR（统一为 LF）再校验，因此各镜像
的换行差异不影响结果。
