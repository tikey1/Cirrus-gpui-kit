# Cirrus（Rust + gpui-kit 1.1）

网易云音乐第三方桌面客户端的**纯 Rust 重写版**，UI 由 [gpui-kit 1.1](https://gpui-kit.com/) 实现，Windows x64 单 exe 交付。

- 上游应用：<https://github.com/brandonw3612/Cirrus>（C# / .NET NativeAOT，Windows 用 WinUI 3，macOS 用 SwiftUI）
- 本 fork：<https://github.com/tikey1/Cirrus-gpui-kit>（从上游 fork 后改名为 `Cirrus-gpui-kit`，保留上游基线对照）
- 新 UI 框架：<https://github.com/longbridge/gpui-kit>（`gpui-kit = "1.1"`）
- 业务层：Rust 重写（原 `Cirrus.Network` / `Cirrus.Models` / `Cirrus.Playback` / WinUI ViewModel 全部替换）

> 上游 C# / SwiftUI 源码保留在仓库根目录原位置作为只读基线，CI **不构建**；详见 [`../docs/BASELINE-DIFF.md`](../docs/BASELINE-DIFF.md)。上一轮 core-ui 版已彻底移除（无 `core-ui-sys`、`core-ui`、`.uix`、`core-ui.dll`、CMake）。

---

## 一、原始需求（逐条保留）

1. 把 <https://github.com/brandonw3612/Cirrus> 的 UI 框架改成纯 Rust 桌面框架，并用 Rust 编写。
   - **本轮落地**：按最新决策改用 `gpui-kit 1.1`（替代上一轮的 core-ui C ABI + `.uix`），4-crate workspace，单 exe 无外部 UI 资源目录。
2. 先进行代码编写，后续再补齐工具链。
   - 本轮只交代码，本地不做工具链/系统级安装尝试；类型与 API 签名由本地源码核对，编译/链接/测试由 GitHub Actions CI 承担。
3. 代码完成后以压缩包形式输出到本地电脑里。
4. 输出一份 README，包括引用的源代码及链接、原始需求、架构与线程模型、构建运行、功能对照表、后续安排与风险提示。
   - 即本文件各节。

---

## 二、引用的源代码与资料

### 1. 被移植的应用：brandonw3612/Cirrus @ `d2d525a`

仓库：<https://github.com/brandonw3612/Cirrus>
基线锚点：`d2d525a`（`chore(app): bump version to 1.0.0-rc`）

| 上游文件 | 用途 | 对应本仓库 |
| --- | --- | --- |
| `src/windows/Cirrus/Views/**` | 页面结构、列表密度、卡片尺寸、间距 | `crates/cirrus-ui/src/views/pages.rs`、`common.rs` |
| `src/windows/Cirrus/MainWindow.xaml` | `NavigationView` 导航项、折叠宽度 | `crates/cirrus-ui/src/views/sidebar.rs`（232 / 64 两档，物理 px） |
| `src/windows/Cirrus/Controls/PlayerBar*` | 悬浮圆角播放条 | `crates/cirrus-ui/src/views/player_bar.rs` |
| `src/windows/Cirrus/ViewModels/**` | 状态字段、加载时机、命令语义 | `crates/cirrus-app/src/state.rs`、`core.rs` |
| `src/shared/Cirrus.Network/EncryptionHandlers/WeapiHandler.cs` | WEAPI：固定 inner key `0CoJUm6Qyw8W8jud`、IV `0102030405060708`、base62 随机密钥、反转后 RSA、hex 小写 | `crates/cirrus-net/src/crypto.rs::weapi_encrypt` |
| `src/shared/Cirrus.Network/EncryptionHandlers/EapiHandler.cs` | EAPI：key `e82ckenh8dichen8`、分隔符 `-36cd479b6b5-`、摘要 `nobody{url}use{json}md5forencrypt`、AES-ECB | `crypto.rs::eapi_encrypt` / `eapi_decrypt_if_needed` |
| `src/shared/Cirrus.Network/EncryptionHandlers/Constants.cs` | 匿名 token `MUSIC_A`、固定密钥与分隔符 | `crypto.rs` 常量、`session.rs::ANONYMOUS_TOKEN` |
| `src/shared/Cirrus.Network/Utilities/Rsa.cs` | 裸 RSA（无填充、128 字节大端、指数 65537） | `crypto.rs::rsa_encrypt_raw`（`num-bigint`） |
| `src/shared/Cirrus.Network/Primitives/**`、`Api/**` | 三个域名、header、eapi 参数、各接口路径与取数位置 | `crates/cirrus-net/src/{api,session,model}.rs` |
| `src/shared/Cirrus.Models/**` | 模型字段与 JSON 映射 | `crates/cirrus-net/src/model.rs` |
| `Cirrus.Playback` | 播放队列、播放模式、自动续播 | `crates/cirrus-player/src/lib.rs` + `cirrus-app/src/core.rs` |

**已核实**：`d2d525a` 的 `src/shared/Cirrus.Network` 与上一轮基线 **0 文件差异**，因此 `cirrus-net` 直接移植，无需重复全量协议核对。

### 2. 目标 UI 框架：gpui-kit 1.1.0

官方文档与本地参考：<https://gpui-kit.com/>，组件速查 `https://gpui-kit.com/component/<name>.md`。

| 资料 | 用途 | 对应本仓库 |
| --- | --- | --- |
| `SKILL.md`、`references/coding-guides.md`、`references/usage.md` | `application().with_assets(...).run` + `init(cx)` 必须最先、`Never invent an API`、单 crate 依赖、主题与 rem 规范 | `src/main.rs`、`src/theme.rs` |
| `references/gpui/{async,entity,action,context}.md` | `cx.spawn` / `AsyncApp::update` / `WeakEntity::update` / `cx.subscribe_in` / `cx.observe_in` / `cx.listener` | `src/bridge.rs`、`src/root.rs` |
| `examples/ai_recipes/src/{bootstrap,main,settings}.rs` | 窗口初始化与主题切换真实用法 | `src/main.rs`、`src/theme.rs` |
| `ThemeConfigColors` / `.theme-schema.json` | 1.1 主题配置键名（`primary.background`、`sidebar.background` 等）与 `ThemeColor` 语义角色 | `themes/fluent-*.json`、`src/theme.rs` |
| `gpui_kit_assets` 图标目录 | 完整 Lucide 图标枚举与 `AllAssets` | `src/main.rs` 与各视图 |

### 3. 第三方 Rust 依赖

| crate | 用途 | 链接 |
| --- | --- | --- |
| `gpui-kit = "1.1"` | GPUI 桌面 UI 框架与组件库 | <https://crates.io/crates/gpui-kit> |
| `gpui = "=0.3.0"` | gpui-macros 样式宏展开为 `::gpui::...`，二进制 crate 需直接依赖 | <https://crates.io/crates/gpui> |
| `async-channel = "2"` | 前台 `CoreMessage` / `UiMessage` 双通道 | <https://crates.io/crates/async-channel> |
| `ureq = "2"` | 同步 HTTP（协议 + 封面下载） | <https://crates.io/crates/ureq> |
| `aes` / `cbc` / `ecb` / `md-5` / `base64` / `num-bigint` / `rand` | WEAPI / EAPI 加解密 | <https://github.com/RustCrypto/block-ciphers> |
| `rodio`（symphonia-aac / symphonia-isomp4） | 音频解码播放，支持 mp3 / flac / m4a | <https://crates.io/crates/rodio> |
| `qrcode = "0.14"` + `image = "0.25"` | 登录链接生成 232×232 PNG 二维码 | <https://crates.io/crates/qrcode> |
| `serde` / `serde_json` | 配置持久化与主题配置解析 | <https://crates.io/crates/serde_json> |

### 4. 接口协议参考

WEAPI / EAPI 加密与接口细节以上游 `Cirrus.Network` 为唯一权威（不引第三方 SDK，不引闭源组件）。本项目只做客户端互操作，不含任何网易云音乐资源；音乐版权归网易云音乐及权利人所有。

---

## 三、架构与线程模型

### 3.1 Workspace 结构（4 个 crate）

```text
cirrus-rust/
├── Cargo.toml                     # 4 members + gpui-kit 1.1 / async-channel 2
├── build.ps1                      # cargo build -p cirrus-ui --release + 铺 out\release\cirrus_gpui_kit.exe
├── .gitignore
├── crates/
│   ├── cirrus-net/                # 协议层：加解密、会话、模型、接口、LRC（直接移植）
│   ├── cirrus-player/             # 播放引擎（rodio + symphonia + 静音后端）
│   ├── cirrus-app/                # 纯 lib：State / 23 Command / Core 状态机 / 双通道桥
│   │   └── src/{lib,state,command,bridge,core,paths}.rs
│   └── cirrus-ui/                 # 仅二进制 crate（无 src/lib.rs），[[bin]] cirrus_gpui_kit
│       ├── src/{main,root,theme,i18n,assets,bridge}.rs
│       ├── src/views/{mod,common,sidebar,pages,player_bar,drawer,login_modal}.rs
│       ├── themes/{fluent-light,fluent-dark}.json
│       └── lang/{zh-CN,en-US}.lang
```

`cirrus-app` 零 UI 依赖：禁 `core_ui` / `gpui_kit` / `&mut App` / `serde_json::Value` 视图 JSON 拼接。`AssetCache` 归 `cirrus-ui` 独占，负责封面下载与二维码 PNG 注入。

### 3.2 通道型桥与三条线程硬规则

```text
GPUI 前台 (UI 线程)                 工作线程                       音频线程
├─ Entity<CoreHost>(Core)  <------ ├─ CoreTx::post(Apply/Tick)   ├─ PlayerStatus 原子量
├─ Entity<AppState>(snapshot) <----├─ UiBridge::try_send          └─ PlayerEvent -> CoreTx
├─ CoreMessagePump (独占 Receiver)  ├─ AssetCache 封面/QR PNG
├─ UiMessagePump   (独占 Receiver)  └─ ureq / qrcode 后台线程
└─ 4 Hz ticker (读 PlayerStatus 原子量)
```

- `CoreHost` 与 `AppState` 是两个独立 `Entity`，避免同一 Entity 重入借用 panic。
- `UiBridge { tx: Sender<UiMessage> }` 实现 `UiPort::send`，**仅 `try_send`**，不持 `&mut App` 或 `Entity`；`UiMessagePump` 由 `cx.spawn` 独占 `Receiver<UiMessage>`，在 `AsyncApp` 中 `app_state.update(cx, |s, cx| { s.apply(msg); cx.notify(); })`。
- `CoreMailbox::channel() -> (CoreTx, Receiver<CoreMessage>)`；`Core` / `Core::spawn` 只持 `CoreTx`，`Receiver` 由前台 `CoreMessagePump` 独占 `await`。

三条硬规则（等价保持）：

1. `Core` 只在 GPUI 前台任务变更（`cx.listener` 或 `CoreMessagePump`），无 `Arc<Mutex<Core>>` 全局锁。
2. 工作线程绝不持 `Core` 锁等网络：只取 `Arc<Api>` + 纯数据，完成后 `CoreTx::post(CoreMessage::Apply)` 回投前台。
3. 独立 4 Hz ticker 读 `PlayerStatus` 原子量后 `CoreTx::post(CoreMessage::Tick)`；按钮点击引起的状态变化由 `Command::handle` 立即推送，不等 tick。

### 3.3 Command 口径

`cirrus-app/src/command.rs` 定义 23 个 `Command` 变体，其中 **22 个有 UI 入口**（含队列抽屉行点击派发 `Command::PlayId` 补齐基线缺失入口）；`Command::Scrobble` 为 no-op / P1-4 预留，不计入首轮「可触发」口径。所有交互经 `cx.listener` 同步派发，替代旧 `ui_page_watch("command")` JSON + 递增 `seq` 协议。

---

## 四、构建与运行

### 前置

- Windows 10/11 x64，稳定版 Rust 工具链（`dtolnay/rust-toolchain@stable`，`x86_64-pc-windows-msvc`）
- Visual Studio Build Tools「C++ 生成工具」与 Windows SDK（提供 `link.exe` 和系统库）
- 运行需要 MSVC 运行库（Windows 10/11 x64 通常已内置）

### 构建

```powershell
.\build.ps1
# 或
cargo build -p cirrus-ui --release
# 或
cargo build --bin cirrus_gpui_kit --release
```

产物：`target/release/cirrus_gpui_kit.exe`（单 exe，无外部 `ui/`、无 `core-ui.dll`，图标与语言包均 `include_str!` 内嵌）；`build.ps1` 同时铺一份到 `out\release\cirrus_gpui_kit.exe`。

`build.ps1` 另支持 `-Debug`（开发构建，输出到 `out\debug`）与 `-Run`（构建后启动 exe）。运行期找不到音频设备时 rodio 后端会自动降级为静音，不阻塞「加载 → 计时 → 自动下一首」流程。

### 本地校验与 CI 分层

本机若已安装 MSVC / Windows SDK，可用 `cargo check --workspace --all-targets` 做本地类型/导入/签名自检；若缺 `link.exe` 与系统导入库，构建脚本链接阶段会中断，此时 `cargo fmt --all --check` 与 `cargo metadata` 仍可在本地验证，完整 `cargo clippy` / `cargo test` / `cargo build --release` 与 artifact 一律以 GitHub Actions 为准：

| CI 步骤 | 命令 | 说明 |
| --- | --- | --- |
| 格式（阻断） | `cargo fmt --all --check` | 无 `continue-on-error` |
| 静态检查（阻断） | `cargo clippy --workspace --all-targets -- -D warnings` | 无 `continue-on-error` |
| 单测 | `cargo test -p cirrus-net -p cirrus-player -p cirrus-app` | 纯业务 crate |
| 构建 | `cargo build -p cirrus-ui --release` | 上传 artifact `cirrus-gpui-kit-windows-x64`（仅 `target/release/cirrus_gpui_kit.exe`） |

### 本地数据

`%LOCALAPPDATA%\Cirrus\`：`session.json`（cookie）、`settings.json`、`cirrus.log`（P0 stderr）、`Cache\audio\<trackId>-<level>.<ext>`、`Cache\local_library.json`（本地歌曲扫描缓存，Q-L4）。不再依赖外部 `ui/` 目录。

---

## 五、功能对照表（WinUI 3 / core-ui → gpui-kit 1.1）

| 上游（WinUI 3 / XAML） | 上一轮（core-ui / `.uix`） | 本实现（gpui-kit 1.1） |
| --- | --- | --- |
| `App.xaml` 资源字典、`ThemeResource` | `.uix` CSS 变量 + `ui_init_with_theme` | `themes/fluent-{light,dark}.json` + `Theme::update` + `cx.theme()` 语义角色（无 raw hex） |
| `MainWindow.xaml` `NavigationView`（76 / 364） | `.rail` 232 / 64 | `views/sidebar.rs` 232 / 64 两档（物理 px 例外） |
| `Frame` + `Page` 导航 | 单页 + `v-if="page === 'xxx'"` | `views/pages.rs` 9 页按 `state.data.page` 切换 + `nav_stack` 返回 |
| `PlayerBar` 悬浮圆角卡片 | `.playbar` | `views/player_bar.rs`（`Slider` 进度/音量 + 传输 + 音质/循环/收藏/抽屉） |
| `x:Bind` / `INotifyPropertyChanged` | `ui_page_set_*` 扁平值 | `UiMessage::StateSnapshot(Arc<AppState>)` + `UiMessage::Progress` 4 Hz 补丁 |
| `ObservableCollection<T>` + `ItemsRepeater` | `ui_page_set_json` + `v-for` | `Vec<Track>` 等强类型快照 + `div().id(ElementId::named_usize(...))` |
| `ICommand` 绑定 | 模板 `command` JSON + `seq` | 23 变体 `Command` + `cx.listener` 直派 |
| `MediaPlayer`（WMF） | rodio 下载缓存播放 | rodio + symphonia（不变） |
| `DispatcherQueue.TryEnqueue` | `Window::invoke` 同步 marshal | 双 `async_channel` + `cx.spawn` 前台泵 |
| `x:Uid` + `.resw` | `.uix` `{{ $t() }}` + `.lang` | `include_str!("../lang/*.lang")` + `I18n::get` |
| —（上游无本地歌曲功能） | — | **本地歌曲扫描与播放**（增量，无上游对照）：`cirrus-app/src/local_library.rs` 手写递归扫描（mp3/flac/m4a/aac/wav/ogg、隐藏/系统目录排除、20000 上限熔断）、FNV-1a「目录清单 + 文件 mtime」摘要缓存、单破折号文件名解析、`Player::probe_duration_ms` symphonia 容器时长探针、侧栏第 9 项「本地音乐」（`views/local.rs` + `v_virtual_list`）、设置页「本地音乐」分区、`QueueKind::{Online, Local}` 清队换源（Q-L5） |
| `BitmapImage` + `HttpClient` 拉封面 | `ui_asset_register_blob` | `AssetCache` 后台 `ureq` 下载 → `UiMessage::CoverReady` → `img(ImageSource)` |
| 二维码 SVG | `qrcode` svg + 资产表 | `qrcode` PNG + `image` 编码 → `UiMessage::QrPng` → `img(ImageSource)` |
| 窗口 `ExtendsContentIntoTitleBar` | `<window frameless="true">` + `<TitleBar/>` | 自绘 `RootView::title_bar` + `.min_w(900.) .min_h(600.)` |

页面取舍：上游 11 个 XAML 视图合并为 9 页 `foryou / search / browse / chart / library / cloud / history / detail / settings`（`browse` 与 `chart` 为两页，`playlist / album / artist / user` 共用 `detail`）。

---

## 六、已实现的功能

**账号**：扫码登录（`/api/login/qrcode/unikey` + `client/login` 轮询，PNG 二维码）、登录态恢复、退出登录、登录后 `like/get` 收藏集合。

**浏览**：为你推荐（推荐歌单 + 最新音乐）、发现、排行榜、音乐库、云盘、最近播放、5 tab 搜索（单曲 / 歌单 / 专辑 / 歌手 / 用户）、统一详情页（歌单 / 专辑 / 歌手 / 用户）。

**播放**：播放队列、上一首/下一首、顺序 / 列表循环 / 单曲循环 / 随机、播放/暂停、进度拖拽、音量、7 档音质、LRC 原文+翻译歌词与抽屉高亮、队列抽屉行点击 `Command::PlayId` 点播。

**本地歌曲**（增量 PRD-LOCAL）：默认目录 `%USERPROFILE%\Music` 自动扫描、设置页增删音乐目录并重扫、本地音乐页按标题/歌手/时长浏览（`v_virtual_list` 虚拟列表）、单曲播放 / 全部播放 / 行尾「入队」、后台线程扫描不阻塞 UI、启动时按 FNV-1a 摘要恢复缓存（无 watcher，Q-L1）、时长探针失败回退 `--:--` 并禁用拖拽、本地来源置灰收藏/音质（UI + Core 双保险）、扫描上限 20000 熔断提示。

**界面**：Fluent 2 深浅色主题（强调色 `#5B7CFA`，仅定义在 `themes/fluent-*.json`）、侧栏 232/64 折叠、悬浮播放条、Toast、中英文语言包（91 键一一对应，含本地音乐 14 键）。

**刻意未做 / 差异**：

1. 播放内核用 rodio 先缓存再播（seek 精确、离线可重播，首播多一次下载）；已开启 `symphonia-aac` / `symphonia-isomp4`。
2. 逐字歌词（yrc）未实现，仅 LRC 原文 + 翻译。
3. 私人电台 / 云盘上传 / 歌单编辑 / 评论未实现。
4. 媒体键（`VK_MEDIA_*`）P1-4 走 Win32 `WM_HOTKEY` + `CoreTx::post` 兜底；`Command::media_key` 已预留映射。
5. 单窗口、无多实例保护；P0/P1 仅 Windows x86-64。

---

## 七、后续安排

1. **P0 集成自验**：成员互查闸门全部关闭 → 一次性推送 `tikey1/Cirrus-gpui-kit` → 触发 GitHub Actions，按真实报错收敛 `cirrus-ui` 的 API 细节并确认 artifact `cirrus-gpui-kit-windows-x64`。
2. **P1 功能补齐**：媒体键 `WM_HOTKEY` 兜底、Scrobble（Last.fm / 网易云）、日志落盘、单实例保护、系统 Accent 动态跟随。
3. **P1 本地歌曲增强**：`lofty` ID3/FLAC 元数据（标题/歌手/专辑/精确时长）、专辑/歌手分组视图、本地列表过滤搜索、内嵌封面、本地 `.lrc` 歌词、本地与在线混合队列（`QueueItem` 枚举升级）。
4. **P2 体验与平台**：逐字歌词（yrc）、私人电台 / 云盘上传 / 歌单编辑 / 评论、播放统计 / 本地歌单 / M3U 导入、macOS / Linux 跨平台验证。
5. **工程化**：单测覆盖率提升、UI 截图/布局回归、主题 token 随 gpui-kit 版本同步。

---

## 八、风险提示：R1–R8（gpui-kit 1.1 API 未知项与 CI 收敛策略）

| # | 风险 | 已核实 / 未知边界 | 收敛策略 |
| --- | --- | --- | --- |
| R1 | 1.1 vs 0.7 API 差异 | 已核实 `application().with_assets(AllAssets).run`、`init(cx)`、`open_window`、`cx.theme()`、`Theme::update`、`cx.observe_in` / `cx.subscribe_in` / `cx.listener` 及各组件真实签名（以本地 1.1.0 crate 源码对照） | 严禁按 0.7 记忆发明 API；CI 首轮真实报错集中在 `cirrus-ui/src/views/*` 与 `theme.rs`/`assets.rs` 收敛，不触碰 `cirrus-app` |
| R2 | `WindowOptions` / `TitlebarOptions` 字段 | 已确认 `WindowOptions::default()`；`min_size` 未确认 | 自绘 `TitleBar`，在 `RootView::render` 用 `.min_w(px(900.)) .min_h(px(600.))` 约束 |
| R3 | `Action` / 媒体键绑定 | 已确认 `cx.bind_keys` + `key_context` + `on_action`；`VK_MEDIA_*` 的 GPUI KeyBinding 键名未核验 | P0 普通交互用 `cx.listener` 直派 `Command`；P1-4 媒体键走 Win32 `WM_HOTKEY` + `CoreTx::post` |
| R4 | 后台执行器 / `cx.update_entity` | 已确认 `cx.spawn` / `AsyncApp::update` / `WeakEntity::update` / `cx.background_executor().timer()`；`cx.update_entity` 未确认 | 现方案 `async_channel + cx.spawn + AsyncApp::update` 契合同步 `ureq` / OS 线程模型；不依赖 `cx.update_entity` |
| R5 | 主题 JSON token 键名兼容 | 已按 1.1 `ThemeConfigColors` / `Theme::semantic_tokens()` 实际键名校验两份 JSON，不硬套 0.7 扁平键 | 颜色 hex 仅允许出现在 `themes/fluent-*.json`，视图层只用 `cx.theme()` 语义角色与 rem helper；用 `Theme::update` 而非 `global_mut` |
| R6 | Windows MSVC 系统前置与本地验证 | 本机无 MSVC/Windows SDK，本地 `cargo check` 可能因缺 `link.exe` 中断（build script 也需链接） | CI `windows-latest` + `dtolnay/rust-toolchain@stable` 承担链接与 artifact；运行需 MSVC 运行库 |
| R7 | 上游 `d2d525a` 接口差异 | 已核实 `src/shared/Cirrus.Network` 与上一轮基线 0 文件差异，Q6 已闭合 | `cirrus-net` 直接按已核实版本移植，P0 锁定 23 个 Command 语义 |
| R8 | `ImageSource` 字节加载方式 | 已核实 1.1 `gpui::Image::from_bytes(ImageFormat, Vec<u8>) -> Image`，`Arc<Image>` 可转 `ImageSource`，`img()` + `ObjectFit` 存在；1.1 无 `Svg` 组件入口 | 二维码采用 PNG（`qrcode` `image` feature + `image` crate PNG 编码），封面/二维码字节加载封装于 `cirrus-ui/src/assets.rs`，由 CI 首轮验证收敛 |

---

本项目只做客户端互操作，不含任何网易云音乐的资源；音乐版权归网易云音乐及权利人所有。
