# 上游基线对照记录（BASELINE-DIFF）

- **基线锚点**：`brandonw3612/Cirrus@d2d525a`（`chore(app): bump version to 1.0.0-rc`）
- **对照范围**：本 fork 相对上游基线的全部变更，以及 `shaklow/Cirrus` 的 `NuGet.Config` 差异。
- **原则**：上游 C# / .NET NativeAOT（WinUI 3）与 SwiftUI（macOS）源码保持原路径只读，作为协议与业务语义对照；CI 不构建上游工程。运行时交付物仅 `cirrus-rust/`。

## 1. 上游只读基线（保持原样不动）

以下路径与 `d2d525a` 完全一致，未做任何修改：

| 路径 | 说明 |
| --- | --- |
| `src/**` | 上游 WinUI 3 C# / .NET 与 Darwin SwiftUI 源码；其中 `src/shared/Cirrus.Network` 与上一轮基线 **0 文件差异**，已核实无需重复全量协议核对 |
| `assets/**` | 上游图标 / 应用图标等资源 |
| `Cirrus.Windows.slnx`、`Cirrus.Darwin.slnx` | 上游解决方案文件 |
| `LICENSE`、`CONTRIBUTING.md`、`README-ZH.md` | 上游许可与文档 |
| `.github/ISSUE_TEMPLATE/**`、`.github/workflows/release.yml` | 上游 issue 模板与发布工作流（CI 不触发） |

## 2. 有意修改（相对 `d2d525a`）

| 路径 | 变更 | 理由 |
| --- | --- | --- |
| `nuget.config` | 删除 `<package pattern="CommunityToolkit.Labs.*" />` 在 `nuget.org` 源下的重复映射，与 `shaklow/Cirrus` 的 `NuGet.Config` 对齐 | 补齐主理人指定的 `shaklow/Cirrus` 配置差异；不影响 `cirrus-rust/` |
| `README.md` | 顶部增补「`cirrus-rust/` 为纯 Rust + gpui-kit 1.1 运行时交付物、根目录源码为只读基线」声明，保留上游原文 | PRD Q2 / 架构 §2.2 |

## 3. 新增文件

| 路径 | 说明 |
| --- | --- |
| `cirrus-rust/**` | 上一轮 core-ui 版 `cirrus-rust/` 移植并改造为 4-crate workspace + gpui-kit 1.1 UI；详见 `cirrus-rust/README.md` |
| `.github/workflows/cirrus-rust.yml` | 纯 Rust CI：`fmt --check` / `clippy` 阻断、纯业务 crate 单测、`cargo build -p cirrus-ui --release` 单 exe artifact |
| `docs/BASELINE-DIFF.md` | 本文件 |

## 4. `Cirrus.Network` 与 `cirrus-rust/crates/cirrus-net` 的对应关系

- `brandonw3612/Cirrus@d2d525a` 的 `src/shared/Cirrus.Network` 与上一轮基线 **0 文件差异**，因此 `cirrus-rust/crates/cirrus-net` 直接按已核实版本移植，未重新推导 WEAPI / EAPI 加解密细节。
- 接口核对结论：Q6 / R7 已闭合，无新增 API / 页面需补入 P0 范围；P0 锁定既有 23 个 Command 语义。

## 5. 烧除项（core-ui 彻底清理）

相对上一轮 `cirrus-rust/`：

- 删除 `crates/core-ui-sys/**`、`crates/core-ui/**`、`crates/cirrus-app/ui/**`（含 `cirrus.uix` 与 `.lang` 旧位置）、`crates/cirrus-app/src/{app,ui,assets,main}.rs`。
- 删除 CMake 构建、`core-ui.lib` / `core-ui.dll`、`CORE_UI_LIB_DIR`、`vendor/core-ui` 相关引用。
- 新增 `crates/cirrus-ui`（仅二进制 crate，无 `src/lib.rs`），`[[bin]] name = "cirrus_gpui_kit"`，产物 `target/release/cirrus_gpui_kit.exe`。

## 6. 本地歌曲扫描与播放（增量 PRD-LOCAL，无上游对照）

原始需求「增加支持对本地歌曲的扫描和播放」为全新增量功能：上游 `brandonw3612/Cirrus@d2d525a` 是纯网易云客户端，无本地歌曲能力，因此本增量**无上游对照**，需求边界由 `docs/PRD-LOCAL.md` 定义、设计由 `docs/ARCHITECTURE-LOCAL.md` 定义。

- 新增 `cirrus-rust/crates/cirrus-app/src/local_library.rs`（扫描 / 去重 / 文件名解析 / FNV-1a 摘要 / 缓存，纯业务零 UI 依赖）与 `cirrus-rust/crates/cirrus-ui/src/views/local.rs`（本地音乐页 + 设置分区，`v_virtual_list`）。
- 修改 `command.rs`（23 → 29 变体：`ScanLocal` / `PlayLocal` / `PlayAllLocal` / `EnqueueLocal` / `AddLocalDir` / `RemoveLocalDir`）、`state.rs`（`QueueKind` / `ScanPhase` / 本地队列字段与展示适配函数）、`core.rs`（6 命令处理、`bootstrap_local_library`、`advance` 按 `queue_kind` 分流、`ToggleLike` / `SetQuality` 本地来源 guard）、`paths.rs`（`local_library_file`）、`cirrus-player`（`probe_duration_ms` symphonia 探针 + backend `Seek` 分支 `total > 0` guard + 显式 `symphonia` 直接依赖声明，零新包入 lock）、侧栏 8→9 项、`pages.rs` / `root.rs` / `player_bar.rs` 路由与降级、语言包 77 → 91 键（`nav.local` + `local.*` 14 键，中英一一对应）。
