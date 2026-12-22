# DeepSeekBalanceMonitor（v2.4.3 → v2.4.6）全项目优化完整实施方案

> [!IMPORTANT]
> 本方案为全仓库代码深度审查与桌面小工具高信息密度重排后的正式实施蓝图。方案已于
> v2.4.5（Phase 1–5 主体）与 v2.4.6（Phase 3 并发/唤醒、Phase 6 模块拆分与 clippy 门禁）
> 分阶段实施完成，并随对应 tag 发布。

---

## 一、已确认决策与全局硬性约束

### 1.1 主人已确认的 7 项核心决策

| 编号 | 决策项 | 确认结论 |
|---|---|---|
| **D1** | 总览页套餐百分比口径 | **全部改为已用百分比**（`entry.usage_percent` + `format_percent()` + `usage_color(palette, entry.usage_percent as f32)`），与订阅页及桌面小工具 100% 统一。 |
| **D2** | 小工具活动热力图时间窗口 | **5 周（35 天）**：服务端 `HEATMAP_DAYS` 调整为 `36`（含首日差分），前端以 **7 列（周一..周日）× 5 行（近 5 周）** 呈现并消除空白。**注意**：`config.rs` 默认 `retention_days = 30`，`prune_subscription_history` 会裁掉更早数据，须同步将默认保留期提高到 **≥36 天**（建议 40 天）或明确默认保留期下只能显示约 4 周，否则 5 周热力图右侧/底部无数据。 |
| **D3** | 密码学依赖统一 | **同意**将 `ring` 统一替换为已内置的 `aws-lc-rs`（Phase 5），保留 `DSBM1` 密文格式与 `SDK-HMAC-SHA256` 100% 字节级兼容。 |
| **D4** | 本地校验策略 | **本机仅运行 `cargo fmt --all --check`**，**严禁在本机运行任何编译或测试命令**（`cargo check` / `build` / `test` / `clippy` 均不在本机执行）。所有编译与单测交由 GitHub Actions（`linux.yml` + `windows.yml`）验证。 |
| **D5** | 推进范围 | **Phase 1 ~ Phase 6 全部执行**，按阶段小步原子提交、经 CI 验证全绿后推进下一阶段。 |
| **D6** | 桌面小工具套餐排布风格 | **方案 α（单行内联表格风）**：每窗口严格 1 行（左定宽短名 + 中间 5px 圆角进度条 + 右对齐百分比 + 可选倒计时），较旧版节省约 42%~52% 纵向高度。 |
| **D7** | 桌面小工具宽度预设 | **保持现有两档**：`standard (380px)` + `compact (320px)`，不新增 `wide` 枚举，单靠高密单列重排即可一屏容纳 5~6 张卡片，保持 `lock_width` 逻辑简洁。 |

### 1.2 不可触碰的防坑红线（摘自 [AGENTS.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/AGENTS.md)）

实施全过程严禁破坏以下既有工程防线：
1. **后量子 TLS**：保留 [mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/mod.rs#L34-L51) 的 `aws-lc-rs` + `prefer-post-quantum` Provider 与 `reqwest` 的 `rustls-tls-webpki-roots-no-provider`。
2. **1.x / 2.0 彻底隔离**：可执行文件固定 `dsmon2` / `dsmon2-widget`，目录固定 `dsmon2`，1.x 目录与 `balance_history.db` 始终只读。
3. **并发与测试隔离**：轮询不持快照锁做 SQLite 工作；碰路径测试走 scratch 目录、碰库测试全程持有 `test_support::database_in_turn()`。
4. **桌面端既有防坑**：
   - `App::logic` 承载托盘驱动、通知判定与关闭拦截（不在 `ui` 中）；
   - 默认 `glow` 渲染器；Linux 默认 XWayland，窗口图标固定 128px；
   - `ksni` 关闭默认 feature 选用 `async-io`；
   - 小工具保持标题条 `Sense::hover()`、左/右/下 8pt 移动边带、后注册 `ResizeDirection::South` 底角缩放热区；
   - `!Tray::is_registered()` 绝不隐藏窗口；Windows 气泡保留 2 号图标 + `Shell_NotifyIconGetRect` 反查机制；
   - WiX 既有 `UpgradeCode` 与 `Component GUID` 永久锁定不可修改；
   - `i18n.rs` 中英键 1:1 对称，所有界面使用的键必须有双语条目并通过 `every_key_the_interface_uses_is_answered`。

### 1.3 无本地编译下的强制静态自检纪律（对应 D4）

每次编辑后必须逐项人工静态审查，再运行 `cargo fmt --all --check`（兼做语法校验）：
- 所有新引用的类型、trait、函数与 `windows-sys` feature 均已在对应 `Cargo.toml` 启用并显式 `use`；
- `#[cfg(windows)]`、`#[cfg(target_os = "linux")]` 与兜底分支的公开签名 100% 一致；
- 核对所有权移动、`&mut` 与 `&` 重叠借用以及 `?` 错误类型转换；
- 载荷或行为变动同步更新 [INTERFACES.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/INTERFACES.md) 与 [WIDGET.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/WIDGET.md)。

---

## 二、总体实施路线图

```mermaid
flowchart LR
    P1["Phase 1: 紧急Bug与打包止血"] --> P2["Phase 2: 持久化与安全加固"]
    P2 --> P3["Phase 3: 消除性能风暴与并发网络"]
    P3 --> P4A["Phase 4A: 告警引擎与系统集成"]
    P4A --> P4B["Phase 4B: 桌面小工具高密重排"]
    P4B --> P5["Phase 5: 依赖治理与CI/打包升级"]
    P5 --> P6["Phase 6: 模块化重构与文档同步"]
```

---

## 三、分阶段详细实施清单

### Phase 1：紧急功能 Bug 与发布打包阻断项修复

> **目标**：修复影响核心业务正确性的高危 Bug 以及 Windows/Linux 安装包交付缺陷。建议拆为 3 个聚焦小 Commit（`1A` 核心、`1B` UI 与小工具、`1C` 打包与 CI）。

#### 1A. 核心业务逻辑与小工具数据契约
1. **[history.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/history.rs#L55-L122)**
   - 将 `consumption_rate`（L55-L102）与 `consumption_rate_with_fallback`（L104-L122）首参 `platform: &str` 重命名为 `account_id: &str`，L63 与 L80 两条 SQL 的 `WHERE platform = ?1` 均改为 `WHERE account_id = ?1`（命中 `idx_balance_history_account_timestamp`；注意 L62-L66 仍含 `GROUP BY currency ORDER BY ...`，索引只承担 `account_id` 过滤）。
   - 现状缺陷比原描述更严重：调用方传入的是账户 id（`monitor.rs:621-625` 遍历 `balances.keys()`），过滤 `platform` 会让非平台同名账户完全查不到记录、同名账户混入同平台其他账户历史。
   - 补充同平台多账户互不串账的单测（当前只有纯函数 `consumption_rate_from_records` 的测试，L590-L694，无 DB 查询测试）。
2. **[monitor.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/monitor.rs#L63-L816)**
   - **放行纯套餐配置**（L583-L600, L637）：同时拉取 `balances` 与 `packages`（仅配置了 DeepSeek 账户时才拉取 DeepSeek 状态页；当前 L589 无条件拉取 DeepSeek 状态页，MiniMax 已有 `minimax_configured` 保护）；仅当两者均无已配置账号时返回错误。需明确"已配置账号"口径（当前 gate 判断的是结果 `balances.is_empty() && balance_errors.is_empty()`，不是账号配置），并定义纯套餐配置下顶层 `Snapshot.service_status` 的取值（如保持 `"unknown"`/空），避免 `gather_packages` 在 L637 之后再重复抓取。
   - **修复多币种消耗与月初时间格式**（L447-L508）：修正 L473 为 `format!("{}-01 00:00:00", Local::now().format("%Y-%m"))`；按 `model::preferred_balance`（`model.rs:331-335`：优先 `"CNY"`，否则 `BTreeMap` 首项即字典序最小币种，**不是"最新记录币种"**）从当前 `snapshot.balances` 取首选币种并过滤单一币种，再累加相邻正下降量。注意 `history_records_since`（`storage.rs:420-434`）是 `ORDER BY timestamp ASC LIMIT`，先 ASC 截断会丢最新记录，建议在 SQL 层带币种过滤/按最新段查询。另 `INTERFACES.md:82` 与 `WIDGET.md:229` 口径描述不一致，实施时同步。
   - **补全 CodeArts 窗口入库**（L798，函数范围 L784-L816）：将硬编码 `["monthly", "weekly", "5h"]` 改为遍历 `for (window, entry) in quota`。补充：下游 `dsmon-ui/src/views/subscriptions.rs:55-70` 仍硬编码 `"monthly"`，CodeArts/MiniMax 订阅曲线仍需同步改；CodeArts 存的是 credits 差值而非百分比，热力图数值口径需知悉。
   - **状态与演示模式修正**（L63, L284, L373-L396, L545-L556, L565-L572, L675-L677, L748-L775）：`Outcome`（L565-L572）增 `demo: bool`，`gather_demo` 置 `true`、普通 `gather` 置 `false`，在 L382-L392 同步写入 `guard.demo`；仅 `Ok` 且至少一个成功读数时更新 `guard.last_check`（当前 L376-L377 在 `match` 前无条件更新，`Err` L395 也会更新）；`poll_subscriptions` 补算 `package_day_spend` 并清理对应退避（L284 `RefreshSubscriptions` 未清 `retry_at`）；`gather_balances` 读密钥出错（L675-L677 当前 `let Ok(Some(key))` 同时吞掉 `Ok(None)` 与 `Err`）记入 `balance_errors`。
3. **[widget_api.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/widget_api.rs#L48-L363)**
   - **首选币种与折线防混算/截断**（L267-L277, L313-L344）：`platform.balances` 将 `preferred_balance` 置首位；`balance_series` 按首选币种过滤（需从 `snapshot.balances` 经 `preferred_balance` 取值并传入，当前签名只有 `account_id, days`）并改按 `timestamp DESC` 取最新段再反转为升序（排序/`LIMIT` 在 `storage.rs:382-415`，不要破坏历史页对旧顺序的预期）；`thinned` 严格保证输出 `<= MAX_SERIES_POINTS`（240 点；当前 480→241 点，现有单测 L652-L660 断言 `<= MAX+1` 需同步收紧为 `<= MAX`）。
   - **5 周热力图与动态主窗口（决策 D2）**（L48, L347-L363）：`HEATMAP_DAYS` 由 `30` 调为 `36`（覆盖 5 周 35 天 + 首日差分）；`activity` 不再硬编码 `"monthly"`，改按套餐 `main_window`（`model.rs:181-185`：`total -> monthly -> weekly -> 5h`，CodeArts 取 `total`、MiniMax 取 `weekly`）从 `snapshot.packages` 取 `Subscription::Loaded(quota)` 查询（当前 `activity` 签名无窗口参数，调用点 L305 只传 `meta.key`）。**注意**：默认 `retention_days = 30`（`config.rs:293-295`、裁剪 `monitor.rs:617-618`/`storage.rs:694-702`）会裁掉 5 周所需数据，须同步调整；前端 `charts.rs:17` 仍为 `WEEKS=12`、`WIDGET.md:340` 仍描述 12 列，Phase 4B 统一改 7 列×5 行。
   - **契约对齐**（L128, L132, L191-L196, L200-L211）：顶层 `today_spend` 改为从已过滤 `show_in_widget == true`、`implemented` 且按配置序排列的 `platforms`（过滤来源 L191-L196）中取首个有值项；`Platform.service_status`（L128）与 `Platform.today_spend`（L132）补 `#[serde(skip_serializing_if = "Option::is_none")]`（**不要误加**在顶层 `Payload.today_spend` L80 和 `Platform.rate` L124 上，契约要求它们序列化为 `null`）。

#### 1B. UI 视图与桌面小工具显性 Bug
1. **[overview.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/overview.rs#L268-L306)** & **[app.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/app.rs#L435-L445)**（及 [app.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/app.rs#L849-L855)）
   - **决策 D1**：总览页 `package_body`（L268-L306）当前显示 `entry.percent_remaining` 并用其画进度条/取色；改为 `format_percent(entry.usage_percent)`，进度条比例改为 `entry.usage_percent as f32 / 100.0`，颜色入参改为 `usage_color(palette, entry.usage_percent as f32)`。
   - 点击总览订阅卡（L431-L445 当前一律转 `Action::Open` → `Page::Balance(platform)`）按 `meta.mode` 分流：`Mode::Package` 跳 `Page::Subscriptions` 并 `reload`，`Mode::Payg` 跳 `Page::Balance(platform)`；删除末账号回退（`app.rs:436-444` 当前回退到首个账号的平台，建议改 `Page::Overview` 或 `Page::Settings`）。
   - `App` 新增 `stored_accounts: BTreeSet<String>`，在 `overview`（L33 `configured.contains(&account.platform)`）、`subscriptions`（L104 同样按 platform）、`status` 改为按 `account.id` 精确过滤，消除同平台未填密钥副账户的幽灵卡片（当前 `configured_platforms` 仅记录平台 key）。
2. **[subscriptions.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/subscriptions.rs#L332-L455)**、**[history.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/history.rs#L261-L265)** & **[status.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/status.rs#L79-L80)**
   - 删去 `subscriptions.rs:339-341`（`format!("{} {}%", view.text("pace_per_day"), format_percent(...))`）和 `history.rs:261-265`（`format!("{} {}%", ..., format_percent(...))`）格式串中多余 `%`（`format_percent` 已带 `%`，当前输出 `%%`）。
   - 在 `subscriptions.rs::plan_card`（L160 起）中补画平台服务状态行（覆盖 MiniMax）并同步更新 `subscription_card_height` 与离屏高度单测；移除 `status.rs:338-359` 的 `service_card`（`Page::Balance` 只覆盖 Payg 平台，而 `platform_status` 只含 deepseek 与 minimax_*，Package 平台走订阅页，该分支不可达）；`subscriptions.rs:450` Plot ID 改用 `account.id`。
3. **[settings.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/settings.rs#L209-L525)** & **[app.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/app.rs#L300-L550)**
   - `add_account_row`（L426-L525）新建 CodeArts 时只写 `state.keys.insert(id, secret)`，还需同步插入 `state.codearts_keys`（抽纯函数合并 AK/SK；删 L511-512 的 `ak == "0" && sk.is_empty()` 特例分支）。
   - 删除账户同步清理 `state.keys` 与 `state.codearts_keys`，`store_keys()`（`app.rs:306` 起）仅处理仍在 `draft.accounts` 中的账户；`Action::Save` 同走清空二次确认。
   - `Action::Cancel`（`app.rs:954-955` 当前仅 `settings.reset`）补调 `apply_theme(ui.ctx(), &self.config)`；`save_keys()`（`app.rs:368`）不重置其他卡片草稿；`toggle_scheme`/`toggle_widget`/`follow_widget_setting`/`BillingDay`（`app.rs:887` 等）同步更新 `self.settings.draft`；`import_from_legacy` 后刷新 `settings.stored`；`ClearOldData`/`BackupNow` 采用草稿值并展开 `~`。
4. **[client.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/client.rs#L45-L135)**、**[cards.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/cards.rs#L265-L275)** & **[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/mod.rs#L751-L756)**
   - `client.rs` 当前 `urgent` 标志同时服务 `set_range` 与 `check_now`，`set_range`（L124-127）会触发 `/check`；拆出 `check_now: AtomicBool`（走 `/check?days={days}`）与 `Condvar` 唤醒（`set_range` 只拉 `/widget-status?days={days}`），补 `set_write_timeout`；`widget/mod.rs:988-999` 版本不匹配时当前仍继续绘制卡片，改为只显示 `version_banner` 不再绘卡片。
   - `cards.rs:265-275` 增加 `if window.reset_in_sec > 0` 消除 `"重置 now"`。
   - `widget/mod.rs:751-756` 当前亮色也用白色 RGB alpha 20，修复亮色面板描边为黑色 alpha 20（黑 8%）。

#### 1C. 打包交付与 CI 安全止血
1. **[product.wxs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/packaging/windows/product.wxs#L41)** & **[widget.wxs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/packaging/windows/widget.wxs#L46)**：补 `Name="dsmon2.exe"` 与 `Name="dsmon2-widget.exe"`（发布产物被改名为 `deepseek-balance-monitor-<ver>-...exe`，见 `windows.yml:94-97`，缺 `Name` 会导致安装名跟随发布产物名）。
2. **[windows.yml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/.github/workflows/windows.yml#L36)**：签名条件收紧为 `startsWith(github.ref, 'refs/tags/v')`，缺失签名产物时 `throw` 阻断（需覆盖主 exe/主 MSI/小工具 exe/小工具 MSI 四个回填位置：`windows.yml:157-167,201-209,219-229,263-271`，目前均静默跳过），并在回填后加 `Get-AuthenticodeSignature` 的 `Status -eq 'Valid'` 断言（仓内当前无任何 Authenticode 校验）。
3. **[deepseek-balance-monitor-widget.desktop](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/packaging/deepseek-balance-monitor-widget.desktop#L8)**：改为 `Icon=deepseek-balance-monitor-widget`（`build-packages.sh:218` 安装的就是 `deepseek-balance-monitor-widget.png`）。

---

### Phase 2：核心数据持久化、原子性与安全加固

1. **[config.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/config.rs#L335-L450)**
   - `save()`（L366-L382 当前固定 `config.json.tmp` 且无 `sync_all`）改用 `config.json.{pid}.{seq}.tmp` + `sync_all()` + Windows `rename` 短重试（5 × 15ms）；新增 `try_load()` 仅 `NotFound` 回退默认，其余 I/O 报错记日志并阻断 read-modify-write 覆写（当前 `load()` L335-L354 任何读错误都返回默认）。
   - 写入前按归属字段合并磁盘最新配置（主程序保留最新 `widget_*` 状态，小工具仅合入自身字段），根除跨进程 Lost Update。
   - `normalize()`（L386-L450）对全部窗口/小工具坐标尺寸过滤 `!is_finite()`，遍历 `accounts` 钳制 `billing_day`、`alert_threshold`（套餐限 `0..=100`）与 `monthly_budget`（当前只钳制全局阈值与 `billing_day_command_code`，未遍历账户）。
2. **[adopt.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/adopt.rs#L18-L81)**
   - 调整 `.secure_settings.key` 为最先搬移（当前 `STATE_FILES` L18 顺序为 db、标记、密钥）；目标无 `dsmon.db` 时连同 `-wal`/`-shm` 整体搬移（当前只搬三个固定文件）；跨分区采用 `.tmp`（密钥 `0o600`）→ `sync_all` → `rename` → 删源（当前 L76-L79 直接 `copy`+`remove_file`）。
3. **[storage.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/storage.rs)**、**[accounts.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/accounts.rs)** & **[time.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/time.rs)**
   - `VACUUM INTO ?1` 参数化（当前 L275-L280 `backup_before_accounts` 与 L1037-L1042 `backup_now` 都是 ESCAPE 字符串拼接）；`backup_now`（L1029-L1055）先写临时目录再原子 `rename`，失败自动清理。
   - `apply_pending_restore`（L1076 起）：严禁吞掉 `-wal`/`-shm` rename 错误（当前 L1090-L1100 用 `let _ =`）；预建 `config_dir`；`OsString` 拼接路径；`request_restore`（L1060-L1069）校验 `source != state_dir` 且密钥为 32 字节；密钥按 `0o600` 创建；失败回滚；缺失源目录时移除失效 `.restore-pending`。
   - `save_subscription_usage_at`（L583-L620）按传入 `timestamp` 计算 `[ts - 600s, ts]` 去重窗口并加单事务（当前 L590-L596 用 `Local::now()` 计算 cutoff，不随 `timestamp` 参数走）。
   - `import_from_legacy`（L729 起）：单事务批量提交 + 复用 statement + 尝试新密钥失败时只读回退 `earlier_state_dir/.secure_settings.key` 解密并用新密钥重加密 + 按 `account_id = 'deepseek'` 去重 + `LegacyCopy` 临时目录加原子序号；新增 `accounts::sync_imported` 为本次导入的平台补建账号。
   - `days_ago_cutoff(days)` 钳制 `days.min(36_500)` + `try_days` 消除 panic（**当前仓库无此函数**，属新增/重构项，实施时需先定位实际调用点）；`time::parse_local`（L48-L52）`.single()` 改 `.earliest()` 修复夏令时回拨；`app.log` 改为 2 MiB 体积轮转至 `app.log.1` 并转义换行符（当前 `log_line` L978-L986 无轮转、无转义），在定时轮询按天检查触发。
4. **[crypto.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/crypto.rs)**、**[paths.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/paths.rs)** & **[test_support.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/test_support.rs)**
   - 写密钥失败立即删空残骸（`load_or_create_key` L120-L132 当前写失败不删文件）；收紧 `decrypt_with` 长度校验含 16B tag（当前 L64 仅 `<= PREFIX + NONCE_LEN`）；Unix `config_dir`/`state_dir` 在 `ensure_dir` 设 `0o700`；过滤空 `APPDATA` 及非绝对路径 `XDG_*`（当前 `base_dir` L23-L39 仅 Unix 过滤空值、不校验绝对路径，Windows 用 `var_os` 非空即用）。
   - `paths.rs` 新增 `#[cfg(test)] static TEST_ROOT: OnceLock<PathBuf>` 彻底取代多线程 `std::env::set_var`（`test_support.rs:26-29` 当前仍 `set_var`）；修复 `config.rs:544-569` 单测在 scratch 目录下仍直接 `remove_dir_all(&dir)` 的风险与 `accounts.rs:228` 改调 `ensure_with`（当前 `ensure` L18 已调用 `ensure_with`，需核对测试路径）。
5. **[model.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/model.rs)**、**[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/mod.rs)** & **[update.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/update.rs)**
   - 所有浮点字符串解析（`deserialize_number`/`deserialize_optional_number` L289-L325）加 `.trim()` 与 `.is_finite()`；`QuotaWindow`（L130-L172）防 `NaN` 与负 `reset_in_sec`。
   - 增强 `sanitize_message`（`platforms/mod.rs:74-82`，当前只折空白+截 120 字）与新增 `redact_secrets` 脱敏 API Key / `Bearer` / `sk-` / 代理 `user:pass@` 并覆盖所有业务错误；新增 `clean_header_token` 滤除控制字符。
   - 修正 `update::is_newer`（L56-L79 当前 `split(['.', '-', '+'])` 后 `map_while(parse)` 会让 `2.1.3-rc1` 与 `2.1.3` 等价、且 `+build` 不参与比较）SemVer 预发布与 `+build` 比较逻辑，响应体限 64 KiB（当前 `.json()` 无限制），`User-Agent` 带 `VERSION`（当前 L101 用 `APP_NAME`）。

---

### Phase 3：消除高频性能风暴、并发轮询与网络防御

1. **终结 `open_db()` 连接风暴与补全索引**（[storage.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/storage.rs#L61-L228)）
   - 引入 `PRAGMA user_version = 1`：常规建连先设 `busy_timeout(5000)` 并读 `user_version`，已初始化直接返回（跳过重复 DDL、PRAGMA 与全表 `UPDATE`）；未初始化再走 `MIGRATION` 串行锁（当前 L62-L63 所有连接都串行）完成建表/迁移/一次性负余额修复（L171/L176 的 `UPDATE ... WHERE account_id = ''` 每次建连都执行）。
   - 补充 `idx_subscription_history_timestamp (timestamp)` 与 `idx_balance_history_account_currency_timestamp (account_id, currency, timestamp)`（现有索引仅 L91/L96/L182/L188/L194/L202 六个）。
   - 新增 `configured_secret_keys()` 与 `read_all_secrets()`（**当前均不存在**）消除小工具每 2 秒 `N` 次 AES 解密与设置页 `O(N^2)` 解密；`crypto.rs` 按 `(path, modified, len)` 缓存密钥。
2. **HTTP 客户端复用、平台客户端修复、限量并发轮询与历史算法**（[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/mod.rs)、[monitor.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/monitor.rs)、[history.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/history.rs)）
   - 按 `http_proxy` 缓存 `reqwest::blocking::Client`（**严守 `aws-lc-rs` 后量子 TLS**；当前 `http_client` `mod.rs:20-31` 每次新建），补 `connect_timeout(5s)` 与 `read_limited_text`（JSON 1 MiB / HTML 4 MiB）。
   - 修复 [status.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/status.rs#L137-L171) `decode_rsc_payload` 中 `push([...])` 跨标签错位（当前按 `rest.find('"')` 取字符串、未校验括号结构）；[minimax.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/minimax.rs#L64-L80) 重试循环用 `std::thread::sleep` 不可取消、`worth_another_try`（L123-L127）靠错误串匹配状态码，改强类型重试与可取消等待；[glm.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/glm.rs#L91-L104) 当前 `if !matches!(code, 0 | 200) && !success` 在 `code=500 && success=true` 时不报错（应 `code` 与 `success` 任一失败即错）；[kimi.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/kimi.rs#L62) / [stepfun.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/stepfun.rs#L47) 当前无 `max(0)` 负桶钳制，统一钳制。
   - `monitor.rs` 用 `std::thread::scope` 限量最多 4 并发拉取网络，主轮询线程单连接汇总写库并更新 `Arc<Snapshot>` + `revision: u64`；加入 `Condvar` 取消信号防止退出卡死（当前 `poll_once` 无取消，网络超时 10s 会拖住停机）；合并重复 `Refresh`（`Command::Refresh` L279-282 只清 `backoff.retry_at`，`RefreshSubscriptions` L284 未清）；`Command::Test`（L273-277）基于 `next_poll` 不推迟定时；`today_spend`/`package_day_spend` 复用已拉取数据免二次查库（当前 `poll_once` L354-L356 在发布后再次查询数据库）。
   - `history.rs`：修复 Rule 3（L232-L250）保留平盘后首段有效消耗；容错时钟回拨与损坏行；`window_rate`（L396-L424）补 `>= 300s` 跨度门槛与 `> 1.0%` 重置抗抖（当前仅 `hours > 0.0` 且无重置阈值）；`daily_usage`（L436-L457）改日内正增量累加修复续费日漏算（当前取每日最后读数求差、遇下降直接跳过整天）；`history_csv`（L520-L534）单缓冲流式写出并补 `'\r'` 转义（`csv_escape` L536 当前只查 `,`/`"`/`\n`）。
3. **`widget_api` 安全防护与快照级缓存**（[widget_api.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/widget_api.rs#L380-L591)）
   - 服务端 `request_line`（L478-L498）当前按 64 行读但无单行/总量限制、不校验 `Host`、`serve_one` 单线程串行；改为读限 8 KiB + 整次请求总 `deadline` + 校验 `Host` 仅回环/空 + 限量最多 4 并发防慢连接阻塞；客户端 `get()`（L556-L584）补 `set_write_timeout` + 读限 1 MiB；`/check` 加 5 秒冷却防抖。
   - 按 `(snapshot_revision, config_mtime, days)` 缓存序列化 JSON，命中时 0 次 SQLite 查询（当前 `current()` L470-L474 每次请求都 `snapshot()` + `AppConfig::load()` + 全量查询/序列化）。
4. **前端渲染降耗、后台任务化与图标字体优化**
   - [widget/mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/mod.rs#L349-L382) & [widget/client.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/client.rs#L26-L50)：`follow_config`（当前每 500ms 心跳都 `AppConfig::load()`，`mod.rs:710,717`）改 2 秒节流 + `(mtime, len)` 过滤，并保留 `widget_enabled`/主题/语言/置顶状态迁移与自身写盘后的缓存刷新；`pressed()` 的 `pin`/`opacity`/`theme` 分支写盘后补 `self.config = config`（仅 `close` 已同步，`mod.rs:540`）；`LinkState.payload`（`client.rs:30`，当前 `Option<Payload>` 在 `state()`/`ui()` 每帧两次深拷贝）改 `Option<Arc<Payload>>`；`Link::start`（`client.rs:54`）接收 `egui::Context` 或唤醒回调，数据到达后主动 `ctx.request_repaint()`，兜底心跳由 500ms（`mod.rs:710`）放宽至 2 秒。
   - [app.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/app.rs)：注册 `Monitor` 推送唤醒（`dsmon-core` 不依赖 egui，`Monitor` 无回调字段，需在核心层加回调 trait/channel，覆盖 `monitor.rs:326-328,373-396,550-555,558-562,732-745` 全部快照写入点）、`logic`/`ui` 共享单份 `Arc<Snapshot>`（当前 `Arc<Mutex<Snapshot>>` 每次 `snapshot()` 完整 clone，`monitor.rs:131,156-161,192-197`；`app.rs:699,754` 各一份）、新增 `revision: u64` 仅变化时重建托盘与跑告警（当前无 `revision`；托盘靠 `tray/mod.rs:265-280` 的 `Status`/`IconTheme` 相等去重，告警靠 `notify/mod.rs:90-97` 的 `last_check` 去重；引入后需同时处理配置/语言/`icon_colors` 变化仍须刷新托盘，并保留 `notify/mod.rs:959-1186` 现有测试语义）、`follow_widget_setting`（`app.rs:525-537`，已有 2 秒节流但到点仍完整 `load()`）与 `dsmon_core::storage::database_size()`（`storage.rs:468-478`，调用点 `views/settings.rs:739`，当前每帧 stat 主库与 `-wal`）先查 `mtime`/缓存（`database_size` 缓存需在 `clear_older_than`/备份/导入/轮询写入后失效）；`clear_old_data`（`600-615`）/`backup_now`（`660-666`）/`import_from_legacy`（`618-657`）/`export_history`（`678-687`）迁至后台线程经 channel 回传，主线程再更新 `notice` 并补 `reload_history()`/`subscriptions.reload()`；`views/history.rs`（当前无 `reload()`，`State` 仅 `records`/`currencies` L27-39，加载在 `app.rs:278-302`，每帧 `summarize_history`/`status_band`/`hover_text` L337/L178-181/L292）需新增 `reload()` 或缓存字段并惰性化 `hover_text`（L301-315）；`views/subscriptions.rs` 在现有 `State::reload()`（L55-72）缓存 `daily_usage`/series 等派生计算（L424-449）。
   - [icon.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/icon.rs) & [fonts.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/fonts.rs)：`draw_label()`（`icon.rs:211`）用 `OnceLock<FontRef<'static>>` 缓存字体解析；修 `measure()`（`icon.rs:295`，`previous.unwrap_or(glyph_id)` 造成首字符自 kerning；`draw_label()` L250-252 已避免）与 `badge()`（`icon.rs:132-141` 对透明底像素混合后强制 `alpha=255` 产生黑边）；5-pass 伪加粗（`icon.rs:237-244,256-282`）改覆盖率单次合成（联动调整 `icon.rs:543-582` 断言与 `587-634` 边界约束）；`icon_label`（`icon.rs:48-50`）改整数十分位并保持 `icon.rs:473-500` 的截断语义；`render()`（`icon.rs:148`）`size` 改 `.clamp(8, 512)`；`tray/linux.rs`（实际路径 `dsmon-ui/src/tray/linux.rs:80-93`，非 `dsmon-core`）与 `widget/tray.rs:159-168` 缓存渲染像素，另 `dsmon-ui/src/tray/windows.rs:64-81` 同样每次 `draw` 重新渲染、启动时 `window_icon()` 被调用两次（`app.rs:49,209`、`widget/mod.rs:51,111`）；`fonts.rs:45-51` 将 `Monospace` 改为尾部 fallback 恢复等宽对齐、两处私有 `FONT_BYTES`/`DIGITS_FONT` 统一导出为 `dsmon_core::icon::DIGITS_FONT` 复用、Linux `fc-match`（`fonts.rs:67`）参数加 `:scalable=true`（即 `sans-serif:lang=zh-cn:scalable=true`）。

---

### Phase 4A：告警引擎与跨平台桌面集成修复

1. **多账户告警引擎与串行派发**（[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/notify/mod.rs)、[windows.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/notify/windows.rs)、[linux.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/notify/linux.rs)）
   - 各告警检查改为返回 `Vec<Message>`（或同类型合并汇总），根除 `package_low_reported` 永久吞告警（`notify/mod.rs:439-486` 只保留一条 `message` 并把全部账户写入 `reported`）与 `always` 模式饿死（L406-L411 `low.first()` 只报一个）；`brisk_reported_on`（L61 单个 `Option<NaiveDate>`）改为按账户 `BTreeMap<String, NaiveDate>` 且成功后更新。
   - `service_status_message`（L135-L174）遇 `"unknown"` 直接返回 `None` 不覆写最后已知状态（当前 L143 `self.service_status.replace(status.to_owned())?` 先覆写再判断）；统一尊重单账户 `alert_enabled`（`package_low_message` L439 已有，`state_of`/`status` 等需核对）。
   - 引入单常驻后台通知 worker + 有界 `sync_channel(16)`（当前 `notify::send` L39-L45 每条消息 `thread::spawn`；Linux 复用 `zbus` 连接失败重连；Windows 串行发气泡防覆盖）；重写 `write_wide`（`notify/windows.rs:103-109` 当前按 `Vec<u16>` 截断可能切在代理对中间）按 `char` + `len_utf16()` 永不切断 Emoji 代理对；缓存 `CACHED_ICON_ID: AtomicU32`（**当前不存在**，现每次失败调 `icon_number` 反查）；`tray::windows::TrayHandle` 实现 `Drop` 清空 `ICON_WINDOW`（`notify/windows.rs:34`）与事件回调；Windows Tooltip 截断至 127 码元并记错误日志。
2. **单实例、自启与窗口集成**（[instance.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/instance.rs)、[autostart.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/autostart.rs)、[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/tray/mod.rs)、[linux.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/tray/linux.rs)、[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/mod.rs)、[tray.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/tray.rs)、[app.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/app.rs)）
   - Windows `instance` 将 `SetEvent` 迁至 `ask_to_show` 遵守 `quiet`（当前 `claim` L206-L217 在二次实例路径直接 `SetEvent(event)` 后 `CloseHandle`，未传 `quiet`）、修复 `CloseHandle(event)` 泄漏与 `GetLastError()` 跨临时 `Vec` 析构（L204 `wide(names.mutex).as_ptr()` 临时 `Vec` 已析构后调用）、`Claim`（L183-L186）实现优雅退出 `Drop`。
   - 修复 `autostart.rs` Windows `remove`（L226-L246）吞错（`RegDeleteValueW` 返回值被丢弃，`RegOpenKeyExW` 失败直接 `Ok(())`）；`entry`（L275）`status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND` 逻辑反了（不存在是正常，应仅 `ERROR_SUCCESS` 继续、`ERROR_FILE_NOT_FOUND` 返回 `None`、其余报错）；Linux `.desktop` `Exec` 补规范转义与换行符拒绝。
   - `tray/mod.rs::state_of`（L158-L190）当前只按传入单账户 `low_line` 判低余额，改为覆盖全部启告警 Payg 账户；`tray/linux.rs` 检 `update()` 失效并低频查 `StatusNotifierWatcher` 实现真实 `is_registered()`（当前 L150-L152 恒返回 `true`）；`widget/tray.rs` Windows 切语言（`tray.rs:202,264`）当前只更新 toggle 文案，需同步更新 `open`/`quit`/Tooltip；补齐非 Linux/Windows no-op fallback。
   - `widget/mod.rs`：隐藏/最小化不写 `widget_pos` 且不调 `lock_width`（当前 `remember_window` L380-L435 无隐藏判断，`logic` L718 无条件 `lock_width`）；过滤 `< -10000` 坐标并对启动恢复位置（L176）做显示器范围兜底；`viewport()` 宽度恒取 preset、`lock_width`（L488-L500）容差放宽至 `1.5`；隐藏恢复重设 `taskbar_tries = 0`；`open_application()`（L547-L549）失败写日志并展示提示（当前 `let _ =` 吞掉）。
   - `app.rs`：Windows `open_url`（L1152-L1160）当前 `cmd /C start "" url`，改 `ShellExecuteW`（仅放行 `https://`，消除 `cmd` 黑窗与注入）；`DSMON_NATIVE_WAYLAND`（L1135）当前 `is_some()` 判断，改显式判 `"1" | "true"`；缓存 `window_icon()`（L49/L209 各调一次）与 `Palette`；[theme.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/theme.rs#L380-L390) 阈值由 `0.03928` 校准 `0.04045`。

---

### Phase 4B：桌面小工具高信息密度版式重排（决策 D2 + D6 + D7）

> **目标**：在不增加后端契约字段、保持 `standard (380px)` / `compact (320px)` 两档预设的前提下，通过横向结构化配对与单行内联表格风，将纵向高度压缩 **42%~48%**（同屏 5 张卡由 ~695px 降至 ~362px），彻底消灭右侧大面积留白与 5 周热力图右侧黑洞。

#### 高密排布线框（标准宽 `380px`，内容可用宽 `340px`）

```text
┌────────────────────────────────────────────────────────┐  ← 圆角14, PADDING=10, HEADER=28
│ ⊞ token 用量                          ☀ ● ⟳ 📌 ⚙ ✕    │
├────────────────────────────────────────────────────────┤
│ ┌────────────────────────────────────────────────────┐ │  ← 余额卡 (~92px，原 ~175px，省 47%)
│ │ DeepSeek  ● 正常                           [7d]    │ │    行1：标题 + 内联状态 + 首卡范围胶囊
│ │ 32.70 CNY            今日 12.50 · 0.42/h · 余12d3h │ │    行2：左主余额(19px) + 右双行/紧凑副指标
│ │ ╭──────╮                                ╭──╮       │ │    行3：迷你趋势折线 (高 24px，可关)
│ │ ╯      ╰────────────────────────────────╯  ╰────── │ │
│ └────────────────────────────────────────────────────┘ │
│ ┌────────────────────────────────────────────────────┐ │  ← 套餐卡 (~60px/2窗，原 ~125px，省 52%)
│ │ Command Code                                       │ │    行1：标题 + 右侧内联服务状态(MiniMax)
│ │ 本周  ████████████████░░░   86%  2d 1h             │ │    方案α：每窗严格1行，定宽对齐+hover详单
│ │ 5h    █████████████████░░   90%  3h 56m            │ │
│ └────────────────────────────────────────────────────┘ │
│ ┌────────────────────────────────────────────────────┐ │  ← 4窗套餐如CodeArts (~96px，原 ~195px)
│ │ CodeArts                                           │ │
│ │ 总计  ████████░░░░░░░░░░░   42%                    │ │    无倒计时时自动把宽度让给进度条
│ │ 基础  █████████████░░░░░░   68%                    │ │
│ │ 按量  ███░░░░░░░░░░░░░░░░   15%                    │ │
│ │ 赠送  █████████████████░░   90%                    │ │
│ └────────────────────────────────────────────────────┘ │
│ ┌────────────────────────────────────────────────────┐ │  ← 活动卡 (~82px，原 ~145px，省 43%)
│ │ 额度活动 · 近35天                 一 二 三 四 五 六 日 │ │    左栏：标题+紧凑标签+活跃/峰值统计
│ │ [全部] [Command] [CodeArts]       ▪ ▪ ◼ ▪ ◼ ▪ ◼    │ │    右栏：7列(一~日)×5行(近5周)热力图
│ │                                   ▪ ◼ ◼ ◼ ▪ ▪ ◼    │ │    悬停单格浮层提示精确日期与用量
│ │ 活跃 18/35d · 峰值 09-14          ◼ ◼ ▪ ▪ ◼ ◼ ◼    │ │
│ └────────────────────────────────────────────────────┘ │
├────────────────────────────────────────────────────────┤  ← FOOTER=22
│ ● 已连接                                  上次 10:42   │
└────────────────────────────────────────────────────────┘
```

#### 逐文件精确改造点
1. **[mod.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/mod.rs)** — 壳层瘦身与折叠态汇总
   - 常量调整（当前 L25-L39：`PADDING=14.0`、`HEADER=34.0`、`FOOTER=26.0`）：`PADDING → 10.0`、`HEADER → 28.0`、`FOOTER → 22.0`、面板 `CornerRadius::same(14)`（当前 L746 为 16）；保持 `STANDARD = [380.0, 600.0]`、`COMPACT = [320.0, 330.0]`、`EDGE = 8.0`、`CORNER = 18.0` 与标题栏 `Sense::hover()` 防重叠约束不变。
   - `header()`（L797 起）：6 枚标题栏图标按钮当前 `22×24` / 步进 `26.0`（L839-L843），调整为 `20×22` / 步进 `23.0`（整排 `138px`，紧凑宽度下标题依然宽松）。
   - `body()` 折叠组标题（L1008-L1027，`group.len() > 1`）：折叠态当前只显示箭头+名称+数量，在右侧补汇总信息——Payg 账户同币种合计（如 `合计 85.40 CNY`），Package 账户展示最高已用百分比（如 `最高 86%`）。
   - `footer()`（L1079 起）：宽 `< 340px` 当前已隐藏冗余中栏（L1136），保留连接点与紧凑时间即可，核对与新高度/内边距协调。
2. **[cards.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/cards.rs)** — 高密卡片实现
   - `card()`（L54-L73）：当前 `CornerRadius::same(12)`、`Margin::same(12)`、卡间距 `8.0`，改为 `CornerRadius::same(10)`、`Margin::symmetric(10, 8)`、卡间距 `6.0`，补充 1px 极淡描边（暗色白 8% `alpha=20` / 亮色黑 8% `alpha=20`）确保紧凑排列下卡片层次分明。
   - `balance_card()`（L82 起，~92px / 无曲线 ~64px）：
     - 行 1：标题（`12.5px` 粗）+ 若有 `service_status` 直接内联 `status_dot` + 短状态文案（当前 L209-L212 为底部独立状态行，取消）+ 右侧紧凑 `[7d]` 范围胶囊（高 `18px`，仅首卡）；
     - 行 2：左侧主余额（`19px DIGITS_FAMILY` + `10px` 币种），右侧右对齐双小行（上小行：今日消耗，有值才显；下小行：`hourly_rate /h · 余 busy_hours_left`，无速率显示 `not_enough_data`）；宽 `< 340px` 紧凑模式自动精简标签防撞车；
     - 行 3（`look.show_trend`，L216）：迷你余额折线（`CURVE_HEIGHT` 高度 `24px`）。
   - `subscription()`（L225 起，**方案 α：单行内联表格风**，2 窗 ~60px / 4 窗 ~96px）：
     - 行 1：标题（`12.5px` 粗）+ 右侧内联 `service_status`（如 MiniMax，当前 L296-L299 为底部整行）；
     - 窗口循环：每窗口 1 行（行高 ~`18px`、行距 `4px`）：左定宽短标签（`44px`）+ 中间圆角 `5px` 进度条（动态填满剩余宽，按 `usage_percent` 和 `usage_color` 绘制）+ 右定宽百分比（`36px`，右对齐 `12px DIGITS_FAMILY`）+ 右定宽倒计时（仅当 `reset_in_sec > 0` 显示，`46px` 右对齐 `9.5px` 次要色，省略“重置”词；无倒计时如 CodeArts 则把宽度让给进度条）；整行 hover 浮层显示完整窗口名、已用/剩余百分比与完整重置信息。
   - `activity_card()`（L310 起，**左右分栏 + 5 周热力图**，~82px）：
     - 左侧弹性区（标准宽 ~`230px` / 紧凑宽 ~`185px`）：顶行 `额度活动` + `近35天`；中间 `horizontal_wrapped` 紧凑胶囊标签（高 `18px`、内边距 `12px`）；底行展示客户端基于 `days` 算出的微统计 `活跃 X/35d · 峰值 MM-DD`（零契约改动）；
     - 右侧右对齐区：嵌入 `charts::activity_grid` 的 7 列×5 行紧凑热力图；单平台分支直接借用 `&plan.daily`（不克隆 `Vec`，当前 L357-L362 对单平台已是 `clone()`）。
3. **[charts.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/widget/charts.rs)** — 7 列 × 5 行热力图与单遍解析
   - `CURVE_HEIGHT`: `34.0 → 24.0`（L14）。
   - `activity_grid(ui, palette, days)`（L73 起，当前 `WEEKS=12`/`CELL=10.0`/`GAP=3.0`，无 `compact` 参数）改为 **7 列（周一..周日）× 5 行（近 5 周，底行本周）**；签名可加 `compact: bool`，标准宽 `CELL = 10.0, GAP = 3.0`（宽 `88px × 62px`），紧凑宽 `< 340px` 取 `CELL = 9.0, GAP = 2.5`（宽 `78px × 55px`）。
   - 使用栈数组 `[Option<(NaiveDate, f64)>; 35]` 单遍解析 `days` 落槽，彻底消除每帧 2,520 次日期解析（当前 L85-L90 对每个格子 `days.iter().find` + `parse_from_str`）；按指针位置精准命中单格并提供悬停 tooltip（显示具体日期与当日用量）；移除 `let _ = palette.text_primary;`（L109）。
4. **[i18n.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/i18n.rs)** — 紧凑短标签双语键
   - 新增中英对称短窗口键（如 `widget_win_5h` / `widget_win_weekly` / `widget_win_monthly` / `widget_win_total` / `widget_win_basic` / `widget_win_on_demand` / `widget_win_bonus`）、活动卡微统计静态标签键与折叠合计键，并全部纳入 `USED_KEYS` 覆盖测试（当前 `USED_KEYS` 186 项，L595；`window_label_key` 现有键 `window_5h`/`window_weekly`/`window_monthly`/`window_total`/`window_basic`/`window_on_demand`/`window_bonus` 见 `catalog.rs:204-215`，可作复用基础）。

---

### Phase 5：依赖治理、构建打包优化与 CI/CD 加固

> [!NOTE]
> **锁文件衔接提示**：CI 构建/测试命令全部带 `--locked`（`linux.yml:67,72`、`windows.yml:62,66`）。修改 `Cargo.toml`（移除 `ring`、新增直接依赖 `aws-lc-rs`）时必须同步更新 `Cargo.lock`（`aws-lc-rs 1.18.1` 已存在于当前锁文件 `Cargo.lock:444-451`，`dsmon-core` 锁条目 `Cargo.lock:910-923` 需把 `"ring"` 换成 `"aws-lc-rs"`）。**注意**：`Cargo.lock` 中 `ring 0.17.14`（`L3445`）仍经 `rustls-webpki` 依赖边存在（`L3550`），仅删除直接依赖不保证 `ring` 包从锁文件消失；需按实际解析结果同步，或经主人确认放行单次不编译代码的离线依赖解析命令刷新 `Cargo.lock`，不要手改制造不一致。

1. **Workspace 依赖与 Release 优化（决策 D3）**（[Cargo.toml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/Cargo.toml)、[Cargo.toml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/Cargo.toml)、[Cargo.toml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/Cargo.toml)、[crypto.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/crypto.rs)、[codearts.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/platforms/codearts.rs)、[accounts.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-core/src/accounts.rs#L144-L148)）
   - 根 `Cargo.toml` 增加 `[profile.release]`（`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`）与 `[workspace.lints]`（`unsafe_op_in_unsafe_fn` 放 `[workspace.lints.rust]`，`dbg_macro`/`todo` 放 `[workspace.lints.clippy]`），并在两个成员 crate 加 `[lints] workspace = true` 才生效。
   - 移除 `ring`，在根 `[workspace.dependencies]` 添加 `aws-lc-rs = "1"` 并在 `dsmon-core` 用 `.workspace = true`；将 `windows-sys` 收拢至 `[workspace.dependencies]`；移除 `dsmon-core` 未用的 `"Win32_Security"`；精确收口 `rustls` features（当前 `Cargo.toml:23` 未设 `default-features = false`，收口时保留 `prefer-post-quantum`/`aws_lc_rs` 以及 reqwest 需要的 `std`/`tls12`，勿破坏 `reqwest` 的 `rustls-tls-webpki-roots-no-provider`）。
   - `crypto.rs`（L11-12/L35-47/L68-80/L112-116）、`codearts.rs`（L18-19/L141-148）与 **`accounts.rs:144-148`（`random_id()` 也用 `ring::rand`，原计划遗漏）** 切换 import 至 `aws_lc_rs`，补充旧 `ring` 密文硬编码测试向量验证 `DSBM1` 100% 字节级兼容（当前 `crypto.rs:172-223` 无固定向量且 `encrypt_with` nonce 随机，需提供固定 key/nonce 测试路径；`codearts.rs:245-259` 已有 RFC 4231/空 payload 向量可保留）。
2. **Linux & Windows 打包与资源升级**（[build-packages.sh](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/packaging/build-packages.sh)、[build.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/build.rs)、[app.manifest](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/app.manifest)、[product.wxs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/packaging/windows/product.wxs)、[widget.wxs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/packaging/windows/widget.wxs)）
   - `build-packages.sh`：OpenGL/EGL（`libgl1, libegl1` / `mesa-libGL, mesa-libEGL`）改强依赖，并把硬依赖中的 `libvulkan1` / `vulkan-loader`（L185-186）降级 `Recommends`（`mesa-vulkan-drivers` 在 L110/L153 已是 Recommends）；修 `dash` trap（L45 仅 `EXIT`，改 `EXIT INT TERM`）、`dirname`（L41，明确改纯 POSIX 参数展开或说明要修的边界）、缺失打包工具非零退出（L97-100/L125-128 当前 `return 0`）、`.deb` `Installed-Size` 与小工具包 `Suggests`。
   - 合并 `assets/DeepSeekBalanceMonitor.manifest`（`PerMonitorV2` + Win10/11 兼容，当前是已跟踪孤儿文件）至 `dsmon-ui/app.manifest`（当前 L22-23 为 `system` 粒度，无 compatibility 节点；assemblyIdentity 版本 `1.2.5.0` 可顺手同步）并删除旧孤儿文件；`build.rs` 补 `VERSIONINFO`、拆 `/fo` 参数（L57 拼接写法）、改 `cargo:rustc-link-arg-bin=`（L32/L34/L65 为复数 `bins`）为 `dsmon2` 与 `dsmon2-widget` 分别生成资源（不能共用一个 `app.res`，并保留 L28-36 交叉编译分支）。
   - `product.wxs`/`widget.wxs`：`StartMenuEntry` 统一改为 `Root="HKLM"`（`product.wxs:54`、`widget.wxs:59` 当前 `HKCU`）匹配 `Scope="perMachine"`，同步更新 `product.wxs:44-45` 的 per-user 注释（**永久锁定既有 UpgradeCode 与 Component GUID 不改**）。
3. **CI/CD 提速与安全门禁**（[linux.yml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/.github/workflows/linux.yml)、[windows.yml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/.github/workflows/windows.yml)、[rust-toolchain.toml](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/rust-toolchain.toml)）
   - `rust-toolchain.toml` 加 `clippy`（同步补 workflow 中 `rustup ... --component rustfmt`：`windows.yml:52`、`linux.yml:59-60`）；两 workflow 接入 `Swatinem/rust-cache`、抽取独立 `check` job（`fmt` + `clippy -D warnings`）、`build` job 降权 `contents: read`（保留 Windows 签名所需 `id-token: write`/`actions: read`，`windows.yml:28-31`、`linux.yml:43-44`）、第三方 Action 固定 40 位 SHA、`pull_request.paths` 补 `rust-toolchain.toml`（`windows.yml:15-22`、`linux.yml:15-22`）、删除 `publish` job 多余 `checkout`（`windows.yml:309-310`、`linux.yml:130-131`）、Tag 发布增加与 `Cargo.toml` 版本一致性校验、`linux.yml` 增加 `GLIBC <= 2.36` 断言（当前 L74-80 仅打印最高符号）。

---

### Phase 6：模块化重构、体验打磨与文档/卫生同步

1. **超大文件按职责拆分（对外 API 不变）**
   - `storage.rs`（1428 行）→ `storage/{mod,db,balance,subscription,secrets,legacy,backup,log}.rs`；
   - `widget/mod.rs`（1303 行）→ 拆 `widget/{window,chrome}.rs`，合并 `cards.rs` 重复 banner/按钮绘制；
   - `app.rs`（1160 行）→ 拆 `app/{actions,platform}.rs`；抽 `AccountConfig::effective_balance_threshold`；
   - `notify/mod.rs`（1204 行）→ 拆 `notify/{watch,format}.rs`，将 `format_busy_hours`（当前 `views/status.rs:458`，`notify/mod.rs:347` 与 `widget/cards.rs:628` 反向调用）上移解除对 `views::status` 的反向依赖；
   - `platforms/*.rs` 抽公共 `get_json_bearer` 减少样板重复（`command_code`/`minimax`/`opencode_go`/`glm` 等均含 `Bearer` 请求样板）；`demo.rs` 改事务初始化（`prepare` L35-L75 当前直接 `DROP`/`CREATE`/逐条 `INSERT`）并修数值自洽。
2. **多语言与视图体验完善**
   - [i18n.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/i18n.rs)：翻译表约 251 键、`USED_KEYS`（L595）186 键，清理约 60 个未覆盖死键（需先排除 `status_text` 等 i18n 内部动态引用，精确清单以脚本统计为准）与 L551 孤立注释（`/// A start with one of the four service states, for the tests.` 悬空在 `clear_button` 上方）；补全 4 个托盘键测试覆盖（`quit`/`open_window`/`view_balance`/`settings` 当前不在 `USED_KEYS`）；改单处配对宏避免中英漂移。
   - [settings.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/settings.rs)：窄屏两行紧凑排版（适配 514px 防按钮裁切）；订阅账户隐藏 `monthly_budget`（L417 当前所有账户都显示）且 `alert_threshold` 限 `0..=100%`；拆分 Payg/Package `new_key`（L65/L478 当前共用）；`alert_mode` 接双语（L641-L646 当前直接显示 `mode` 原串）；`data_card` 拆独立标题键（L712/L718 当前标题与行标签都用 `retention_label`）；`notice` 区分成功/错误配色置固定可见位（L138-L143 当前单一配色）；「测试」按钮加加载态且不被 `"待保存"` 遮盖；代理开关补 URL 校验（L602-L607 当前仅 `proxy_enabled` + 文本框）。
   - [history.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/history.rs) & [status.rs](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/dsmon-ui/src/views/status.rs)：历史图 X 轴改日期时间、多币种 `"All"` 分线/分摘要（当前 L183 单条 `Line`、L199 formatter 单一序列）；`status.rs` 同平台账户 `> 2` 启 `ScrollArea`（当前无 `ScrollArea`）；预算剩余时间改按剩余小时；错误文案 `.truncate()` + `.on_hover_text()`（`status.rs:408-410` 已有，核对覆盖面）。
3. **文档同步与仓库卫生**
   - 补全 [README.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/README.md) / [README_zh.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/README_zh.md)：CodeArts 说明已在 2.4.2 段落存在（`README.md:14-18`、`README_zh.md:12-14`），需同步的是依赖行（`README.md:96`、`README_zh.md:80` 当前写“XWayland 与 Vulkan 为必需”，与 Phase 5 的 OpenGL/EGL 强依赖、Vulkan 可选不一致）；
   - 同步更新 [INTERFACES.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/INTERFACES.md)、[WIDGET.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/WIDGET.md)（同步高密排布、单行内联窗口、左右分栏 7×5 热力图与 `ResizeDirection::South`；当前 `WIDGET.md:340,569` 仍描述 12 列热力图）、[GAPS.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/GAPS.md)、[CODE_SIGNING.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/CODE_SIGNING.md)、[PLATFORM_PORTING.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/docs/PLATFORM_PORTING.md)、[CONTRIBUTING.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/CONTRIBUTING.md) 与 [AGENTS.md](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/AGENTS.md)；
   - [.gitignore](file:///home/zemi/MyDev/DeepSeekBalanceMonitor/.gitignore) 补 `.agents/`（当前无该条目，`.agents/` 为空且未跟踪未忽略）；确认无外链后清理孤儿 `assets/promo-poster.png`（已 git 跟踪，仓库内无引用）与本地未跟踪遗留目录 `src/`、`tests/`（仅 `__pycache__/*.pyc`，已被 `.gitignore` 忽略）。

---

## 四、⚠️ RISK AUDIT / 风险审计报告

> [!CAUTION]
> 本计划为跨全仓库 6 阶段综合优化（含桌面小工具高密版式重排），涉及修改依赖清单（`ring` → `aws-lc-rs`）、加密/存储迁移层、Windows MSI/Manifest、CI 签名工作流以及超过 5 个文件，属于高风险变更，须逐阶段经 CI 验证推进。

- **拟执行操作**：按 Phase 1 → Phase 6 分批实施 Bug 修复、安全与持久化加固、性能优化、告警与跨平台集成、桌面小工具高信息密度重排、依赖/打包/CI 升级及模块化重构；本机仅执行 `cargo fmt --all --check`。
- **受影响范围**：`dsmon-core/src/**`、`dsmon-ui/src/**`、`Cargo.toml`、`Cargo.lock`、`dsmon-core/Cargo.toml`、`dsmon-ui/Cargo.toml`、`rust-toolchain.toml`、`packaging/**`、`.github/workflows/**`、`docs/**`、`README*.md`。
- **风险等级**：🔴 高风险。
- **潜在后果**：
  1. 本机不运行编译，跨平台条件编译（尤其是 `#[cfg(windows)]`）若出现微小类型/feature 偏差，将在推送到 GitHub Actions 后暴露；
  2. Phase 4B 缩减 `PADDING`/`HEADER` 时须确保 8pt 移动边带与 18pt 底角热区不被卡片内部交互遮挡或反抢按钮点击；
  3. Phase 5 修改依赖清单后，若 `Cargo.lock` 未同步会导致 CI `--locked` 失败；
  4. Phase 2/3 存储迁移版本号及 Phase 5 `PerMonitorV2` manifest / WiX `HKLM` KeyPath 改动若边界遗漏，可能影响老用户升级体验。
- **回滚方案**：
  - 每个 Phase（含 `4A`/`4B`）拆为聚焦原子 Commit，先推开发分支过 GitHub Actions（`linux.yml` + `windows.yml`）全绿再推进下一阶段；
  - 任一阶段异常可直接 `git revert <commit>` 或 `git checkout -- <files>` 精准撤回；保留 `DSBM1` 硬编码兼容测试向量与 WiX 永久固定 GUID。

---

## 五、Re-plan 触发条件

1. GitHub Actions 报出非预期的 Windows API 签名冲突、WiX ICE 校验错误或 `PerMonitorV2` 多屏缩放回归；
2. Phase 4B 实机预览发现极窄窗口（`280~320px`）下英文/中文短标签出现文字截断或按钮热区冲突；
3. Phase 5 替换 `ring` → `aws-lc-rs` 时 `Cargo.lock` 同步与 CI `--locked` 发生冲突；
4. Phase 3 引入 `PRAGMA user_version` 或载荷缓存后与既有迁移/多进程测试冲突；
5. 确认 `assets/promo-poster.png` 仍有外部直链引用（则跳过删除）。
