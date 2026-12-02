# VAM Library 迭代路线图（v0.1.5+）

> 基准状态：`main` 分支 `v0.1.4` + 未发布提交 `a30c601`（回收站跨日期全部恢复/删除）。  
> 本文档用于记录 `0.1.5` 的 Bug 修复清单及后续版本的迭代规划，不设固定发布日期，按优先级滚动推进。

---

## 版本总览

| 版本 | 定位 | 核心目标 |
| --- | --- | --- |
| **v0.1.5** | **Bug 修复与收口版** | 聚焦修复已确认缺陷、B2 改版遗留断链与工程隐患，不引入大型新功能 |
| **v0.2.0** | **自愈与高频刚需版** | 打通库内损坏包修复、Hub 已安装包更新检测、应用更新提示与标签体系 |
| **v0.3.0** | **大库性能与工作流进阶版** | 轻量 `.var.disabled` 启用/禁用方案、大库检索与并发优化、压缩包入库与分享闭环 |
| **持续治理** | **可维护性演进** | 随功能迭代渐进拆分超大模块、完善类型约束与 CI 静态检查门禁 |

---

## v0.1.5 — Bug 修复与功能收口

> 本版本严格以“修 Bug + 消除不一致”为边界，优先保证现有功能准确、安全、前后端与文档口径一致。

### 1. 已合入待发布
- [x] 回收站跨日期「全部恢复 / 全部删除」（提交 `a30c601`）。

### 2. 核心数据与统计 Bug
- [x] **多实例索引隔离缺失**
  - 已实现：按规范化 `vam_root` 路径哈希分库（`instances/<hash16>.db`），首次切入时只读平滑迁移旧版 `vamlibrary.db` 中属于该实例的记录与全局 `cleanup_policy`；切实例时加维护锁、重置 `DependencyAnalysis` 缓存（带 `instance_epoch` 防飞行中并发串味）并通知前端刷新；扫描与下载入库写入前校验活跃实例归属。
- [x] **仪表盘「重复资源」计数恒为 `0`**
  - 已实现：`get_dashboard_stats` 改为按 `LOWER(package_id)` 统计 `physical_packages` 中存在多份物理副本的重复资源组数，并补充单元测试。
- [x] **首次配置目录的默认实例名硬编码中文**
  - 已实现：`src/stores/app.ts` 改为读取 i18n `settings.defaultInstanceName`。

### 3. 前后端断链与 B2 改版遗留问题
- [x] **恢复场景软件内显示名称编辑入口**
  - 已实现：在 `PackageDetails.vue` 与 `GameContentManager.vue` 恢复场景详情中的显示名称表单（支持保存别名、清空恢复原名及缺失场景改名），标题与列表即时同步。
- [x] **清理设置页中残留的悬空托管选项**
  - 已实现：普通目录模式下隐藏无管理入口的托管模式开关及按需下载策略下拉；历史已启用托管模式的目录保留安全提示、关闭开关与跳转「资源迁移」恢复入口；同步修正 `README.md` 描述。
- [x] **修复 Hub 登录状态仅做本地非空判断的问题**
  - 已实现：新增 `verify_hub_login_status` 命令在线访问 VaM Hub 账户页解析真实登录态（区分有效含用户名 / 已失效 / 网络错误），并在设置页增加「验证登录状态」与保存后自动验证。
- [x] **明确收口未接线后端命令口径**
  - 已处理：`README.md` 同步修正标签管理、实时文件监听与多实例描述，使文档与当前界面能力一致；既有后端积木（`set_package_tags`、`unpack`）保留供 `v0.2.0` / `v0.3.0` 复用。

### 4. 稳定性与工程卫生
- [x] **消除非测试路径中的锁 `unwrap()` 风险**
  - 已实现：`commands/download.rs`、`services/downloader.rs`、`commands/external_import.rs` 中的全部 `.lock().unwrap()` 改为安全错误处理。
- [x] **统一包管理器与锁文件**
  - 已实现：统一使用 `npm` + `package-lock.json`，移除 `pnpm-lock.yaml` 与 `package.json` 中冲突的 `packageManager: pnpm` 字段。
- [ ] **完成 `SceneBrowser` 插件真实游戏验收清单**
  - 待本机实机验证：按 `mods/SceneBrowser/README.md` 列出的真实游戏场景（3 分钟以上冷启动、桌面/VR 场景切换、重开同一场景、2000+ 场景连续搜索等）完成实机验收。

### v0.1.5 验收标准
- 前端 `npm run build`、`npm test` 与后端 `cargo test --locked` 全部通过。
- 多实例切换 + 扫描不互相污染索引与标签。
- 仪表盘重复资源计数、场景别名、Hub 登录状态检验、设置页选项均与文档和真实行为一致。

---

## v0.2.0 — 诊断自愈与日常高频能力

> 复用已有底层能力并打通跨页面闭环，提升日常使用频率。（已在 `0.1.5` 分支完成全部开发与自动化验证）

### 1. 库内已损坏包就地修复
- [x] 将 `v0.1.4` 在「快捷入库」中验证成熟的 `metadata_repair` 引擎扩展到已安装资源库（`preview_installed_packages_repair` / `execute_installed_packages_repair`）。
- [x] 接入入口：仪表盘健康报告（`HealthStatus.vue`）、资源清理页「有问题」筛选视图、下载中心带 `meta.json` 警告的已完成任务，统一复用 `LibraryRepairModal.vue`。
- [x] 安全策略：执行前校验对应 VaM 实例未运行与目标文件未变更；先预览变更位置与合并结果 → 确认后原包移入回收站 → 写入修复副本并重建索引；存在结构冲突或清单缺失文件时维持显式拦截与逐包确认。

### 2. Hub 已安装包版本更新检测（Update Checker）
- [x] 新增 `hub_update_ignores` 表（支持忽略整个包或忽略指定版本），复用 `commands/hub.rs` 并发限流批量比对本地已安装 `creator.name` 与 VaM Hub 最新版本，支持实时进度与取消。
- [x] 在线 Hub 页面新增「更新检测」视图（`HubUpdateChecker.vue`）：支持按资源类型 / 作者筛选、查看体积差、管理忽略规则、一键加入下载队列；下载完成后可选将旧版本移入回收站，同时严格尊重固定版本依赖保护规则。

### 3. 客户端更新检查与插件同步提醒
- [x] 新增只读命令 `check_client_update` 检查 GitHub Releases 最新版本（`xyuqikzz/vam-library`），在 `SettingsView.vue` 与启动非侵入通知中展示版本对比、更新摘要与下载跳转。
- [x] 当检测到新版本包含内置 `SceneBrowser` 插件升级或当前目录已装旧版插件时，明确提示用户同步更新游戏内插件。
- [ ] 后续可选演进：评估接入 `tauri-plugin-updater` 与构建签名流程。

### 4. 恢复并完善标签体系
- [x] 基于既有 `package_tags` 表与 `list_all_tags` / `set_package_tags`，补齐后端 `batch_update_package_tags` 批量打标命令。
- [x] 在 `PackageDetails.vue` 恢复单包标签增删编辑，在 `PackagesView.vue` 恢复按标签筛选，在 `CleanupView.vue` / `CleanupToolbar.vue` 支持按标签筛选、批量打标与按标签保护。

---

## v0.3.0 — 大库性能、轻量按需方案与工作流闭环

> 面向数千至上万 `.var` / 数百 GB 资源库的重度玩家，解决游戏启动慢、大库检索弱与非 Hub 资源入库繁琐问题。（已在 `0.1.5` 分支完成全部开发与自动化验证）

### 1. 轻量按需启用 / 禁用（`.var.disabled`）与场景 Profile
- [x] 基于 VAM 原生支持的 `.var.disabled` 后缀实现无跨目录移动、无符号链接权限风险的单包/批量启用与禁用（`toggle_packages_enabled` / `enable_all_packages`）。
- [x] 新增 `scene_profiles` 与 `profile_state` 表及管理界面 `ProfilesView.vue`：选中若干核心场景或预设时，利用现有 `DependencyIndex` 自动计算全量传递依赖闭包，预览后校验游戏未运行并一键启用所需资源包、禁用其余包，同时保存可回滚状态快照。
- [x] 全链路适配 `package_identity`、`scanner`、`var_parser`、`resource_files`、`resource_cleanup`、`dedup_analysis`、`resource_dedup`、`game_content`、`migration`、`ingestion`、`repair`、`watcher`，确保 `.var.disabled` 包被完整索引（标记禁用态）、正常参与依赖检查与去重，不被误判损坏也不绕过清理保护。

### 2. 大库检索、后端分页与数据库并发优化
- [x] **读写分离连接**：将 `src-tauri/src/db/mod.rs` 改造为单写连接 + WAL 模式并发只读连接池（`ReadPool`），在 `Database::switch_instance` 切换实例时原子递增代数、清空并关闭旧实例只读句柄，杜绝句柄泄漏与串实例。
- [x] **深度检索与后端分页**：在 `db/schema.rs` 引入 SQLite FTS5 虚表 `packages_fts` 与 `packages`/`package_tags`/`contents` 自动同步触发器，新增 `query_packages_page` 支持同时检索包名、作者、标签、描述、包内场景名与预设名，并组合类型、目录、标签、启用状态、体积区间、缺失依赖、问题包、收藏等后端筛选与分页。
- [x] **查询下沉**：新增 `get_library_statistics` 将 `StatisticsView.vue` 统计聚合下沉至 SQL，`PackagesView.vue` 接入后端受控分页与筛选。

### 3. 压缩包快捷入库整合
- [x] 复用 `src-tauri/src/commands/unpack.rs` 能力，打通 `ingestion.rs`、`IngestionView.vue` 与 `ExternalImportPrompt.vue`，支持选择或拖入 `.zip` / `.7z` / `.rar`（含伪装图片后缀的嵌套归档），在隔离临时目录提取 `.var` 后走现有入库预览、去重、版本比对与元数据修复链路。
- [x] 任何取消、失败、覆盖或完成后通过 RAII 临时目录和 `cancel_ingestion_preview` 彻底清理临时提取目录；缺少外部 `7z`/解压器时给出明确报错指引。

### 4. 分享与依赖清单双向闭环
- [x] 扩展 `commands/share.rs` 与 `ShareModal.vue`，支持单包、多选包或按标签批量合并计算依赖闭包并导出 ZIP（附 `vam_share_manifest.txt`）。
- [x] 在 `DependencyCompletionView.vue` 新增「导入包清单（`.txt`）或本地 `.json` 场景」入口（`analyze_external_dependency_source`），自动解析并与本地索引比对缺失/低版本缺口，一键推送至 Hub 补全下载队列。

### 5. 与 `SceneBrowser` 游戏内插件深化联动
- [x] 扩展 `src-tauri/src/services/scene_browser_index.rs` 原子导出 `package-meta.tsv`（同步当前实例内包的标签与基于 `DependencyIndex` 计算的缺失依赖数）。
- [x] 升级 `mods/SceneBrowser` 至 `1.3.0`（CLR 2 / C# 5 / 确定性构建 / 9 个 Harmony hook 契约不变），支持游戏内「按标签浏览」虚拟导航、「仅看缺少依赖」筛选及可见场景卡片缺失依赖角标展示，缺失 TSV 时优雅降级，并已通过本机 VaM 环境构建、规则测试、Mono 运行时探针与安装往返测试。
- [ ] **实机窗口验收**：待用户启动 VaM 游戏窗口实机体验 `SceneBrowser 1.3.0` 标签筛选、缺失依赖角标以及 `.var.disabled` Profile 启动效果。

---

## 持续工程治理（随版本渐进推进）

不单独中断业务做推倒重写，在后续迭代触及相关模块时逐步拆分治理：

1. **拆分超大单文件**
   - `src-tauri/src/services/resource_cleanup.rs`（约 5,012 行）→ 按职责拆分为 `services/cleanup/{schema,planner,executor,journal,tests}.rs`。
   - `src-tauri/src/commands/game_content.rs`（约 2,890 行）→ 按领域拆分为预设、收藏、角色提取与图片读取模块。
   - `src/views/OnlineHubView.vue`（约 2,320 行）→ 拆出详情抽屉、批量依赖下载弹窗与 Hub 数据请求 composable，并收敛组件内的 `any` 类型。
2. **强化 CI 门禁**
   - 在 `.github/workflows/windows-build.yml` 中逐步加入 `cargo clippy` 检查与无需游戏程序集的 `SceneBrowser` 纯规则测试。
