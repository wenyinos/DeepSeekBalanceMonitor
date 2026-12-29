# 更新日志

所有值得记录的变更均记录于此。

## Rust v2.5.1 (2026-12-29)

### 新增

- **Xiaomi MiMo**：新增按量余额（`mimo`，`sk-` Key，口径 `total_available - frozen_balance`）与
  Token Plan（`mimo_token_plan`，`tp-` Key，解析 `quota` 积分池与 UTC `period.end_at`），同步支持
  `tp-` 前缀令牌脱敏，区分 `401`（Key 类型不匹配）与 `403`（地区/风控）提示。
- **Kimi For Coding**：新增 `kimi_coding_cn` / `kimi_coding_global`（`api.kimi.com` /
  `api.kimi.ai` `/coding/v1/usages`），旧计数窗口优先并用 `usages.*_ratio` 补齐 `monthly` 与独立
  `monthly_code`（月编程）窗口。
- **StepFun Step Plan**：新增 `stepfun_plan_cn` / `stepfun_plan_global`
  （`api.stepfun.com` / `api.stepfun.ai` `/step_plan/v1/usage`），同时兼容 `coding`（`5h`/`weekly`）
  与 `token`（`credit_buckets`）双形态。
- **GLM 按量余额**：新增 `glm_payg_cn` / `glm_payg_global`
  （`open.bigmodel.cn` / `api.z.ai` `/api/biz/account/query-customer-account-report`），优先取
  `availableBalance`，缺失回退 `balance`。
- **桌面小工具卡片拖动排序**：主窗口设置页「账户与凭据」新增紧凑的「桌面小工具卡片顺序」
  卡片，支持拖动左侧 6 点把手或点击右侧上下箭头按钮跨类别混排余额与订阅卡片；新增主程序自有
  配置字段 `widget_order`，桌面小工具改用仅合并**相邻**同平台账户的分组规则，严格保持自定义顺序。
- **平台目录与双语文案**：平台扩展至 **10 个家族、23 个条目**；主界面与桌面小工具同步新增
  `window_monthly_code` / `widget_win_monthly_code`（月编程 / 编程），`main_window` 与
  `primary_window` 优先级更新为 `total → monthly → monthly_code → weekly → 5h`。

### 修复

- **智谱 GLM Coding**：改按 `unit` 字段（`3=5h` / `6=weekly`）识别窗口，缺 `unit` 时优先将无
  `nextResetTime` 项归入 `5h` 再按时间升序兜底，解决周期末或乱序标反问题；大小写不敏感匹配
  `TOKENS_LIMIT` / `CREDIT_LIMIT` / `TIME_LIMIT`；默认发裸 Key + `Accept-Language: en-US,en`，
  仅 `401` 时回退 `Bearer` 重试一次；放宽缺 `code` 校验并提示无 Coding Plan 账户改用余额条目。
- **MiniMax**：`current_weekly_status == 3`（无周限额）跳过假周桶、`status == 2` 保留 100% 已用；
  百分比字段改为可选，避免字段缺失误算成 100% 已用；无 `general` 桶时跳过
  `video`/`speech`/`music`/`image` 媒体模型；Coding Plan 首选官方 `api.` 域名（`www.` 兜底）；
  `AskError::Api` 业务错误不再无效重试。
- **Command Code**：升级为 `/alpha/{whoami,billing/credits,billing/subscriptions,usage/summary}`
  4 步查询，移除硬编码 6 档价格表；月度总池纳入 `totalCost + monthlyCredits + purchasedCredits +
  freeCredits` 并使用真实 `currentPeriodEnd` 重置倒计时；兼容顶层与嵌套 `windowLimits` 及
  ISO 8601 / 数字 `resetAt`；订阅到期且零余额时标记为 100% 已用。
- **OpenCode Go**：保留首选 Console 微美分精确接口；公开回退切换至现行
  `/inference/go/v1/usage`（404 回退 `/zen/go/v1/usage`）并逐窗口防御式解析、区分 `401`/`403`；
  滚动窗口 `0%` 用量丢弃上游占位 `resetsAt`。
- **DeepSeek**：多币种账户存在正余额时过滤 `0` 余额空钱包，防止纯 USD 账号被 `CNY=0` 抢占托盘
  或误触发低余额告警；`parse_amount` 过滤 `NaN`/`inf`；`clean_api_key` 同步滤除控制字符。
- **订阅卡片与统计图**：对所有套餐统一隐藏上游未返回的窗口（不再仅限 CodeArts）；
  `State::reload` 按优先级自动回退到首个有历史记录的窗口，修复无周桶 MiniMax 及双形态
  StepFun/Kimi 图表空白；剩余积分与单位判定同步覆盖 `mimo_token_plan` 与 `stepfun_plan_*`；
  单数落单卡片固定占据双列左半栏不再横跨整行；倒计时列按实测像素宽度动态分配，修复
  `13d 23h 30m` 等长倒计时左侧数字被裁切的问题。

### 变更

- **OpenRouter**：`/api/v1/credits` 遇 `403` 自动回退 `GET /api/v1/key`，支持有限额普通推理
  Key 读取剩余额度（无限额 Key 给出清晰提示）；`401` 直接报错。
- **HTTP 客户端安全加固**：全部 10 个家族统一使用 `clean_header_token`、1 MiB
  `read_limited_text` 响应体上限与 `sanitize_message` 脱敏，新增统一 `json_f64` 与
  `parse_reset_seconds` 解析工具。

## Rust v2.5.0 (2026-12-29)

### 新增

- **统一矢量图标模块（`dsmon-ui/src/icons.rs`）**：主窗口全部导航项与操作按钮改用 `egui::Painter`
  自绘矢量小图标，替代 `×`、`☀`、`🌙` 等字符，彻底消除 Linux/Windows 字体缺字导致的方框。
- **设置页 3 步快速配置引导与官方控制台直达外链**：首次无密钥时自动展开分步引导卡（含 1.x 数据
  导入快捷跳转）；添加平台下拉行与已有账户行均提供外链图标按钮，一键打开官方控制台获取 API Key。
- **全订阅手动月度到期日（`billing_day`）与按套餐周期统计图**：每个订阅账户均可在订阅卡片标题栏
  及设置页独立设置每月到期/重置日（1–31，未设时优先按月度窗口重置倒计时推算）；历史按周期切分并补齐
  零消耗日（`cycle_usages`），支持在「本周期每日柱状图」与「各周期总用量对比柱状图」之间切换。

### 变更

- **主窗口整体高密度布局优化**：侧边栏收窄至 176 px 并配矢量图标、全宽日/夜切换按钮与底栏版本/
  更新提示；总览页增加顶部汇总刷新栏与自适应 1/2/3 列卡片（订阅卡展示多窗口进度条）；余额页在单账户
  下将状态卡与趋势摘要紧叠在余额卡右侧，并将天数/币种/账户筛选与导出整合进趋势图顶栏；设置页重组为
  3 个带图标分段标签（「账户与凭据」「通用与提醒」「数据与关于」），顶栏常驻保存/还原与未保存徽章，
  通用/数据页改为双栏紧凑排版，账户行独立为圆角子卡并换用清晰占位提示。
- **订阅页卡片合一缩小**：将额度进度条与内嵌周期柱状图合并进同一张紧凑卡片，移除下方独立统计图卡片。

### 修复

- **CodeArts 与 MiniMax 订阅统计图显示「读数不足」**：`subscriptions::State::reload` 不再写死
  查询 `"monthly"`，改用 `PlatformMeta::primary_window()`（CodeArts 查 `"total"`、MiniMax 查
  `"weekly"`、其余查 `"monthly"`）并拉取最多 180 天记录，且在订阅页收到新快照时自动刷新历史。

## Rust v2.4.7 (2026-12-28)

### 修复

- **凭据反馈**：新增账号时先与所有已保存及草稿中的密钥比对，重复的密钥直接在 AK/SK 输入框下
  拒绝并提示，不再先添加成「待保存」行、保存时才报错；设置页的各类提示从页面底部移到产生它的
  卡片内，账号删除按钮改用 `×`，不再依赖系统字体可能缺失的 `✕` 字形。
- **桌面小工具锁宽裁切**：面板外框与卡片统一在 `Frame::show` 内部按 `ui.available_width()`
  锁宽（同时计入 `inner_margin` 与 1 px 描边），滚动区限定最大宽度并在右侧预留 8 px 滚动条
  通道；卡片标题、余额卡消耗/速率行与分组标题统一启用截断，不再顶出右边界。
- **套餐窗口单行定宽分列**：每个额度窗口在固定行矩形内分列自绘并裁切——新增中英双语短标签
  （`widget_win_*`，悬停提示保留完整窗口名）、6 px 圆角进度条、右对齐百分比（完整容纳
  `93.34%` / `100%`）与可选重置倒计时。
- **活动卡标签与热力图重叠**：活动卡改为顶行标题 + 按实测像素宽度显式折行的账户标签，下方
  左栏放活跃天数/峰值与 5 格色阶图例，右栏放 7×5 热力图，彻底消除文字与热力图互压。
- **折叠箭头缺字与底栏拥挤**：同平台多账户的折叠按钮由 Unicode 符号（`▸`/`▾`）改为矢量自绘
  三角，避免缺字方块；底栏中栏仅在内宽 ≥ 380 px 时显示，标准（380 px）与紧凑（320 px）
  宽度下左右两端不再碰撞。

### 变更

- **发布工作流**：Windows 与 Linux 发布任务均写入完整的 Release 说明，无论哪一端先完成都
  能生成一致的发布页内容。
- **测试**：新增离屏布局回归测试（覆盖标准/紧凑锁宽与中/英双语下的零水平溢出验证）以及短窗口
  标签全覆盖单测。

## Rust v2.4.6 (2026-12-22)

### 变更

- **轮询并发**：余额与套餐账户的网络请求以最多 4 个线程并行执行，再在主轮询线程汇总写入；
  快照新增 `revision`，主窗口在 revision 变化时重建托盘并跑告警，轮询线程通过回调主动唤醒界面。
- **模块化**：`storage`、`widget`、`app`、`notify` 按职责拆分为多个源文件；`format_busy_hours`
  从 `views::status` 移到 `notify::format`，解除通知层对视图层的反向依赖；`demo` 表重建改为事务。
- **CI**：恢复 `clippy -D warnings` 严格门禁并修复全部现有警告，fmt + clippy 检查通过。

## Rust v2.4.5 (2026-12-22)

### 变更

- **数据正确性**：消耗速率按账户过滤，同平台多账户不再串账；多币种消耗按账户首选币种计算；
  CodeArts/MiniMax 的全部窗口都会写入历史；订阅轮询补算套餐日消耗。
- **持久化与安全**：配置改为唯一临时文件、`sync_all` 与 Windows 重试的原子写，写前按字段归属合并；
  备份先写临时目录再原子改名；恢复校验密钥长度、拒绝恢复回状态目录并支持失败回滚；
  订阅写入按传入时间戳去重并加事务；日志超过 2 MiB 自动轮转并转义换行。
- **性能与网络**：数据库用 `user_version` 跳过重复迁移；补充历史索引；HTTP 客户端按代理/超时复用，
  JSON/HTML 响应分别限制 1 MiB / 4 MiB；小工具接口限制请求大小、Host、并发与总时限，并缓存序列化载荷。
- **桌面小工具**：活动热力图改为 7 列 × 5 行（近 5 周），套餐窗口改为每窗口单行的紧凑表格，
  卡片内边距与标题栏同步收紧；余额状态内联、倒计时为 0 时不再显示“now”。
- **告警与集成**：多账户低余额/套餐告警改为逐账户派发；服务状态为 `unknown` 时不再覆盖最后已知状态；
  通知改为单工作线程与有界队列；修复单实例事件、Windows 开机启动删除、托盘注册与切语言文案。
- **依赖与发布**：`ring` 全部替换为 `aws-lc-rs`（保留 DSBM1 密文兼容测试），收紧 rustls features；
  Debian/RPM 改为强依赖 OpenGL/EGL、Vulkan 改为推荐；CI 增加 fmt + clippy 门禁、Action SHA 固定、
  tag 版本一致性与 glibc 2.36 断言。

## Rust v2.4.3 (2026-12-11)

### 变更

- **OpenCode Go 的额度改为精确读取。** Console 自己的 Go 状态接口
  （`/console/api/go/status`）返回 `usedMicroCents` 与 `limitMicroCents`，所以 5 小时、
  每周、每月百分比会保留小数，不再被公开接口的整数百分比抹掉。该接口是未公开的内部接口；
  一旦失败就回退 `/zen/go/v1/usage`，原样显示它的整数。
- **旧的本地推算模型已移除。** `history::refined_percent`、它的历史联查以及 monitor 中应用
  它的处理都已删除；现在不会再在本地估算任何百分比。

## Rust v2.4.2 (2026-11-24)

### 新增

- **华为云码道 CodeArts 积分额度。** 账户只需在设置页填写 AK 与 SK；请求在本机用
  `SDK-HMAC-SHA256` 签名后直接调用 `/snap-manager/v1/statistics/plugin`，不依赖本地代理、
  环境变量或额外登录。订阅卡显示总积分、基础积分包、按需积分包与赠送积分包，并给出每个桶
  的已用/总量与剩余积分；总积分参与套餐低额告警。桌面小工具读取同一份载荷，同样显示这些积分桶。

## Rust v2.4.1 (2026-11-12)

### 修复

- **主程序与小工具不再各占约 300 MB。** eframe 0.36 默认使用 wgpu 渲染器，在 Windows 上
  走 D3D12，空闲时每个进程的设备与驱动工作集约 300 MB——主程序和小工具各付了一份。两者现在
  默认改用 glow（OpenGL）。在 OpenGL 不可用的环境（远程桌面、部分虚拟机）里，可用
  `DSMON_RENDERER=wgpu`（或 `dx12`）切回 D3D12，代价是这部分内存。

## Rust v2.4.0 (2026-11-12)

这一版让多账户真正好用：一页总览、按账户的告警、可测试的密钥、会退避的重试，以及可恢复的备份。

### 新增

- **总览页**：所有账户在一页，按币种合计，最接近告警线的排在前面；点卡片打开对应平台页并选中该账户。
- **账户级告警线与预算**：每个账户可以有自己的余额/额度线、月预算和告警开关；免打扰时段只推迟通知，
  不丢掉待发的状态。
- **预测**：余额卡显示当前速率、预计何时跌破账户告警线，以及本月预计花费与预算的对比。
- **密钥状态与测试**：设置页显示已保存/未设置/待保存，可立即测试账户；重复密钥会被拒绝。
- **失败处理**：连续失败计数、每段失败只通知一次，并按账户指数退避；手动刷新会清除退避。
- **备份与恢复**：一键把数据库、密钥文件和配置复制到带时间戳的目录；恢复会先校验，下次启动时生效，
  旧文件保留为 `.before-restore-*`。
- **小工具控制**：账户可从小工具隐藏；同平台多账户可折叠，设置会记住。

### 变更

- **账户不再有单独的“启用”开关。** 只要 key 还在，账户就参与轮询和显示；要停用就删除账户或清空 key。
  2.3 留下的 `enabled: false` 会被忽略，因此升级后“消失”的账户会重新出现。

### 修复

- **健康卡跟随选中账户**，不再始终读取第一个 DeepSeek 账户的速率。
- **托盘悬停列出所有余额账户**，不再只显示图标对应的那一个。

## Rust v2.3.1 (2026-10-22)

Linux 安装包改为“推荐”一个简体中文字体，不再硬依赖整套 CJK；英文界面完全不需要字体包。

### 变更

- **中文字体由必需改为推荐**：`Recommends` 只列简体中文字体——Debian/Ubuntu 为
  `fonts-wqy-zenhei | fonts-wqy-microhei | fonts-arphic-uming`，Fedora 为
  `(google-noto-sans-sc-fonts or wqy-zenhei-fonts or wqy-microhei-fonts or
  adobe-source-han-sans-cn-fonts)`。`apt`/`dnf` 默认仍会装一个，中文界面开箱可用；只要英文
  的用户可以跳过或卸载。旧的硬依赖还会带入界面根本用不到的日文、韩文字形。

## Rust v2.3.0 (2026-10-22)

这一版让每个平台都能挂多个账户：一个 API Key 就是一个独立账户，有自己的名字、历史和告警，
并且可以同时显示。

### 新增

- **同一平台多账户**：`config.json` 新增 `accounts`；账户 id 就是 `secure_settings` 的键名，
  所以每个平台的首个账户沿用原来的密钥与历史，不需要搬家。设置页可增删、改名、停用账户；
  余额页为所选平台的每个账户各画一张卡，曲线可切换账户；订阅页每个套餐账户一张卡。
- **按账户记录读数**：两张历史表都加 `account_id` 列（旧行回填为平台 key，迁移前写一份
  `dsmon.db.before-accounts` 备份）。轮询、当日消耗、消耗速率、告警与托盘摘要都按账户计算。
- **小工具载荷 v3**：`platforms[]` 每条带 `account_id`、`account_name` 和自己的
  `today_spend`；主程序与小工具必须一起升级。

### 修复

- **X11 下小工具不再出现在任务栏**：KWin 会把 Utility 窗口当成普通任务，现在额外设置
  `_NET_WM_STATE_SKIP_TASKBAR` 与 `SKIP_PAGER`，并回读状态、在窗口管理器尚未接管时重试。
- **第二次启动不再改写自启动项**：只有赢得单实例声明的那一份会对账，开发构建在已安装版本
  旁边启动时不会把会话指向自己的临时路径。
- **小工具保存窗口位置时不再覆盖账户列表**：写位置/尺寸前先重读配置文件；账户卡片也不再
  每一帧读取并解密所有密钥。

### 变更

- 不引入「首选账户」：托盘图标取第一个启用的余额账户，低余额、配额与单日消耗告警逐账户判断，
  并在文案里写明是哪个账户。`threshold_yuan` 与余额单日线仍只作用于 DeepSeek 账户，与之前一致。

## Rust v2.2.0 (2026-10-05)

这一版修好两处长期存在的静默错误（统计口径与负余额），把服务状态补成能报真实故障的样子，
按 1.x 的记录补齐套餐侧的低额与单日提醒，托盘数字也放大加粗了。

### 修复

- **消耗速率与「预计可用」改读 `total`**：此前读 `topped`（充值）列——消耗走赠送余额的账号
  该列恒定，速率恒为 0、预计可用甚至算出负值。现在赠送余额参与统计，基数按 0 钳制。速率样本的
  最短时长也改由轮询周期推导（`max(60 秒, 半个周期)`）：此前 46 秒的抽查区间可以独占权重、
  单独外推出 6.26/小时
- **负的分量不再是负数**：DeepSeek 各分量各自钳 0，总额由钳后分量重算（`充值 -0.10 + 赠送
  6.00` 读作 **6.00**，而非原始相加的 5.90）；库中已存的负值行在开库时幂等修正（只动
  `topped<0 OR granted<0`，OpenRouter 那类「累计充值」列不受影响）
- **DeepSeek 服务状态重做**：此前读 FlashDuty 自家页面，状态只可能输出「正常」或「未知」。
  现在双源（规范域名 `status.deepseek.com` 优先、FlashDuty 后端主机兜底）、解码 Next.js
  RSC 分块、只认页面里的 API 组件、按共享契约的归一表映射五值——**major / critical /
  maintenance 从此可达**，认不出就报未知，绝不假报正常
- **OCGo 周/月剩余精化照 1.x 的实测模型重写**：整数百分比按 round 语义映射（估计钳在
  obs±0.5，留 0.06 显示余量），用 5h 窗口的真实花费按已知池比（$12/$30/$60）推进；周期重置
  时锚定、严格因果、90 天预热。历史表按同一批次的时间戳记录三个窗口，精化按时间戳对齐
- **今日消耗按正增量累加**：日历日窗口，充值/赠送到账不再抵消当天已花掉的金额
- **托盘图标的余额数字增大加粗**：字号改为按图标预算贴合（四位数字的宽度增加约四成），并以
  多向偏移重绘模拟粗体——单一字重的数字字体在托盘尺寸下不再细得看不清

### 新增

- **MiniMax 服务状态页**：照 1.x 读 `status.minimax.io` 的 LLM 组件状态，余额页第三张卡显示
  （没有状态页的平台仍显示「连接状态」）
- **套餐低额提醒**：`threshold_package_percent`（默认 10）——任一计划主窗口的剩余低于线值时
  图标转低额（与 1.x 相同，不另发通知）
- **套餐单日提醒**：`brisk_package_percent`（默认 0 = 关）——某计划当日窗口消耗达到线值时图标
  转「过快」并按日提醒一次
- **小工具的状态行**：载荷新增 `platforms[].service_status`（仅带状态页的平台携带），余额卡与
  订阅卡各画一行状态——与主程序同一份指示值

### 变更

- **峰谷提醒默认改为关**（与 1.x 一致；此前本版默认开）
- `AGENTS.md` 增加「行为同步（主程序 ↔ 小工具）」一节：口径、状态与告警语义的任何改动，载荷与
  两处渲染都要同步评估；`CLAUDE.md` 移除（内容并入 `docs/`）

## Rust v2.1.4 (2026-09-20)

### 修复

- **同一页的卡片统一尺寸**：卡片原先各自按内容决定高度，于是订阅页里三窗口的计划（OpenCode Go、Command
  Code、GLM）比旁边两窗口的计划高出约六十点，一排看起来是两根不同高的柱子。现在整页共用一个高度：一个标题
  加上每窗口一行，按页面上最多的那个计划算 —— 数字是**从真实渲染的卡片量出来的**，不是估的（本程序自己的
  间距下标题 41 点、每窗口 77 点；若按 egui 默认间距量，每行会短 15 点），另留几点余量应对宿主字体差异。
  这是**下限而非写死的高度**：万一某张卡真的需要更多空间，它会自己长高、看得出来；换成上限则会把多出的内容
  悄悄裁掉
- **连接状态卡也加入它所在的那一排**：所有没有状态页的平台（Kimi、MiniMax、StepFun、OpenRouter）的余额页
  第三张卡，从来没有设置另外两张卡共用的高度，于是除了 DeepSeek 那一页，这些页面的顶部一排一直不齐，而且
  它总是最矮的那张。另外，读取失败的原因现在**单行显示、悬停看全文**（与订阅卡一致）：在固定高度下，长错误
  会把文字顶出卡片面板

## Rust v2.1.3 (2026-09-20)

### 新增

- **订阅窗口现在会说自己烧得多快，并按这个速度预告「重置前就会用完」**：卡片原本只有「已用百分比」
  与「距重置时间」，它们回答「现在到哪了」，却不回答「照这个速度会在重置前用光吗」——而后者才是额度
  唯一值得打扰人的问题。现在每个窗口多一行速度（每天多少个百分点），来自当前周期内已记录的读数；
  周期从最近一次重置算起，首次见到时还没重置过的计划则从最早那条读数算起。闲置时间**算进**速度里，
  因为窗口是按钟表重置、不是按使用重置。速度会赶在重置之前用光的窗口，卡片上直接写明，并且每个周期
  提醒一次
- **服务状态有了历史**：每次读数都在记录 DeepSeek 的状态，而界面此前只画最新那一个。历史页的图表上方
  多了一条状态带，与图表使用同一批读数：状态相同的连续读数合成一段、各一种颜色，下方给出「可用读数里
  健康占多少」。读不到状态的读数**不计入**这个比例，另起一段单列——那是本程序的故障、不是厂商的，
  算成故障就把账记错了人。整天读不到状态会显示成一段灰色，2026-09-16 到 20 日那四天正是如此
- **有新版本会告诉你**：程序以 .deb/.rpm/MSI 分发，自己没有任何更新通道，所以一个构建可能与它的修复
  只差一个版本、却一直停在那里——服务状态这次就是这样：修复早就写好，机器上装的构建早于它，而没有任何
  地方说明。现在每天向 release 页查一次最新版本，有更新的会显示在设置页版本号旁，并按版本提醒一次。
  这次查询只有一次请求、可以关掉，查询失败则什么也不说

### 修复

- **界面与小工具不再等数据库**：轮询原先**握着快照锁**写历史、读历史，于是界面的下一帧、以及小工具的
  请求（应答就是从同一份历史拼出来的）都可能被拖成等 SQLite。现在这把锁只在发布读数时短暂持有。线索
  来自一次失败的发布构建：测试里的 widget 用例从共享测试库读历史拼应答，而 `cargo test` 并行跑用例时，
  SQLite 5 秒的 busy timeout 拖过了它 3 秒的读超时；碰同一个库的用例现在也排队进入
- **状态页的读数一直没能到达界面**：feed 前面的边缘节点会重置「**第一个**密钥交换组不是后量子混合组
  `X25519MLKEM768`」的握手——只报 `X25519` 会被重置，把混合组排在后面也一样，服务端一句话都不说。
  而 reqwest 0.11 内置的 rustls 0.21 完全没有后量子组，于是每次抓取都倒在握手上，界面只能显示「未知」
  ——同一时刻 `curl`、`wget`、`go` 读同一个 feed 却毫无问题。改用 reqwest 0.12 与 rustls 0.23 的
  `prefer-post-quantum`，把混合组排到第一位（浏览器就是这么发的）。（2026-09-20 定位，线索是
  `balance_history` 里连续四天的 `unknown`。）抓取失败现在会写一行日志，状态变化时才写，不再只以
  「未知」的形式沉默

## Rust v2.1.2 (2026-09-16)

### 新增（补齐 1.x 有的五项能力）

- **小工具显示「今日消耗」**（4.5 的后一半）：余额卡在余额下面多一行今日已花掉的金额，数据经契约的
  `today_spend` 字段送达（含平台、币种与金额）。主程序的提醒与它是同一个数，口径一致

- **单日消耗过快提醒**（4.5）：当日 DeepSeek 消耗超过设定的线值（默认 0 = 关闭）时，托盘图标变橙并
  提醒一次；线值在设置页，与低额提醒并列。图标新增第五种状态，六套配色都补了颜色
- **峰谷切换提醒**（4.4）：DeepSeek 的谷时优惠开始或结束各提醒一次（按北京时间 09:00–12:00 /
  14:00–18:00 的工作日判定，周末与午休都算谷时）。默认开，设置页可关
- **OCGo 周/月剩余精化**（4.1）：端点的周/月只有整数百分比、5h 却是金额，而池是已知的
  （$12 / $30 / $60）——「本步内花掉的金额 ÷（池 ÷ 100）」把粗百分比细化到小数，1.x 的核心展示特性
- **MiniMax 请求重试**（4.2）：主机偶尔掐断连接（`UNEXPECTED_EOF`），一秒后重试即可，最多三次；
  被拒的密钥不重试。顺带不再复用可能已死的长连接

### 修复

- **DeepSeek 的服务状态此前读不到真数据**：`status.flashcat.cloud/deepseek` 的 HTML 里只有 FlashDuty
  自己的 `Open API` 组件，状态恒为「正常」，报不出故障。现在读厂商自己的 `status.deepseek.com`
  ——同一个 FlashDuty 系统，但读它的 **RSS 事件流**：页面本身是 Next.js 外壳，HTML 里带的是**历史**
  事件的组件快照（每个组件出现几十次、状态各不相同），照它取最严重会把早已解决的故障报成正在发生；
  RSS 直接给出最新事件的状态
- 历史表新增 `window` 列（老库自动补，已存在的行都是月度），5h 与周窗口从此也进历史——精化需要它
- **精化的百分比现在真的显示出来**：`history::refined_percent` 把 OpenCode Go 的周/月从整数百分比
  细化到小数，而两处绘制都用 `{:.0}%` 打印，小数被就地抹掉——1.x 显示的 `70.43` 在这里一直是 `70`。
  新的 `history::format_percent` 让整数保持整数、精化值保留两位，订阅页与小工具的额度卡共用它
- **升级后的第一次启动不再认不出密钥**：`storage::open_db()` 的建表与补列是「看了再改」，而升级后
  第一次启动时，轮询线程与界面的密钥查询会同时开库——两边都去补 `window` 列（一边被告知已存在），
  并互相抢写锁（`database is locked`）。界面那条抢输后一个密钥也没读到，弹出「尚未配置」并跳到设置页；
  而密钥一直好好地躺在库里、也解得开，重启即恢复。现在整段由一个进程内锁串起来，补列另外容忍
  `duplicate column name`
- **全新安装也能开库了**：补 `window` 列原先排在 `subscription_history` 建表**之前**，新建的库会
  直接报 `no such table`。现在建表在前、补列居中、引用该列的索引在最后

## Rust v2.1.1 (2026-09-15)

### 新增

- **桌面小工具也能开机自启**了：它有自己的会话启动项（`widget_auto_start`，默认开），与主程序那条
  互相独立——可以只让小工具随登录出现（那时主程序没跑，它会显示断开提示并自动重连），也可以让它等
  主程序来拉起。用小工具的 ✕ 关闭时，这条自启项一并撤掉，否则下次登录它又会自己回来

### 修复

- 首次生成密钥文件时，若另一个调用者正在创建同一个文件，Windows 会把这件事报成「拒绝访问」或
  「找不到文件」而不是「文件已存在」，于是加密直接失败。现在三种回答被当作同一件事处理：再去看一眼
  文件（写入未完成时会等它写完），只有确实什么都没有时才把最初的错误报出来。这个问题让 v2.1.0 的
  Windows 发布连续三次失败在同一个测试上

## Rust v2.1.0 (2026-09-15)

### 新增：桌面小工具 `dsmon2-widget`

- 独立程序：无边框、半透明、可置顶的竖排卡片面板，显示各平台的余额与订阅额度。**只从主程序取数**
  ——本机回环 `127.0.0.1:18964` 上的只读接口，不查任何平台 API、不读数据库、不碰任何密钥。主程序
  没在跑时给出断开提示并每 10 秒自动重连，旧数据保留并整体灰显
- 卡片三种：**每个已配置的余额平台各一张**（余额、消耗速率、余额曲线；还没有消耗历史的平台只显示
  余额与曲线）、每个订阅各一张（每个额度窗口两行：`窗口名 …… 重置 3h 56m 86%` + 进度条）、最下方
  一张**额度活动**（12 周 × 7 天热力图，标签在 `全部` 与各订阅之间点击切换，默认「全部」＝各订阅
  按日期相加；标签只用一个词的短名，全名在悬停提示里）
- 标题条六个按钮：明暗切换、不透明度四档（25 / 50 / 75 / 90，档位由圆的填充程度表示，不写数字）、
  置顶（置顶时图标用强调色高亮）、立即刷新（断开或已有查询在飞时置灰）、打开主程序设置、关闭
- 窗口：**宽度锁定**（一列卡片加宽没有意义），**高度拖下方两个角改变**；位置与高度写回配置并在下次
  启动恢复。标题条不参与拖动——拖拽区压在按钮上会把点击吞掉
- **小工具自己的托盘**：菜单「显示/隐藏桌面小工具」「启动主程序」「退出」，左键点击即切换显示
- **小工具自己的图标**（主程序的鲸鱼 + 强调色角标），窗口与托盘共用一张；Linux 用 X11 的 `Utility`
  窗口类型、Windows 用 `with_taskbar(false)`，都不进任务栏与窗口列表
- 单实例：D-Bus 名 `…-widget` / 互斥体 `Local\DeepSeekBalanceMonitorWidget`，重复启动只把已有窗口唤到
  前台；与主程序的名字互不干扰
- 中英双语、亮暗双主题与主程序共用同一份文案与配色，在任一边改，另一边两秒内跟上

### 新增：主程序侧

- **本地只读接口**：`GET /widget-status?days=1|7|30` 与 `GET /check`（触发一次查询并立即返回当前
  快照），只绑回环、不做鉴权也不传凭据。契约写在 `docs/INTERFACES.md`，Python 版照此实现即可，
  小工具一行不改
- 托盘菜单新增「显示/隐藏桌面小工具」，勾选状态即 `widget_enabled`；主程序启动时按它拉起小工具，
  小工具自己的关闭按钮会把这个开关一并关掉
- **打包各出各的包**：主程序与小工具在 Linux 各一份 `.deb`/`.rpm`，在 Windows 各一个 `.msi`。两个
  MSI 装进同一个目录（`Program Files\DeepSeek Balance Monitor`），因为两个可执行文件必须在一起才能
  互相拉起；但它们是可以分别安装、升级、卸载的两个产品

### 变更

- `config.json` 改为**原子写**（临时文件 + `rename`）。从这一版起有两个进程读写同一份配置，
  非原子写会让人读到写了一半的内容，而读不出来会被当成损坏文件改名保存——用户设置就这么丢了
- `widget_opacity` 的档位改为 0.25 / 0.50 / 0.75 / 0.90（原来只有 0.5 与 1.0 两档，最高档并不是
  全不透明）

### 修复

- 小工具标题栏的六个按钮恢复可点。整条标题栏原先兼作拖动把手，而拖拽区压在按钮下面会把按下事件抢走
  （指针一动窗口管理器就接管了指针），于是六个按钮全部失效——窗口还能拖，只有按钮不响应。现在拖动
  只由左/右/下三条窄边负责，标题条不参与任何交互
- 补齐三项「契约里写了、小工具没做」（服务端一直是完整的，缺的是消费端）：载荷 `version` 的**版本
  协商**（主程序用更新的格式时，面板顶部出现红色提示「主程序版本过新，请升级小工具」）；刷新按钮的
  **进行态与禁用态**；配置里的 `widget_show_trend` 现在真的生效（关闭后不再画余额折线）
- 小工具的 Windows 托盘补上两处：缺少的 `use std::sync::Arc`（Windows 分支只由 CI 编译，这一处是
  人工审读发现的），以及「系统是否真的收下了图标」的检查——图标库对注册失败不报错，现在会写日志

## Rust v2.0.2 (2026-09-14)

### 修复

- Windows 托盘图标改回常规方式注册。此前为了让气泡能指认图标而用了固定 GUID，
  而这种注册会在进程被强杀后残留在系统里，导致下次启动时系统拒绝显示该图标
- Windows 下点击托盘图标又能弹出通知了。气泡要按编号指认图标，而此前写死的编号差了一：
  库里给图标编号从 1 起、且每个图标要消耗两个号，所以本程序唯一的图标其实是 2 号。
  现在若该编号被系统拒绝，会先向系统查询它实际持有的编号再弹一次
- 只有在托盘能唤回窗口时才隐藏窗口。登录启动若比外壳更早到达通知区，程序会变成"在跑却
  屏幕上什么都没有"，而这正是"自启动没生效"看起来的样子。现在窗口会等图标就绪，图标
  始终不来就留在屏幕上，托盘注册失败不再让程序彻底看不见
- 开机自启会自报结果：每次启动都记录系统里到底有没有这个自启动项，因为"从未写入"和
  "系统不执行"需要不同的答案
- 导入旧数据库在找不到文件时会说明查找过的路径；并且按"存在哪张表就读哪张"处理——
  从未保存过密钥的旧库根本没有密钥表

### 变更

- 本版使用自己的数据目录（`dsmon2`：Windows 为 `%APPDATA%\dsmon2`，Linux 为 `~/.config/dsmon2`
  与 `~/.local/state/dsmon2`）。此前与 1.x 共用目录，本版自己的 `config.json` 与日志会覆盖 1.x 的、
  1.x 的也会覆盖本版的。首启会把本版遗留在旧目录里的文件搬进新目录（含已存密钥与历史，无需重新
  输入），1.x 的数据库留在原地不动
- 「开机自动启动」勾选即生效，不必再点「保存」，设置同时立刻落盘：每次启动都会拿配置与系统里的
  启动项对齐，所以此前"勾了但没保存"的开关会在下次启动时被反向写掉

## Rust v2.0.1 (2026-09-14)

### 修复

- 开机自启现在会生效：桌面读取的自启动项原本只在设置"发生变化"时才写，于是配置里已经是"开"的用户看到勾选框选中、磁盘上却什么都没有。现在每次启动都会与设置对齐，顺带修复"另一个版本留下的条目"和"可执行文件换了路径"
- Windows 下导入旧数据库可用：改为通过副本读取——只读打开 WAL 库需要它的日志文件，而那个文件在旧版关闭时会被删除。旧 Windows 版用 DPAPI 保护的密钥不再原样搬运，改为计数并在界面上提示需重新输入

### 变更

- 托盘图标数字：小于十保留一位小数（1.55 显示 1.5），十以上只显示整数位；一律截断不四舍五入，图标不会把余额说得比实际多
- Windows 通知不再显示标记：系统的警示/信息图标比一条余额读数更抢眼
- 可执行文件改名 `dsmon2`（Windows 为 `dsmon2.exe`），不再与并存安装的 1.x 版本同名

## Rust v2.0.0 (2026-09-14)

Python、macOS、Rainmeter、Plasma 小组件与命令行实现全部移除。2.0 是一个纯 Rust 应用、一份
界面代码，Windows 与 Linux 共用。

### 新增

- 桌面应用：常驻托盘 + 主窗口，侧边栏导航，COSMIC 风格视觉体系——6 套图标配色，各带明暗
  两套方案，切换按钮在侧边栏左下角
- 8 个平台家族、14 个条目，分两类：有余额的账户（DeepSeek、Kimi、StepFun、OpenRouter）
  与有额度窗口的套餐（OpenCode Go、Command Code、MiniMax Token、MiniMax Coding、GLM
  Coding）。MiniMax 与 GLM Coding 为本次新增
- 托盘图标绘制余额与状态色，读数变化即重绘；单击弹出汇总（余额、忙时消耗速率、服务状态、
  上次查询距今多久），菜单可打开窗口、立即查询、打开设置、退出
- 关闭窗口即收进托盘；只有托盘的「退出」才结束进程
- 四类系统通知：余额不足（按提醒模式）、服务状态变化、首次运行未配置、数据库被重建
- 开机自启作为用户设置：Windows 写注册表 `Run`，Linux 写 `~/.config/autostart`，不涉及
  任何服务管理器
- 单实例：重复启动会唤出已在运行的窗口
- 每个平台各自的历史记录、数据库大小显示，以及会压缩文件的手动清理
- 从 1.x 数据库导入密钥与历史；旧库只读，两个版本可同时使用

### 变更

- 密钥由应用自身以 AES-256-GCM 加密，不依赖 DPAPI / libsecret / Keychain，两平台密文格式一致
- Rust 工具链改为 stable；平台基线为 Windows 10 build 19041 与 kernel 6.1 档发行版
  （Debian 12 / Ubuntu 24.04 / Fedora 38 起）
- Wayland 会话下窗口经 XWayland 打开：Wayland 不允许应用隐藏窗口或唤回窗口，而这两件事正是
  「关闭进托盘」所需的
- Linux 交付 `.deb` 与 `.rpm`；Windows 交付 MSI 安装包

### 移除

- Python 实现、macOS 构建与其 WebView 设置、Rainmeter 集成、Plasma 小组件、Linux 命令行
  及其 systemd 单元
- Rust 1.77.2 的版本固定，以及为此保留的 Windows 7 支持
- 多账户模型：现在一个平台一个密钥，在设置页填写

## Rust v1.4.3 (2026-09-12)

### 修复

- Rust 双端：API 不再返回 `credits.planId` 后，Command Code 月度用量会从 CLI、Plasma 小组件、Windows 设置窗口与 Rainmeter `cc_monthly_*` 字段中消失；现改为由 5h/周滚动窗口上限（cap）自动识别档位与月度额度——Go 10 / GOAT 70 / Pro 80 / Max 10× 150 / Max 20× 300 / Team Pro 40 credits
- Rust 双端：月度用量按 `档位额度 − credits.monthlyCredits` 计算并钳制在额度内，加成额度不再产生负数；窗口 cap 未收录的套餐（纯充值账号无滚动窗口）月度仍显示不可用

### 变更

- Command Code：不再解析 `credits.planId`，移除固定 GOAT 70 credits 常量；月度窗口不再要求账号被识别为 GOAT 套餐

### Python 版（本次发布不升版本号）

- Command Code 月度窗口改用同一套窗口 cap 反推逻辑，标准 `command_code` 条目也能显示月度；`command_code_goat` 条目新增 `window_pools`（14/35/70）参与插值
- 保存设置后自动轮询不再静默停止：余额查询循环在 `finally` 中重挂载，设置保存改用 `restart_polling()` 原子取消并重启
- OCGo 精化剩余改为 round 区间语义（`|精化 − 原始| ≤ 0.5`，与 API 取整整数一致），替代原 floor 区间

## Rust v1.4.2 (2026-09-06)

### 修复

- Rust Linux：`status_rank` 把未识别的服务状态排成最高级，状态页中无法解析的组件会掩盖真实的 `critical` 故障——CLI/小组件显示「状态未知」而非「关键不可用」；未知状态改为最低级，与 rust-windows 一致
- Rust 双端：忙时消耗速率算法在判断空闲切片时硬编码 10 分钟查询间隔，现改用配置的 `interval_minutes`；较大间隔（如 60 分钟）下正常轮询间隔不再被误判为空闲切片（此前会低估速率）
- Rust Windows：余额历史与 Rust Linux 一致按 120 秒窗口去重；此前每次查询都无条件入库，即使余额无变化，1 分钟间隔下每币种每天最多膨胀约 1440 行
- Rust Windows：`config.json` 损坏时不再静默重置全部配置——先备份为 `config.json.corrupt` 并写入日志
- Rust Windows：设置窗口先校验全部字段再保存凭据；此前查询间隔/预警线校验失败时，新 DeepSeek Key 已提前写入加密存储
- Rust Windows：导出路径真正展开 `%USERPROFILE%` 前缀；此前占位符只是提示，实际按字面量使用，会生成名为 `%USERPROFILE%` 的目录
- Rust 双端：OpenCode Go 用量百分比钳制到 0–100（此前 Linux CLI 可能打印超过 100% 的值）
- Rust 双端：多币种并存时余额展示与低余额预警优先取 CNY，而非字典序第一个币种（此前可能拿 USD 数值与人民币预警线比较）

### 变更

- Rust 双端：SQLite 启用 WAL 日志模式与 5 秒 busy timeout，并为 `timestamp` 与（`currency`, `timestamp`）建索引；并发访问（Windows UI 线程与余额查询 / OpenCode Go / Command Code / Rainmeter 线程，Linux 守护进程与 widget-status 命令）不再因锁冲突报 "database is locked"，历史查询走索引
- Rust Windows：托盘字体改为进程内加载一次（线程局部缓存），不再每次刷新托盘都读字体文件；移除未使用的 `ensure_config_file`

### 安全

- Rust Windows：通过命名互斥体阻止重复启动——第二实例记录日志、弹出原生提示框后退出，不再出现两个托盘图标争抢同一图标文件与数据库
- Rust Windows：本地 Rainmeter HTTP 服务不再返回 `Access-Control-Allow-Origin: *`，浏览器中打开的任意网页无法再借 CORS 读取余额/订阅数据或触发查询（Rainmeter 的 WebParser 不依赖 CORS）

## Rust v1.4.1 (2026-09-01)

### 变更

- Linux 安装按职责拆分：`dsmon` 二进制与 systemd 用户服务保持系统级安装（`/usr/local/bin/dsmon`、`/etc/systemd/user/dsmon.service`，需 sudo）；Plasma 小组件及其图标安装到用户目录（`~/.local/share/`），后续更新小组件无需 sudo
- Plasma 小组件改用绝对路径 `/usr/local/bin/dsmon` 调用 dsmon，确保 Plasma `executable` 引擎无论会话 PATH 如何都能找到
- 安装完毕后对 sudo 用户自动执行 `systemctl --user enable --now dsmon.service`，守护进程设为登录自启动并立即启动
- 非 systemd 发行版（如 OpenRC）：安装脚本跳过 systemd 服务文件，改为写入桌面自启动项（`~/.config/autostart/deepseek-balance-monitor.desktop`），在桌面登录时启动守护进程
- 安装时检测早期纯用户级安装（1.4.1 预览版：`~/.local/bin/dsmon`、`~/.config/systemd/user/dsmon.service`）遗留的用户级文件，并询问是否清理

## Rust v1.4.0 (2026-09-01)

### 新增

- Command Code 额度显示（Rust Windows 与 Rust Linux）：调用 `api.commandcode.ai/alpha/billing/credits`（经 `alpha/whoami` 获取 `orgId`），报告 5 小时 / 每周 / 每月三档用量；GOAT 套餐按 70 credits 推算月度用量，其他套餐显示为不可用
- Windows：设置窗口新增「订阅」标签页，同时展示 OpenCode Go 与 Command Code 两组额度（各含三档进度条与刷新按钮）；DeepSeek、OpenCode Go、Command Code 三个 API Key 统一在「账户」标签页输入
- Linux：新增 `dsmon command-code`（查询额度）、`dsmon command-code set-key <api_key>`（保存 API Key）与 `dsmon command-code json`（JSON 输出）CLI 命令
- Linux：Plasma 6 小组件新增「订阅」设置页展示 OpenCode Go 与 Command Code 额度，凭据集中在「账户」页；主视图新增 Command Code 区（三档用量进度条）
- Command Code API Key 加密存储于 `secure_settings` 表（独立 key：`command_code_api_key`），绝不写入 config.json
- Rust Windows：本地 Rainmeter `/widget-status` 接口新增 Command Code 额度字段（`cc_configured`、`cc_error`、`cc_5h|weekly|monthly_percent` 与 `_line`），后台线程每 10 分钟刷新缓存、查询失败保留上次成功数据——为后续 Rainmeter 皮肤接入预留接口；约定见 `rainmeter-widget/PYTHON_RAINMETER_INTEGRATION.md`

## Rust v1.3.3 (2026-08-30)

### 变更

- Rust Windows 从 native-tls（Schannel）迁移到 rustls + 内嵌 webpki-roots，与 rust-linux 统一：不再依赖系统证书库，Windows 7/8.1 开箱即用并获得 TLS 1.3；企业代理 / 安全软件做 HTTPS 检查时将无法通过证书校验（仅信任内嵌根证书）
- 移除 `scripts/update_windows_root_certs.bat`：内嵌根证书后不再需要（Python 版本本就仅支持 Windows 10+）；README 的 TLS 章节与目录树已同步更新

### 修复

- 设置窗口分组标题字体渲染错误：加粗标题不再硬编码 Segoe UI（其缺少 CJK 字形，中文 UI 下走字体回退或显示豆腐块），改用统一 UI 字体族并经真实字体枚举回落（Microsoft YaHei UI → Microsoft YaHei / SimSun）；同时去掉误传的 9 像素字号，标题不再小于正文

## Rust v1.3.2 (2026-08-14)

### 变更

- Plasma 6 小组件设置页仿照 rust-windows 重新设计：新增「账户」页集中管理 DeepSeek 与 OpenCode Go 两个 API Key 及 OpenCode 额度进度条；「常规」页按「查询 / 通用 / 代理 / 图标外观」分组；独立的「OpenCode Go」设置页并入「账户」页
- Plasma 小组件主视图重新设计：DeepSeek 区采用四行布局（余额、上次查询、API 服务状态、预计可用），刷新按钮移至右上角并同时刷新 DeepSeek 与 OpenCode；OpenCode 区展示三档用量进度条，字号与进度条高度增大
- 两个区块统一字号层级与间距，视觉层次更清晰
- Rust Windows：本地 Rainmeter `/widget-status` 接口新增 OpenCode Go 额度字段（`og_configured`、`og_error`、`og_rolling|weekly|monthly_percent` 与 `_line`），后台线程每 10 分钟刷新缓存、查询失败保留上次成功数据；接口约定与 Python 版实施建议见 `rainmeter-widget/PYTHON_RAINMETER_INTEGRATION.md`

## Rust v1.3.1 (2026-08-14)

### 变更

- Windows 设置窗口重新设计：新增「账户」标签页集中管理 DeepSeek 与 OpenCode Go 两个 API Key；「设置」标签页按「查询 / 通用 / 代理 / 图标外观」分组，组标题加粗并带分隔线；所有控件对齐统一网格，标签与输入框列宽一致

## Rust v1.3.0 (2026-08-14)

### 变更

- OpenCode Go 额度改用官方 API（`opencode.ai/zen/go/v1/usage`，Bearer API Key 认证），取代原工作区仪表板爬虫方式（workspace ID + auth cookie）
- 凭据简化为单个 API Key，加密存储于 `secure_settings` 表（`opencode_go_api_key`），绝不写入 config.json
- Windows：设置窗口「OpenCode Go」标签页改为填写 API Key（替代原工作区 ID / Auth Cookie）
- Linux：`dsmon opencode-go set-key <api_key>` 保存 API Key；无参数时从 stdin 读取，与 `dsmon set-key` 行为一致
- Plasma：小组件「OpenCode Go」设置页新增 API Key 输入与保存（与 DeepSeek Key 相同模式）；额度进度条改用 `QtControls.ProgressBar` 保证可靠渲染

## Rust v1.2.10 (2026-08-02)

### 新增

- OpenCode Go 额度显示（Rust Windows 与 Rust Linux）：调用官方 `opencode.ai/zen/go/v1/usage` API（Bearer API Key 认证），报告 5 小时滚动 / 每周 / 每月三档用量的已用与剩余百分比及重置时间
- Windows：设置窗口新增「OpenCode Go」标签页，可填写 API Key 并手动刷新
- Linux：新增 `dsmon opencode-go`（查询额度）、`dsmon opencode-go set-key <api_key>`（保存 API Key）与 `dsmon opencode-go json`（JSON 输出）CLI 命令
- Linux：Plasma 6 小组件新增独立的「OpenCode Go」设置页面展示额度，直接从 `dsmon opencode-go json` 读取
- OpenCode Go API Key 加密存储于 `secure_settings` 表（独立 key：`opencode_go_api_key`），绝不写入 config.json

## Rust v1.2.6 (2026-06-08)

### 变更

- 消耗速率算法升级为忙时切片算法（移植自 Python v1.2.7）：过滤长闲时段与平直段，以忙时小时速率替代日均消耗
- 统一全平台显示格式：
  - 中文：`📊 忙时消耗 0.06/小时 | 预计可用 28 天 4 小时`
  - 英文：`📊 Busy: 0.06/hr | Est. 28d 4h remaining`
- 更新 `ConsumptionRate` 结构体：`daily_rate` → `hourly_rate`，`hours_left` → `busy_hours_left`
- 更新演示模式适配新字段
- Plasma 小组件更新为显示忙时小时消耗速率

### 平台特定

- **Rust Windows**：为 Rainmeter 小组件接口添加 `estimated_line` 字段
- **Rust Linux**：移除 `estimated_line`（Plasma 小组件不需要，直接使用 `consumption_rate` 字段）

## Python v1.2.7 (2026-05-28)

### 修复

- 修复 tkinter+pystray 双事件循环死锁导致打开设置/历史窗口时托盘图标卡死

### 变更

- 消耗速率改用忙时切片算法：过滤长闲时段与平直段，以忙时小时速率替代日均消耗显示

## Python v1.2.6 (2026-05-13)

### 修复

- 修复系统代理（Clash 等）关闭后连接拒绝且无法退出软件的问题：空 `ProxyHandler` 拦截系统代理，`socket.setdefaulttimeout` 全局兜底
- 修复无网络时 DNS 解析超时阻塞：全局 socket 超时 + 退出标志位检查
- 修复退出流程中 `cancel_timer` 潜在阻塞导致 `icon.stop()` 无法执行的问题：`icon.stop()` 提前至清理逻辑之前
- 移除 API Key 输入 `demo` 触发开发模式：Python 版仅用 `--demo` 命令

## Python v1.2.5 (2026-05-13)

### 新增

- 开发者 Demo 模式更新：启动时在线生成模拟历史数据；开发者面板新增自定义消耗速率数值显示
- 图标自定义颜色支持实时预览与色值保存时校验
- 历史记录支持按天查询，以 `YYYYMMDD` 格式筛选

### 变更

- 历史记录页解耦为独立模块 `src/history_dialog.py`
- 托盘通知和历史页的速率/时间/前缀等双语字段全面抽取为 i18n key

### 修复

- 修复设置页"启用代理"关闭时 `install_proxy("")` 误用空 `ProxyHandler` 覆盖系统代理的问题

## Rust v1.2.5 (2026-05-12)

### 新增

- 独立 Plasma 小组件发布资产：`deepseek-balance-monitor-*-plasmoid.plasmoid`
- Linux 发布 tar 包现在也在 `plasmoid/` 目录内包含同一套 Plasma 小组件
- Linux 发布资产新增 `checksums.txt`，用于校验 tar 包完整性

### 变更

- Plasma 小组件显示同步 Rainmeter 布局：余额行、相对上次查询时间、API 服务状态和预计剩余时间
- Plasma 小组件语言设置现在会把 `cfg_language` 同步回 `ui_language`，中英文选择在重启 Plasma 后仍保持
- 低余额显示颜色优先于 API 服务异常颜色，与 Rainmeter 点缀色规则保持一致
- Rust Linux 和 Rust Windows 的服务状态查询改用 FlashDuty 后台的 DeepSeek 状态页
- 消耗估算改用 7 天 topped 余额历史，数据不足时 fallback 到保留期窗口
- 代理设置新增显式启用开关，关闭代理时保留代理地址不清除

### 修复

- 修复 Linux Plasma 修改语言后重启 `plasmashell` 又恢复中文的问题
- 修复 Rust 移植版仍调用已移除 DeepSeek 状态 REST API 的问题
- 修复 Windows 设置页标题和底部状态行，使其符合 v1.2 设置页设计


## Python v1.2.2 (2026-05-12)

### 修复

- API 服务状态监测紧急迁移至 FlashDuty 端点，因 DeepSeek 官方已更换状态页底层

## Python v1.2.1 (2026-05-12)

### 新增

- Rainmeter 本地 HTTP 状态接口，启动时自动监听 `127.0.0.1:17654`，可独立开关
- Rainmeter `.rmskin` 皮肤打包脚本，CI 随 Release 自动构建
- Rainmeter 高分屏 2x 缩放版皮肤（中英双版）

### 变更

- API Key 加密存储统一为 Fernet + SQLite，保留原方案兼容性回退；save_config() 自动清空明文字段
- 代理改为开关 + 地址输入框，关闭时保留地址不清除
- 设置页标题简化为 `⚙️ 设置`，移除 footer 中的上次查询和余额行，底部显示版本号与贡献者信息
- 消耗速率恢复为 topped 余额 + 7 天窗口 + 加权平均，支持保留天数 fallback

## Rust v1.2 (2026-05-11)

### 新增

- Rust Windows 与 Rust Linux 版本号统一为 `1.2.0`
- SQLite `secure_settings` 加密存储 API Key（Rust Windows / Linux）
- 旧 `config.json.api_key` 明文自动迁移至加密存储
- Rust demo 模式：API Key 填入 `demo` 触发，数据写入独立 `demo_mode_balance` 表
- Rust Linux `dsmon set-key` 命令，加密更新 API Key
- Rust Linux `dsmon set <field> <value>` 命令，单字段配置更新
- Rust Linux 安装器首次检测到无 Key 或 Key 无效时提示输入
- Rust Linux `uninstall.sh` 卸载脚本（保留 Plasma 小组件）
- Plasma 6 小组件液态玻璃风格视图，支持余额、上次查询、服务状态、可用天数、刷新控制、emoji 状态文字
- Rainmeter 桌面小组件，通过本地 `127.0.0.1:17654` 接口获取数据；Rust Windows 现已提供该接口
- GitHub Actions 通过 `rmskin-builder` 自动打包 `.rmskin`

### 变更

- Rust Linux daemon 每次轮询重新读取配置，CLI 修改即时生效
- Rust Linux CLI 固定英文输出，不弹桌面通知
- Rust Windows 首次无 Key 时弹出设置对话框
- Rust Windows/Linux 分离 `ui_language`（GUI）与 `language`（CLI 固定英文）
- Rust CSV 导出默认保存到用户主目录，文件名带日期后缀
- Rust demo 余额不污染真实 `balance_history` 表
- Plasma 小组件设置改用 `dsmon set` 命令

## Python v1.2 (2026-05-11)

### 新增

- 自定义图标配色：5 套预置主题（默认/高对比/明亮/暗色模式/纯灰度）+ 自定义 hex 颜色 + 图标描边开关
- 历史记录页：分页表格 + 折线图 + 消耗速率分析，支持 CSV 导出
- 消耗速率估算：基于 topped 余额的非递增区间加权平均，在余额通知和历史页同步显示
- Demo 模式：`--demo` 启动，右键开发者面板调节各种参数
- HTTP 代理支持
- API Key 加密存储于 Windows 凭据管理器，config.json 降级为迁移入口
- MacOS WebView 设置界面
- 核心 API 解析和状态迁移的单元测试覆盖

### 变更

- 余额通知卡片：emoji 前缀 + 仅显示相对时间 + 服务状态调整到时间之前
- API 服务状态同步写入本地数据库
- 设置、历史、开发者面板共享 Tk 根窗口，避免窗口冲突；历史和开发者面板支持重复唤起聚焦
- 设置页底部显示版本号/贡献者/项目链接
- MacOS 构建脚本增加 DMG 打包

## Rust v1.1 (2026-05-10)

### 新增

- Rust Windows 原生托盘程序，支持 Win7+
- Rust Linux CLI + KDE Plasma 6 小组件
- Rust 历史功能：图表、天数/币种筛选、CSV 导出、`dsmon history` CLI
- Plasma 小组件守护进程启停 + 命令错误通知
- Windows 7/8.1 根证书更新辅助脚本

### 修复

- 修复 Plasma 小组件配置页
- Rust Windows 构建补充应用图标

## Python v1.1 (2026-05-10)

### 新增

- API 服务状态轮询（`status.deepseek.com`），托盘图标 API 异常时显示暖灰色，状态变化独立通知
- 托盘菜单「充值」直达 `platform.deepseek.com/top_up`
- SQLite 余额历史存储，日志与记录自动清理，可配置保留天数（默认 30 天）
- 社区移植 Python MacOS 应用程序，Keychain 加密
- 新增 CONTRIBUTING.md 供社区移植者参考
- GitHub Actions 自动构建，打包 Python EXE 并挂到 Release

### 变更

- 低余额提醒三选一：不提醒 / 持续提醒 / 仅提醒一次，默认仅一次
- 余额通知卡片重构：固定标题 + 内嵌明细 + 服务状态常驻
- 设置保存时校验字段数值范围或非法输入，并弹出警告
- 移除 `requests`，改用 stdlib `urllib.request`

## Rust v1.0.1 (2026-05-09)

内部开发版本号为 Windows v0.1.0/v0.1.1 及 Linux v0.2.0

### 新增

- 初始 Rust Windows 原生构建
- GitHub Actions Rust Windows 构建产物发布流程
- 编写 Rust Windows 构建文档
- 将 Rust Windows 移植合并入上游 Python 主分支
- 初始 Rust Linux `dsmon` 发布构建
- Linux 打包基础，支持命令行余额查询

### 修复

- Rust Windows 启动构建流程加固
- Rust workflow tag 触发器调整为 `rust-v*`，避免与 Python 版冲突
- 更新 Rust 移植同步文档

## Python v1.0.1 (2026-05-09)

### 变更

- 仓库结构重组为 `src/` 和 `scripts/`
- 废弃货币选择逻辑，因每个账号对应固定单一币种
- 设置对话框行为改进
- API Key 字符编码加固
- 图标配色和提醒开关优化
- README 文档更新：推荐直接下载为首选安装方式，优化预览图
- 代码审计、格式清理

## Python v1.0.0 (2026-05-06)

### 新增

- 首次公开发布 Python Windows 托盘应用
- 定时 DeepSeek 余额查询
- 低余额提醒
- 设置对话框（API Key、查询间隔、阈值、语言、开机自启）
- 托盘图标渲染
- Windows 可执行文件打包脚本
