# DeepSeek 余额监控 2.5.1

Windows 与 Linux 桌面应用：常驻系统托盘，替您盯着 DeepSeek 账户，以及其他它认识的平台。
一个纯 Rust 应用、一份界面代码，两个平台共用。

[English](README.md)

**2.5.1** 按 `cc-switch` 全面核查并修复全平台额度与余额检测，同时将支持扩展至 **10 个家族、23 个条目**：
新增 **Xiaomi MiMo**（按量余额与 Token Plan，`tp-` 脱敏）、**Kimi For Coding**（含独立 `monthly_code`
窗口）、**StepFun Step Plan** 与 **GLM 按量余额**；修复 GLM `unit` 窗口识别、MiniMax 无周限额假桶与
媒体模型过滤、Command Code 4 步 `/alpha` 实测接口、OpenCode Go `/inference/go/v1/usage` 回退与 0%
占位倒计时、DeepSeek 多币种空钱包过滤；OpenRouter 403 自动回退 `/api/v1/key`；全平台统一 1 MiB 限流读取与脱敏；
主窗口支持拖动排序桌面小工具卡片，并修复订阅页单数卡片占满整行与倒计时左侧截字。

**2.5.0** 整体优化主窗口布局与配置体验：导航与按钮改用代码绘制的矢量小图标，避免字符缺字出方框；
设置页改为 3 个分段标签并提供 3 步配置引导与官方控制台直达外链；总览、余额与订阅页减少冗余空白；
订阅页将额度条与按套餐周期柱状图合并为单张紧凑卡片，开放每个订阅独立设置月度到期日（1–31），并修复
CodeArts / MiniMax 统计图无数据的问题（改按 `primary_window()` 查询主窗口）。

<details>
<summary>更早版本（2.4.7 – 2.4.1）</summary>

**2.4.7** 修复桌面小工具在锁定宽度下的右侧裁切与热力图重叠：面板与卡片按扣除内边距与描边后的
真实可用宽度锁宽并预留滚动条通道；套餐窗口改为定宽分列单行自绘与紧凑短标签；活动卡改为全宽标题 +
显式像素折行标签 + 下方左统计与 5 格图例 / 右 7×5 热力图；平台折叠按钮改为矢量三角，并统一
Windows 与 Linux 的发版说明。同时收紧凭据反馈：新账号的密钥与已有账号重复时，直接在 AK/SK
输入框下拒绝并提示；设置页的提示改为显示在产生它的卡片内。

**2.4.6** 完成后续工程收尾：网络轮询最多 4 路并行，快照带 `revision` 用于唤醒界面并门控托盘/
告警；`storage`、`widget`、`app`、`notify` 大文件按职责拆分；CI 恢复 fmt + clippy 零警告门禁。

**2.4.5** 是一次完整的可靠性与信息密度改进：按账户隔离的消耗历史、原子配置写入、更安全的
备份/恢复、带响应大小上限的 HTTP 客户端复用、5 周活动热力图、每窗口单行的紧凑小工具排版，
以及更严格的 CI 门禁。主程序与桌面小工具继续共用同一份载荷与文案。

**2.4.3** OpenCode Go 改用 Console 自己的 Go 状态接口读取额度：`usedMicroCents` /
`limitMicroCents` 是精确的微美分值，5 小时、每周、每月百分比都会保留小数。该内部接口不可用时
直接回退公开接口的整数百分比，不再做本地推算；旧的插值精化模型已移除。

**2.4.2** 增加华为云码道 CodeArts：设置页只填 AK 与 SK，订阅卡显示总积分、基础积分包、
按需积分包与赠送积分包。请求在本机用 `SDK-HMAC-SHA256` 签名，不依赖本地代理、环境变量
或额外登录。桌面小工具读取同一份载荷，同样会显示这些积分桶。

**2.4.1** 把主程序和小工具都切到 glow（OpenGL）渲染器：eframe 0.36 默认的 wgpu 后端在
Windows 上走 D3D12，每个进程常驻约 300 MB 工作集。OpenGL 不可用的机器（远程桌面、部分虚拟机）
可设 `DSMON_RENDERER=wgpu` 回退。

</details>

![概览页与桌面小工具](assets/preview_overview.png)

## 它做什么

- **读数始终在手边。** 托盘图标上就是余额，颜色随账户状态变化，悬停显示准确数字；单击弹出
  汇总——余额、忙时消耗速率、服务状态、上次查询距今多久。
- **多个平台一处看完。** 10 个平台家族、23 个条目，分两类：有余额的账户、有额度窗口/积分桶的套餐。
- **所有账户一页看完。** 总览页按币种合计、把最接近告警线的账户排在前面；点卡片直接打开对应
  平台页并选中该账户。
- **告警知道是哪个账户。** 每个账户可以有自己的告警线、月预算和静音；免打扰时段只推迟通知，
  不会丢掉待发状态；连续读取失败会通知，并按账户退避重试。
- **密钥可以测。** 设置页显示密钥是已保存、未设置还是待保存，可立即测试，重复密钥会被拒绝；
  一键备份把数据库、密钥和设置复制到一个目录，下次启动可以恢复。
- **同一平台可以挂多个账户。** 每个 API Key 是一个独立账户，有自己的名字、历史和告警；余额页
  把它们并排显示，设置页可以增删改名。
- **历史留在本机。** 读数写入本地 SQLite，余额页与每张订阅卡片各自画图，可导出 CSV；每个
  平台保留自己的历史。DeepSeek 的服务状态也画在一起：同一批读数上一条状态带，一段一种颜色，
  下方是这段时间的可用率。
- **该提醒时才提醒。** 余额不足（可选仅一次 / 每次都提醒 / 不提醒）、服务状态变化、按当前速度
  会在重置前用光的额度窗口、首次运行尚未配置、数据库被重建。
- **它会告诉你自己过时了。** 每天查一次发布页，有比当前更新的版本就在设置页的版本号旁标出来，
  并按版本提醒一次；这项检查可以关掉。
- **不打扰。** 关闭窗口是收进托盘，只有托盘的「退出」才结束进程；开机自启是一个勾选框；
  重复启动会唤出已在运行的窗口，而不是再开一个。
- **还有一块桌面小工具。** 单独的可执行文件 `dsmon2-widget`：无边框、半透明、可置顶的竖排
  卡片面板，挂在桌面上随时看。每个已配置的余额账户一张卡（余额、今日消耗、消耗速率、曲线），
  每个订阅一张卡（各额度窗口与重置倒计时），最下方一张额度活动热力图（全部订阅合计，或点标签
  看某一家）。底边两角可拖高，内容多就拉长，宽度保持不变。它**只从主程序取数**，自己不查
  API、不读数据库、不碰密钥；主程序没在跑时会明确告诉您，并每 10 秒自动重连。

## 支持平台

| 平台 | 条目 | 读数 |
|---|---|---|
| DeepSeek | `deepseek` | 余额、服务状态、忙时消耗速率 |
| OpenCode Go | `opencode_go` | 5h / 每周 / 每月额度 |
| Command Code | `command_code` | 5h / 每周 / 每月额度 |
| Huawei CodeArts | `codearts` | 总计 / 基础 / 按需 / 赠送积分桶 |
| GLM Coding | `glm_coding_cn`、`glm_coding_global` | 5h / 每周 / 每月额度 |
| GLM Balance | `glm_payg_cn`、`glm_payg_global` | 余额 |
| Kimi | `kimi_token_cn`、`kimi_token_global` | 余额 |
| Kimi For Coding | `kimi_coding_cn`、`kimi_coding_global` | 5h / 每周 / 每月 / 月编程额度 |
| MiniMax | `minimax_token_cn/global`、`minimax_coding_cn/global` | 5h / 每周额度 |
| StepFun | `stepfun_token_cn`、`stepfun_token_global` | 余额 |
| StepFun Step Plan | `stepfun_plan_cn`、`stepfun_plan_global` | 5h / 每周额度或总积分桶 |
| OpenRouter | `openrouter` | 余额（Management Key 或有限额推理 Key） |
| Xiaomi MiMo | `mimo`、`mimo_token_plan` | 余额 / Token Plan 总积分桶 |

每个平台可以挂多个账户，每个账户在设置页有自己的密钥输入框；只有填了密钥的账户才会出现在
侧边栏与订阅页。

## 系统要求

- **Windows** 10 build 19041（20H1）及以上，x64 或 arm64。
- **Linux** kernel 6.1 档及以上——Debian 12 / Ubuntu 24.04 / Fedora 38 起——amd64 或 arm64。
  Wayland 会话下需要 XWayland（原因见下）；中文界面还需要简体中文字体，包内以推荐方式安装，
  英文界面不需要。

## 安装

**[下载最新版](https://github.com/wenyinos/DeepSeekBalanceMonitor/releases/latest)** —— 每个版本的更新
记录里都有一张**按平台与架构分好的下载表**，直接点表里的文件名即可下载该版本的文件；同一条记录里
还附汇总的 `checksums.txt`（含 Linux 与 Windows 全部安装包），可核对 SHA256。

**主程序与桌面小工具各是一个包**：可以只装主程序，也可以两个都装、分别升级。包内已声明应用所需的
依赖：XWayland、OpenGL 与 EGL 为必需，Vulkan 仅在使用可选的 wgpu 渲染器时需要；简体中文字体为推荐；正常安装会自动拉齐字体，英文界面不装
也能用。

## 首次运行

打开设置页，为您使用的平台粘贴密钥即可。密钥落盘前用 AES-256-GCM 加密，密钥文件只有您本人
可读；**不会**写进 `config.json`，也不会离开本机。

界面中英双语，明暗默认跟随系统，切换按钮在侧边栏左下角。

## 数据位置

| 内容 | Linux | Windows |
|---|---|---|
| 配置 | `~/.config/dsmon2/config.json` | `%APPDATA%\dsmon2\config.json` |
| 历史与日志 | `~/.local/state/dsmon2/` | `%APPDATA%\dsmon2\` |
| 密钥 | `dsmon.db` 的 `secure_settings` 表，密钥文件在同一目录 | 同上 |

本版本用自己的目录（`dsmon2`），**绝不写入** 1.x 的 `~/.config/deepseek-balance-monitor`。
设置页可以把 1.x 的密钥与历史导入进来，那个库只会被读取，所以两个版本可以同时使用。
数据页还会显示数据库当前大小，并提供会压缩文件的手动清理（不是只删行）。

## 关于 XWayland

在 Wayland 会话下，应用通过 XWayland 打开窗口。Wayland 不允许应用隐藏自己的窗口、也不允许
自己把窗口唤回（两者都归合成器管），所以「关闭进托盘」会变成任务栏里一个唤不回来的窗口。
经 XWayland 则关闭就是真的收起来，托盘也能真的唤回。

`DSMON_NATIVE_WAYLAND=1` 可要求原生 Wayland 窗口；会话没有 X 显示时会自动回退到原生。

## 从源码构建

```bash
cargo test --workspace --locked
cargo build --release -p dsmon-ui --bin dsmon2 --bin dsmon2-widget   # 主程序 + 桌面小工具
cargo build --release -p dsmon-ui --bin dsmon2 --target aarch64-pc-windows-msvc
cargo run -p dsmon-ui --example widget_preview          # 开发时直接开小工具（不走托盘）
```

工具链为 stable。Linux 包在 Debian 12 容器里构建，以保持 glibc 2.36 基线：

```bash
packaging/build-packages.sh 2.5.1 arm64 target/release/dsmon2 dist
```

本版本的变化见 [CHANGELOG_zh.md](docs/CHANGELOG_zh.md)。
