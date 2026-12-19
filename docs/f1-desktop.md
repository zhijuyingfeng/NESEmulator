# F1：桌面发布（Linux / Windows / macOS）

- 状态：实现完成（Linux 本地产物已构建并冒烟；Windows/macOS 产物由 CI 构建，macOS 需在真机验收）
- 范围：`crates/nes-app` 的图标、打包脚本、文件关联、安装器、macOS 签名/公证与 CI 发布流程
- 相关：[F0 桌面前端](./f0-desktop.md)、[架构决策 0001](./adr/0001-f0-desktop-frontend.md)、[路线图](./roadmap.md)

## 产物

| 平台 | 产物 | 说明 |
|---|---|---|
| Linux | `nes-app_<version>_<amd64\|arm64>.deb` | 含二进制、`.desktop`、MIME 定义、hicolor 图标与 postinst/postrm |
| Linux | `NES-Emulator-<version>-<x86_64\|aarch64>.AppImage` | 单文件可执行；内含 AppRun、`.desktop` 与 256px 图标 |
| Windows | `NES-Emulator-<version>-windows-x64.zip` | 便携版：`nes-app.exe` + 图标 |
| Windows | `NES-Emulator-<version>-windows-x64-setup.exe` | Inno Setup 安装器：开始菜单/桌面快捷方式、`.nes` 文件关联、卸载 |
| macOS | `NES-Emulator-<version>-macos-<arm64\|x86_64>.zip` | `NES Emulator.app`（Info.plist + AppIcon.icns） |
| macOS | `NES-Emulator-<version>-macos-<arm64\|x86_64>.dmg` | 含 `Applications` 链接的磁盘镜像 |

版本号取自 workspace `Cargo.toml` 的 `version`。tag `v*` 推送时 CI 会把上述产物
与 `SHA256SUMS` 一起发布到 GitHub Release。

## 图标

`scripts/gen-icons.py` 用纯 Python（zlib/struct，无第三方库）程序化绘制 NES 手柄
图标，生成：

- `assets/icon/nes-app-{16,32,48,64,128,256,512,1024}.png`（`nes-app.png` 为 256px）
- `assets/icon/nes-app.ico`（16/32/48/64/128/256，PNG 压缩条目）
- `assets/icon/nes-app.icns`（`icp4`/`icp5`/`icp6`/`ic07`/`ic08`/`ic09`/`ic10` PNG 块）
- `assets/icon/nes-app-64.rgba`（64×64 原始 RGBA8，供运行时 `SDL_SetWindowIcon` 内嵌）

运行时：`crates/nes-app/src/main.rs` 在 SDL 初始化前调用 `SDL_SetAppMetadata`
（应用名 `NES Emulator`、版本、标识符 `io.github.zhijuyingfeng.nesemulator`），
创建窗口后设置窗口图标。Windows 可执行文件的图标/版本资源由
`crates/nes-app/build.rs` 通过 `winresource` 在 Windows 主机上嵌入。

## 文件关联与默认路径

- **Linux**：`.desktop` 的 `Exec=nes-app %f`、`MimeType=application/x-nes-rom`，
  `assets/linux/nes-app.xml` 注册 `*.nes`（大小写）到 `application/x-nes-rom`；
  `StartupWMClass=io.github.zhijuyingfeng.nesemulator` 与 SDL3 的 `SDL_GetAppID()`
  （即应用标识符）一致。deb 的 postinst/postrm 会刷新 MIME/desktop/图标缓存。
  AppImage 本身不安装 desktop/MIME 文件，文件关联需要 AppImageLauncher/appimaged
  之类的集成；AppImage 直接运行时仍可用命令行参数与拖放。
- **Windows**：安装器把 `.nes` 关联到 `NESEmulator.nes`（`"%1"` 传入路径），注册
  `Applications\nes-app.exe`、`RegisteredApplications` 与 `Capabilities`
  （可在“打开方式”中选择）；这些注册表项只在勾选 “Associate .nes files” 任务时写入，
  卸载时清理（Inno Setup 的 `ChangesAssociations=yes` 会刷新外壳关联）。卸载不会
  恢复安装前 `.nes` 原有的默认关联。
- **macOS**：`Info.plist` 声明 `CFBundleDocumentTypes` 与
  `UTExportedTypeDeclarations`（UTI `io.github.zhijuyingfeng.nes.rom`，扩展名 `nes`，
  MIME `application/x-nes-rom`）。双击/“打开方式”由 SDL3 的
  `application:openFile:` 转成 `SDL_EVENT_DROP_FILE`，应用通过 egui 的
  `dropped_files` 加载 ROM；命令行路径与拖放同样可用。注意：使用
  `SDL_VIDEODRIVER=dummy` 时 Cocoa 委托不会注册，因此 dummy 驱动的 CI 冒烟无法
  覆盖该路径（真机验证已确认可用）。
- **默认数据目录**（设置 `settings.json` 与 `saves/`）来自
  `SDL_GetPrefPath("NESEmulator", "nes-app")`：
  - Linux：`~/.local/share/NESEmulator/nes-app/`（遵循 `XDG_DATA_HOME`）
  - Windows：`%APPDATA%\NESEmulator\nes-app\`
  - macOS：`~/Library/Application Support/NESEmulator/nes-app/`
  - 任意平台可用 `NES_APP_DATA_DIR` 覆盖（便携安装/测试）。

## 打包脚本

```bash
# Linux：.deb + AppImage（需要 cmake、dpkg-deb；AppImage 需要网络下载 appimagetool 或预置 APPIMAGETOOL）
./scripts/package-linux.sh

# Windows（PowerShell 7；需要 Python 3 做导入检查；Inno Setup 6.3+ 的 ISCC.exe
# 才会生成安装器）
pwsh scripts/package-windows.ps1

# macOS（必须在 macOS 上运行；使用 hdiutil/ditto/codesign/xcrun）
bash scripts/package-macos.sh
```

环境变量：`VERSION`、`OUTDIR`、`SKIP_BUILD=1`、`BIN`（Linux）；
`TARGET`（macOS，默认 `rustc` host）；`SKIP_APPIMAGE=1`、`APPIMAGETOOL`（Linux）。
Windows 脚本支持 `-Version`、`-OutDir`、`-SkipBuild`、`ISCC` 环境变量。

### macOS 签名与公证

`scripts/package-macos.sh` 在以下环境变量设置时执行签名/公证（未设置则构建
未签名产物并在输出中提示）：

- `MACOS_SIGN_IDENTITY`：如 `Developer ID Application: Name (TEAMID)`
- `MACOS_CERTIFICATE`（base64 编码的 `.p12`）与 `MACOS_CERTIFICATE_PASSWORD`：
  导入临时 keychain 供 `codesign` 使用
- `MACOS_NOTARY_APPLE_ID`、`MACOS_NOTARY_TEAM_ID`、`MACOS_NOTARY_PASSWORD`：
  调用 `xcrun notarytool submit --wait`，成功后 `stapler staple` 到 `.app` 和 `.dmg`

流程：签名 `.app`（hardened runtime，`codesign --timestamp`）→ 打 zip → 公证 zip
→ staple `.app` → 重打 zip/dmg（dmg 也用 `--timestamp` 签名）→ 公证并 staple dmg。
公证失败会以非 0 退出。签名证书导入到临时 keychain，退出时恢复原默认 keychain
并删除临时 keychain 与 `.p12`（`umask 077`）。公证密码通过
`--password "$MACOS_NOTARY_PASSWORD"` 传给 `notarytool`（`notarytool` 不支持
altool 的 `@env:` 语法；CI runner 是临时的，Secrets 在日志中会被掩码）。

CI 中这些值来自仓库 Secrets（`MACOS_SIGN_IDENTITY`、`MACOS_CERTIFICATE`、
`MACOS_CERTIFICATE_PASSWORD`、`MACOS_NOTARY_APPLE_ID`、`MACOS_NOTARY_TEAM_ID`、
`MACOS_NOTARY_PASSWORD`）；`pull_request` 事件不会传入这些 Secrets。未配置
`MACOS_SIGN_IDENTITY` 时脚本做 ad-hoc 签名（`codesign --sign -`），产物**未公证**。在 macOS 15+ 上，从
浏览器下载的未公证 app 首次打开需要到 **系统设置 → 隐私与安全性 → 仍要打开**
（Sequoia 起已取消右键“打开”的覆盖方式），或执行
`xattr -dr com.apple.quarantine "NES Emulator.app"`。

## CI 工作流

`.github/workflows/ci.yml`（push / pull_request / workflow_dispatch）：

- `lint`：fmt + clippy（core/headless）。
- `test`：Ubuntu/Windows/macOS 跑 core/headless 测试。
- `targets`：core 的 wasm32 / Android / OHOS 交叉检查。
- `rom-smoke`、`ppu-rom-tests`、`mapper-rom-tests`：外部测试 ROM。
- `desktop-smoke`（三平台矩阵）：clippy/test/release 构建 nes-app；Ubuntu 安装
  CMake/X11/Wayland/音频/手柄开发包；下载 nestest；`SDL_VIDEODRIVER=dummy
  SDL_AUDIODRIVER=dummy NES_APP_DATA_DIR=$(mktemp -d)` 下运行 `--smoke-frames 60`。
- `package-linux`（**ubuntu-22.04**，glibc 2.35）：构建 deb + AppImage
  （`REQUIRE_APPIMAGE=1`，appimagetool 1.9.1 并校验 SHA-256），在 22.04 上分别对
  AppImage 与 deb 解包后的二进制做 smoke，上传 `linux-packages` 产物。
- `package-windows`：安装 Inno Setup（需 6.3+），构建 zip + 安装器
  （`-RequireInstaller`），并用 `scripts/check-pe-imports.py` 检查非系统 DLL 导入
  都已随包携带（`vcruntime140.dll`），上传 `windows-packages`。
- `package-macos`：构建 `.app`/zip/dmg（非 PR 且有 Secrets 时签名/公证），上传
  `macos-packages`。
- `release`（仅 `v*` tag，依赖全部测试与打包 job）：下载三平台产物，生成
  `SHA256SUMS`，创建 GitHub Release。
- 所有 action 固定到完整 commit SHA；`dtolnay/rust-toolchain` 显式传
  `toolchain: stable`。

新建 tag 发布：

```bash
git tag v0.1.0 && git push origin v0.1.0
```

## 验收清单

自动化已验证：

- Linux（Pi 4，arm64）：`scripts/package-linux.sh` 生成 deb + AppImage；解包 deb 与
  运行 AppImage 的 `--smoke-frames` 均通过；`dpkg-deb -I/-c` 检查元数据与内容。
- CI：三平台 `desktop-smoke` 与三平台打包任务通过；`package-linux` 在 ubuntu-22.04
  上构建并冒烟（保证 glibc 2.35 下限）。
- macOS：复审者在真实 macOS 15.8.3（arm64）上验证了 CI 产物——ad-hoc 签名校验
  通过、dmg 可挂载、应用可启动并运行 smoke、Finder 打开 `.nes` 触发
  `SDL_EVENT_DROP_FILE` 并加载 ROM；未签名/未公证路径的 Gatekeeper 行为仍需
  按下面的手动清单确认。
- tag `v*` 的 release 流程已实际验证（v0.1.0/v0.1.1）：Release 页面包含
  `nes-app_<version>_amd64.deb`、`NES-Emulator-<version>-x86_64.AppImage`、
  Windows zip/安装器、macOS zip/dmg 与 `SHA256SUMS`。

需要真机手动验收（尤其 macOS）：

1. 下载/构建产物，在干净用户目录安装：Linux `sudo apt install ./nes-app_*.deb`
   或直接运行 AppImage；Windows 运行 setup；macOS 打开 dmg 拖入 Applications。
2. 启动应用，确认图标（Dock/任务栏/应用菜单）正确显示。
3. 打开 ROM：命令行参数、拖放、文件关联双击/“打开方式”。
4. 完整玩一局（键盘 + 手柄；左摇杆应能移动 D-pad；同时连接两个手柄时
   Player 1/2 分别驱动两个 NES 端口，双人游戏可验证），存档/读档，重启后设置保留。
   macOS 上若手柄未出现在 Controls 页，请在 系统设置 → 隐私与安全性 → 输入监控
   中允许应用后点击 Refresh。
5. 检查数据目录（见上）下生成 `settings.json` 与 `saves/`。
6. macOS 额外：`codesign --verify --deep --strict "NES Emulator.app"`、
   `spctl -a -vv "NES Emulator.app"`、`xcrun stapler validate *.dmg`（签名/公证构建）；
   未公证构建确认可通过 系统设置 → 隐私与安全性 → 仍要打开（或 `xattr -dr
   com.apple.quarantine`）启动；确认 `~/Library/Application Support/NESEmulator/nes-app/`。

## 已知限制

- macOS CI 只构建 arm64（`macos-latest`）；同一主机交叉编译 x86_64 未验证，Intel
  Mac 需在 x86_64 主机上运行 `TARGET=x86_64-apple-darwin bash scripts/package-macos.sh`；
  暂无 universal 包。
- Windows 安装器未签名（SmartScreen 会提示）；只提供 x64 构建，要求 Windows 10+
  （`MinVersion=10.0`）；安装器需要 Inno Setup 6.3+，打包脚本需要 Python 3
  （`scripts/check-pe-imports.py` 的导入检查；其系统 DLL 白名单为手工维护，未来
  SDL3 新增系统 DLL 导入时需要更新）。应用使用动态 MSVC CRT，
  `vcruntime140.dll` 随 zip/安装器放在 exe 同目录（UCRT 在 Windows 10+ 内置）。
  Release 构建使用 GUI 子系统（不弹出控制台窗口）；`--help`/`--version` 的输出在
  stdout 被重定向时可用，交互式控制台中不可见。
- Linux deb 的 `Depends` 只有 `libc6`，版本下限由脚本从二进制的最高
  `GLIBC_*` 符号自动计算（CI 在 Ubuntu 22.04 上构建，因此为 `libc6 (>= 2.35)`；
  本地在新发行版上构建会自动声明更高的下限）。SDL3 静态链接，X11/Wayland/GL/
  音频/手柄库在运行时按需 dlopen，其余运行库与 `shared-mime-info`、
  `desktop-file-utils` 列在 `Recommends`。CI 产物在 Ubuntu 22.04 上冒烟，因此
  Ubuntu 22.04+ / Debian 12+（glibc 2.35+）可用；更老的发行版需自行构建。
- 不包含自动更新、崩溃报告、代码签名（Linux/Windows）与公证（未配置 Secrets 时）。
- macOS 使用 SDL3 创建的原生应用菜单（含 Quit/`Cmd+Q`）；应用内 UI 由 egui 绘制。
- 只关联 `.nes` 扩展名，不支持压缩包与 `.zip` 导入。
