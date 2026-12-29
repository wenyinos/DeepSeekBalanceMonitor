# 订阅平台接口笔记

Rust 2.x 版当前支持 **10 个平台家族、23 个可添加条目**，权威清单见 `dsmon-core/src/catalog.rs` 的 `PLATFORMS`。

本文件记录各平台的接口细节与解析要点，作为维护依据——改动解析逻辑时先看这里。所有客户端统一使用 `platforms/mod.rs` 中的 `clean_header_token`、`read_limited_text(..., JSON_BODY_LIMIT)`（1 MiB）、`sanitize_message`（含 `sk-` / `tp-` 令牌脱敏）及 `parse_reset_seconds`。

## 总览

| 家族 | 条目 | 指标类型 | 端点 |
|---|---|---|---|
| DeepSeek | `deepseek` | 余额 | `api.deepseek.com/user/balance` |
| OpenCode Go | `opencode_go` | 额度窗口 | `opencode.ai/console/api/go/status`（回退 `/inference/go/v1/usage` → `/zen/go/v1/usage`） |
| Command Code | `command_code` | 额度窗口 | `api.commandcode.ai/alpha/{whoami,billing/credits,billing/subscriptions,usage/summary}` |
| Huawei CodeArts | `codearts` | 积分桶 | `snap-access.cn-north-4.myhuaweicloud.com/snap-manager/v1/statistics/plugin` |
| GLM Coding | `glm_coding_cn`、`glm_coding_global` | 额度窗口 | `open.bigmodel.cn` / `api.z.ai` `/api/monitor/usage/quota/limit` |
| GLM Balance | `glm_payg_cn`、`glm_payg_global` | 余额 | `open.bigmodel.cn` / `api.z.ai` `/api/biz/account/query-customer-account-report` |
| Kimi Balance | `kimi_token_cn`、`kimi_token_global` | 余额 | `api.moonshot.cn` / `api.moonshot.ai` `/v1/users/me/balance` |
| Kimi For Coding | `kimi_coding_cn`、`kimi_coding_global` | 额度窗口 | `api.kimi.com` / `api.kimi.ai` `/coding/v1/usages` |
| MiniMax | `minimax_token_cn/global`、`minimax_coding_cn/global` | 额度窗口 | `api./www.minimaxi.com` / `api./www.minimax.io` |
| StepFun Balance | `stepfun_token_cn`、`stepfun_token_global` | 余额 | `api.stepfun.com` / `api.stepfun.ai` `/v1/accounts` |
| StepFun Step Plan | `stepfun_plan_cn`、`stepfun_plan_global` | 额度窗口/积分桶 | `api.stepfun.com` / `api.stepfun.ai` `/step_plan/v1/usage` |
| OpenRouter | `openrouter` | 余额（派生） | `openrouter.ai/api/v1/credits`（403 回退 `/api/v1/key`） |
| Xiaomi MiMo | `mimo`、`mimo_token_plan` | 余额 / 积分桶 | `api.xiaomimimo.com/v1/platform/balance` / `token-plan-cn.xiaomimimo.com/v1/platform/token_plan` |

各平台对应的 Rust 模块：

| 家族 | Rust 模块 |
|---|---|
| DeepSeek | `dsmon-core/src/platforms/deepseek.rs` |
| OpenCode Go | `dsmon-core/src/platforms/opencode_go.rs` |
| Command Code | `dsmon-core/src/platforms/command_code.rs` |
| Huawei CodeArts | `dsmon-core/src/platforms/codearts.rs` |
| GLM Coding / Balance | `dsmon-core/src/platforms/glm.rs` |
| Kimi Balance / Coding | `dsmon-core/src/platforms/kimi.rs` |
| MiniMax | `dsmon-core/src/platforms/minimax.rs` |
| StepFun Balance / Step Plan | `dsmon-core/src/platforms/stepfun.rs` |
| OpenRouter | `dsmon-core/src/platforms/openrouter.rs` |
| Xiaomi MiMo | `dsmon-core/src/platforms/mimo.rs` |

额度窗口在 Rust 侧统一为 `model::PackageQuota`（窗口名 → `QuotaWindow`），窗口名与各自在 `catalog::PlatformMeta::windows` 里声明的一致。

---

## 各平台实现要点

### DeepSeek

- `GET https://api.deepseek.com/user/balance`，`Authorization: Bearer <key>`。
- 不拿 `is_available` 判定 Key 失效（401/403 才报错）；负桶钳制为 0 后重新累加 `total_balance`。
- 多币种账户只要存在至少一个 `total_balance > 0` 的币种，自动过滤掉 `0` 余额空钱包（防止纯 USD 账号被 `CNY=0` 抢占托盘或误告警）。

### OpenCode Go

- 首选 Console 状态接口：`GET https://opencode.ai/console/api/go/status`（微美分精确值，`1 USD = 100,000,000 micro-cents`）。
- 任一失败回退公开接口：首选现行 `GET https://opencode.ai/inference/go/v1/usage`，仅 404 时再试旧 `GET https://opencode.ai/zen/go/v1/usage`；公开端点按窗口逐项容错解析，403 明确提示「无有效 Go 订阅」。
- 滚动窗口（`5h`、`weekly` 及公开端点任一窗口）在用量为 `0` 时丢弃上游占位 `resetsAt`，避免假倒计时；Console 的月度窗口保留真实 `endsAt`。

### Command Code

- 依次请求 4 个 `/alpha` 控制面端点：
  1. `GET /alpha/whoami?limits=1`（提取 `org.id`）
  2. `GET /alpha/billing/credits[?orgId=...]`（读取 `monthlyCredits` / `purchasedCredits` / `freeCredits`，兼容顶层与嵌套 `credits.windowLimits`）
  3. `GET /alpha/billing/subscriptions[?orgId=...]`（提取 `currentPeriodStart` / `currentPeriodEnd`）
  4. `GET /alpha/usage/summary[?since=<start>&orgId=...]`（读取真实本期花费 `totalCost`）
- 仅当 `windowLimits.limited == true` 且 `cap > 0` 时产出 `5h` / `weekly`；`resetAt` 兼容 ISO 8601 字符串与秒/毫秒数字时间戳。
- 月度总池 = `totalCost + monthlyCredits + purchasedCredits + freeCredits`（不再依赖硬编码档位表）；全部为 0 时标记为 `100%` 已用。

### Huawei CodeArts

- 认证：AK/SK，华为云 `SDK-HMAC-SHA256`；`GET https://snap-access.cn-north-4.myhuaweicloud.com/snap-manager/v1/statistics/plugin`。
- 响应 `data.metrics[]` 映射为 `total` / `basic` / `on_demand` / `bonus` 积分桶。
- `ak` 经过 `clean_header_token` 清洗，响应体走 1 MiB 限流读取。

### GLM Coding & GLM Balance

- Coding Plan：`GET {open.bigmodel.cn | api.z.ai}/api/monitor/usage/quota/limit`。
- Balance：`GET {open.bigmodel.cn | api.z.ai}/api/biz/account/query-customer-account-report`（CN → CNY，Global → USD，优先取 `availableBalance`，缺失回退 `balance`）。
- 请求默认发送**裸 Key** + `Accept-Language: en-US,en`，仅在 `401` 时回退 `Bearer <key>` 重试一次。
- 窗口分类：大小写不敏感匹配 `TOKENS_LIMIT` / `CREDIT_LIMIT`，优先按 `unit` 字段（`3` → `5h`，`6` → `weekly`，不绑 `number`）；缺 `unit` 或未知值时，无 `nextResetTime` 优先归 `5h`，其余按 `nextResetTime` 升序兜底；`TIME_LIMIT` → `monthly`。
- 信封校验：`success == false` 或 `code`（存在时）∉ `{0, 200}` 报错；若为「无 Coding Plan」业务错误则提示改用 GLM Balance。

### Kimi Balance & Kimi For Coding

- 按量余额：`GET {api.moonshot.cn | api.moonshot.ai}/v1/users/me/balance`（CN → CNY，Global → USD；Key 与区域绑定）。
- 套餐额度：`GET {api.kimi.com | api.kimi.ai}/coding/v1/usages`。优先保留旧计数窗口（`limits[].detail` → `5h`，`usage` → `weekly`），再用新比例字段 `usages.{limit_5h,limit_7d,limit_month_total,limit_month_code}.used_ratio` 补齐缺失窗口（`monthly_code` 为月编程额度独立桶）。

### MiniMax

- Coding Plan 首选 `api.minimaxi.com` / `api.minimax.io`（`www.` 兜底）；Token Plan 首选 `www.minimaxi.com` / `www.minimax.io`（`api.` 兜底）。
- 仅在传输错误或 404 时切换备用主机；业务错误（`base_resp.status_code != 0`）不再无效重试。
- `model_remains` 优先取 `model_name == "general"`；无 `general` 时跳过 `video` / `speech` / `music` / `image` 等非文本媒体模型，全为媒体模型则报错。
- 百分比字段改为可选：`current_weekly_status == 3`（无周限额）时跳过 `weekly`；`status == 2`（周额度已耗尽）时保留 `100%` 已用。

### StepFun Balance & StepFun Step Plan

- 按量余额：`GET {api.stepfun.com | api.stepfun.ai}/v1/accounts`（校验 `balance` 字段必须存在且有限）。
- Step Plan：`GET {api.stepfun.com | api.stepfun.ai}/step_plan/v1/usage`（校验 `schema_version == 1`）：
  - `plan.family == "coding"`：解析 `quota.windows[]` 中 `limited == true` 的 `five_hour` / `weekly` 百分比窗口；
  - `plan.family == "token"`：聚合 `quota.credit_buckets[]`（优先 `subscription`，无则 `topup`）映射为 `total` 积分池；
  - `plan.family == "none"`：返回 `quota.reason` 或未订阅提示。

### OpenRouter

- 首选 `GET https://openrouter.ai/api/v1/credits`（Management Key），强制要求 `total_credits` 与 `total_usage` 存在且有限。
- `401` 直接报 Key 无效；`403` 自动回退 `GET https://openrouter.ai/api/v1/key` 读取有限额普通 Key 的 `limit` / `limit_remaining`（无限额普通 Key 给出清晰提示）。

### Xiaomi MiMo

- 按量余额（`mimo`，`sk-` Key）：`GET https://api.xiaomimimo.com/v1/platform/balance`。口径 `total_available - frozen_balance`（`is_available: false` 不算 Key 失效）；多币种存在正余额时过滤空钱包。
- Token Plan（`mimo_token_plan`，`tp-` Key）：`GET https://token-plan-cn.xiaomimimo.com/v1/platform/token_plan`。两套域名与 Key 互不互通；`quota.{used_credits,total_credits,remaining_credits}` 映射到 `total` 窗口，`period.end_at` 为 UTC `YYYY-MM-DD HH:mm:ss` 格式。
- 401 分别提示使用 `sk-` / `tp-` Key；403 提示地区不支持或被风控拦截。
