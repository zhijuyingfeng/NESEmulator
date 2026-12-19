# 架构

> 占位文档，将在 C0 阶段补全。

范围与依赖方向见 [技术选型](./tech-selection.md) 和 [演进路线图](./roadmap.md)：

```text
nes-core（纯 Rust，无平台依赖）
   ├── nes-headless（无头验证工具，C0 起）
   └── nes-app（SDL3 + egui 前端，F0 起）
          └── platforms/{web,android,ios,harmonyos}
```
