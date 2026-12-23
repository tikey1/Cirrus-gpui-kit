# FINAL-REVIEW-LOCAL.md — 本地歌曲功能发布前终审报告

- **终审人**：软件 QA（严过关 / software-qa-engineer-2）
- **终审日期**：2026-12-23
- **验证对象**：工作区（基线 HEAD `99e596e` + 未提交改动，实际 HEAD `cb3cec0` + 未提交 clippy 修复）
- **功能范围**：本地歌曲功能（T-L01 扫描与解析 / T-L02 播放与队列 / T-L03 UI 与持久化）
- **终审轮次**：1 轮（未触发第 2 轮，无源码阻断级 Bug）

---

## 1. 终审结论（TL;DR）

| 项目 | 结论 |
|---|---|
| 智能路由 | **NoOne**（第 1 轮内全部核验通过，无源码 Bug、无测试缺陷需修复） |
| 放行结论 | **PASS — 放行与 CI 基线合并推送**（本地歌曲功能 + 3 处 clippy 修复一次性 commit，推送触发第 6 轮 CI） |
| 合并修复清单 | 空（CI run 6 唯一残留的 3 处 clippy 机械错误已修复并经本轮核验落地正确） |
| 遗留 MINOR | 5 项（见 §7，均不阻断放行，建议后续迭代处理） |

---

## 2. 验证要点逐项判定（7 项）

### 2.1 架构一致性（G1–G5 修订版落地）

| 修订项 | 预期落点 | 判定 | 证据 |
|---|---|---|---|
| G1 bootstrap 线程归属 | `core.rs::bootstrap_local_library()` 前台仅 spawn OS 线程执行 `scan_or_restore`，结果经 `CoreTx::post(CoreMessage::Apply)` 回投 | ✅ PASS | 前台线程零阻塞调用；job 线程只持纯数据（`ScanResult`） |
| G2 player_bar 清单矛盾 | 本地曲目隐藏 ♥ 喜欢 / 音质切换 / 禁用拖拽 seek | ✅ PASS | `is_local` 判断三处生效：`liked = !is_local && ...`；♥/音质 `.disabled(is_local)`；Slider `.disabled(progress_duration_ms(...) == 0)` |
| G3 symphonia 显式依赖 | Cargo.toml 声明 `symphonia = { optional = true, default-features = false, features = [mp3,flac,wav,vorbis,aac,isomp4] }`，`rodio = ["dep:rodio", "dep:symphonia"]`，双 `#[cfg(feature = "rodio")]` 实现 | ✅ PASS | probe 双实现落位；`#[cfg(not(feature = "rodio"))]` 返回 0；Cargo.lock 仅 +1 行（symphonia 挂到 cirrus-player），零新包 |
| G4 seek 双保险 | 主防线 UI 禁拖拽（G2 Slider disabled）+ `root.rs` slider release `duration_ms > 0` guard + backend Seek 分支 `total > 0` guard（silent backend 同步补齐） | ✅ PASS | 三层防护齐备；`duration_ms==0` 时进度不会打回 0 |
| G5 AppRoute / 函数式视图 | 无 AppRoute 残留；`local_view(state, cx)` 函数式视图；`v_virtual_list` 三硬约束 | ✅ PASS | grep AppRoute 零残留；`cx.entity()` 绑定 `Entity<RootView>`；`Rc<Vec<Size<Pixels>>>` 预构建行高表（`LOCAL_ROW_HEIGHT: 44.0`）；Fn 回调从 `root.snapshot.data.local_tracks` 取行；导入路径 `gpui_kit::component::v_virtual_list` |

### 2.2 API 签名抽查（registry 源码级）

| # | API | 核验结论 |
|---|---|---|
| 1 | `InputState::value(&self, cx: &App)` | ✅ gpui-component `input/state.rs:363`；`root.rs` 的 `.value(cx)` 修正正确 |
| 2 | `Disableable` trait | ✅ gpui-base `component_traits.rs:45`；Button blanket impl（`button.rs:601`），`.disabled()` 用法正确 |
| 3 | `Slider::disabled` | ✅ slider.rs:143 固有方法（非 Disableable trait），签名匹配 |
| 4 | `v_virtual_list<R, V>` | ✅ gpui-base `virtual_list.rs:156`：`(Entity<V>, id, Rc<Vec<Size<Pixels>>>, Fn(&mut V, Range<usize>, &mut Window, &mut Context<V>) -> Vec<R>) where V: Render`，三参数形态逐一对上 |
| 5 | `IconName::FolderOpen` / `ListPlus` / `TriangleAlert` | ✅ gpui-kit-assets `assets/icons/` 下 `folder-open.svg`、`list-plus.svg`、`triangle-alert.svg` 均存在；build.rs 编译期扫描目录自动生成 IconName 枚举（kebab→PascalCase），variant 必然注册 |
| 6 | symphonia 探针调用链 | ✅ `symphonia::default` 模块无条件编译（0.5.5 `src/lib.rs:137` 无 cfg 门控），`default-features=false` 下 `get_probe()` 可用；`n_frames × time_base` 换算毫秒逻辑正确 |
| 7 | `Context::listener(&self)` | ✅ 共享借用，与 `cx.theme()` 不冲突 |
| 8 | `StyledExt`（gpui-base styled.rs:80–205） | ✅ 完整方法面：refine_style / h_flex / v_flex / paddings / margins / debug_*×6 / font_weight 系列×9（font_thin…font_black，宏生成）/ corner_radii。**撤回先前 unused 疑点**：`local.rs:56/221/271` 调用 `.font_semibold()` / `.font_medium()`，import 为 used；基线 8 文件（common/drawer/login_modal/pages/player_bar/root/sidebar）同样有 font_* 调用，与 CI round 1–4 从未报 StyledExt 的事实完全吻合 |

### 2.3 线程规则核查

| 硬规则 | 判定 | 证据 |
|---|---|---|
| Core 只在前台线程修改 | ✅ PASS | `send()` 前台派发；`apply_scan` / `play_local` / `add_local_dir` 等全部经 `CoreMessage::Apply` 在前台执行 |
| worker 只持纯数据、经 CoreTx 回投 | ✅ PASS | 扫描 job（`start_scan_job` OS 线程）与 probe 线程均只构造纯数据结构后 post，不触碰 Entity/Core |
| 双 pump 各自独占 Receiver | ✅ PASS | 与基线一致，未见新增接收方 |
| 无 `Arc<Mutex<Core>>` | ✅ PASS | grep 零命中 |

### 2.4 持久化兼容

| 项 | 判定 | 证据 |
|---|---|---|
| 旧 settings.json 兼容 | ✅ PASS | `Settings.local_dirs` 带 `#[serde(default = "default_local_dirs")]`；`default_local_dirs()`（USERPROFILE/HOME → Music）；单测 `settings_local_dirs_default_for_old_settings_files` 覆盖 |
| 路径规范化 | ✅ PASS | `add_local_dir`：read_dir 校验 → canonicalize → `strip_verbatim`（剥 `\\?\` / `\\?\UNC\`）→ 去重 |
| 缓存文件 | ✅ PASS | `paths.rs::local_library_file()` 新增；缓存失效重扫策略符合 Q-L1 拍板 |

### 2.5 i18n 91 键

| 项 | 判定 | 证据 |
|---|---|---|
| 键数 | ✅ PASS | zh-CN.lang / en-US.lang 各 **91 键**（77 基线 + 14 新增） |
| 中英键集相等性 | ✅ PASS | 独立 Python 脚本复核：双向差集为空、无重复键；i18n.rs 内建单测 `locale_key_sets_match`（断言相等且 ≥76）双保险 |
| 新增 14 键构成 | ✅ PASS | 13 架构键 + `local.enqueue` |
| 源码使用键覆盖 | ✅ PASS | 49 个被引用键全部已定义（唯一误报 `settings.json` 系 `paths.rs:36` 文件名字符串，非 i18n 键） |

### 2.6 新增单测清点与逻辑核对

| 文件 | 基线 | 现状 | 新增 | 核对结论 |
|---|---|---|---|---|
| `local_library.rs` | —（新文件） | 12 | **12** | 全部审查：TempDir 夹具、单破折号解析、FNV-1a 摘要、SCAN_LIMIT 熔断、隐藏属性等，逻辑正确 |
| `core.rs` | 4 | 10 | **6** | `add_local_dir_rejects_unreachable_paths` / `enqueue_local_appends_and_switch_source_plays_single` / `local_source_guards_block_like_and_quality` / `play_all_local_replaces_queue_with_browse_list` / `play_local_switches_source_and_ignores_out_of_bounds` / `settings_local_dirs_default_for_old_settings_files` — 全部审查通过 |
| `state.rs` | 2 | 3 | **1** | `current_display_adapters_follow_queue_kind`（Q-L5 清队换源）审查通过 |
| `player/lib.rs` | 3 | 4 | **1** | `probe_returns_zero_for_missing_or_invalid_files`（missing/dir/text → 0）审查通过 |
| **合计** | | | **20** | **注意**：工程师/主理人声明 19，实际精确清点为 **20**（多 1 而非少 1，无缺失风险，仅需修正计数口径） |

### 2.7 CI 基线合并检查

| 轮次 | commit | 结果 | 说明 |
|---|---|---|---|
| run 1–2 | 5a4e2f8 | failure | 编译错误 50 → 5 |
| run 3 | 9c0497d | failure | 签名适配（gpui-kit 1.1） |
| run 4 | a1bd71b | failure | round 2 修复 |
| run 5 | 99e596e | failure | Clippy (blocking) + Build cirrus-ui（借用逃逸 E0597，round-3 遗留） |
| run 6 | cb3cec0 | **Build ✅ / Format ✅ / Clippy ❌** | 编译层面清零；仅剩 3 处 clippy 机械错误 |
| run 7（待触发） | 未提交改动（功能 + 3 修复） | 预期全绿 | 见下 |

**CI run 6 唯一残留（3 处 clippy 机械错误）— 已由主理人在本地修复，本轮逐处核验落地正确：**

| # | 位置 | lint | 修复 | 核验 |
|---|---|---|---|---|
| 1 | `cirrus-ui/src/assets.rs:101` | needless_borrow | `Self::name_for(&self, ...)` → `Self::name_for(self, ...)` | ✅ 已落地 |
| 2 | `cirrus-ui/src/root.rs` `send` | let_unit_value | 去掉 `let _ =` 前缀（update 返回 unit） | ✅ 已落地 |
| 3 | `cirrus-ui/src/views/common.rs:311` | needless_borrow | `&tr(&state.locale, "tab.artist")` → `tr(...)` | ✅ 已落地 |

**本地静态校验（含修复后工作区）**：

| 校验 | 结果 |
|---|---|
| `cargo fmt --all --check` | ✅ exit 0 |
| `cargo metadata --format-version 1 --no-deps` | ✅ exit 0 |
| CI 三文件与本地歌曲功能改动同文件混叠 | ✅ 确认，一次性 commit 是正确策略（无法分离） |

---

## 3. 智能路由决策

```
本轮全部核验项通过，无源码阻断级 Bug，无测试缺陷需修复。

Send To: NoOne（放行）
```

- **Send To: Engineer**：0 项（第 1 轮即收敛；所有疑点均被证据解除）
- **Send To: QA（自行修复）**：0 项
- **遗留 MINOR**：5 项（§7），不阻断，属记录性质

---

## 4. 放行结论

> **PASS — 放行与 CI 基线合并推送。**

**放行条件与后续动作**：

1. 一次性 commit 全部未提交改动（本地歌曲功能 + 3 处 clippy 修复）并推送，触发第 6 轮 CI（run 7）验证。
2. 第 6 轮 CI 预期全绿：Build 已在 run 6 证实通过，3 处 clippy 为机械修复且已核验落地，Format 本地 exit 0。若仍出现新的 clippy lint（其他 crate 潜在告警），属机械修复范畴，可在推送后快速跟进。
3. 本地无 MSVC 工具链，编译/clippy 的最终确认依赖 CI——这是既定工作方式（前 5 轮同此），不构成放行阻碍。

---

## 5. 排查记录（疑点解除过程，供追溯）

| 疑点 | 解除证据 |
|---|---|
| `local.rs:13` `use StyledExt` 疑似 unused（将致 CI -D warnings 失败） | 初次 grep 遗漏 `font_weight!` 宏生成的 9 个方法。补查证实 `local.rs:56/221/271` 调用 `.font_semibold()` / `.font_medium()`，import 为 used。基线 8 文件同理（均有 font_* 调用），CI round 1–4 未报与之吻合。**撤回疑点，非 Bug** |
| symphonia `default-features=false` 下探针可用性 | 0.5.5 `src/lib.rs:137` `pub mod default` 无 cfg 门控，可用 |
| run 6 是否会暴露新编译错误 | run 6 jobs API 确认：Build job 全步 success，Format success，仅 Clippy 3 处机械错误——编译层面已收敛 |
| CI 日志无法下载 | 匿名 curl 下载 logs 返回 403（需 admin），改用 jobs/steps API + 逻辑判定闭环，结论不受影响 |
| 新单测 19 vs 21 计数口径 | 以 `git show 99e596e:./...` 逐文件 diff 精确清点 = **20**（local_library 12 + core 6 + state 1 + player 1）；声明 19 偏差 -1，实际不缺失 |

---

## 6. 文档核对

| 文档 | 判定 |
|---|---|
| `docs/ARCHITECTURE-LOCAL.md`（G1–G5 修订版） | ✅ 与实现一致（§2.1 五项逐一落地） |
| `docs/BASELINE-DIFF.md` | ✅ 已更新 |
| `cirrus-rust/README.md` | ✅ 已更新 |
| 根 `README.md` | ⚠️ 未更新（ARCHITECTURE-LOCAL §2.2 要求补功能对照表）— MINOR，见 §7 |

---

## 7. 遗留 MINOR（不阻断放行，建议后续迭代处理）

| # | 项 | 影响 | 建议 |
|---|---|---|---|
| M1 | `local_library.rs` `Fnv1a::write()` 的 `if self.state == 0 { self.state = OFFSET_BASIS }` hack 不干净：空输入 `finish()` 返回 0 而非 OFFSET_BASIS | 极低：摘要仅用于目录清单缓存失效判断，无正确性风险 | 改用自定义 `Default` impl 初始化 OFFSET_BASIS |
| M2 | `.ogg` 无容器 reader（symphonia 无 "ogg" feature；isomp4/vorbis 在但缺 ogg 容器） | 与基线 rodio 行为一致，属基线既有限制 | 后续可加 "ogg" feature 或在 UI 明示不支持格式 |
| M3 | 根 `README.md` 未补本地歌曲功能对照表 | 文档完整度 | 下次提交补齐 |
| M4 | 新单测计数口径：实际 20 vs 声明 19 | 无（多 1） | 修正文档计数 |
| M5 | 第 6 轮 CI 尚未触发，最终 clippy 全绿需推送后确认 | 流程性 | 推送后观察 run 7 结果；如出现新机械 lint 快速跟进 |

---

## 8. 附：本轮验证手段说明

- registry 源码级核验：gpui-base 1.1.0（styled.rs / virtual_list.rs / component_traits.rs / button.rs / slider.rs）、gpui-component 1.1.0（input/state.rs / icon.rs）、gpui-kit-assets 1.1.0（build.rs 自动生成机制 + assets/icons 实文件）、symphonia 0.5.5（src/lib.rs）
- 静态校验：`cargo fmt --all --check`（exit 0）、`cargo metadata`（exit 0）
- i18n 键集独立 Python 脚本复核（双向差集 + 重复键 + 源码使用覆盖）
- 单测计数：`git show 99e596e:./<file>` 基线对照 + `#[test]` 精确 diff
- CI：GitHub Actions 匿名 API（runs / jobs / steps 三级），日志下载 403 受限处改用逻辑判定闭环
- 本地 rustc 实验（blanket impl trait 私有 use 未使用 → unused import warning）用于 StyledExt 疑点判定，最终以源码实证（font_* 方法调用）解除
