# DeepSeek Balance Monitor 2.5.1

A desktop application for Windows and Linux that keeps an eye on your DeepSeek account — and on
the other providers it knows — from the system tray. One Rust application, one user interface,
both platforms.

[中文版](README_zh.md)

**2.5.1** audits and fixes quota/balance detection across all providers against `cc-switch`, and
expands support to **23 entries across 10 families**: adds **Xiaomi MiMo** (pay-as-you-go and Token
Plan with `tp-` redaction), **Kimi For Coding** (with independent `monthly_code` bucket), **StepFun
Step Plan**, and **GLM Balance**; fixes GLM `unit`-based window detection, MiniMax weekly-status
and media-model filtering, Command Code's 4-step `/alpha` flow, OpenCode Go's `/inference/go/v1/usage`
fallback and `0%` placeholder resets, and DeepSeek empty-wallet filtering; adds OpenRouter
`/api/v1/key` fallback on `403`; enforces bounded 1 MiB reads and token redaction uniformly;
adds drag-to-reorder desktop widget cards in Settings; and fixes odd subscription cards spanning
full width as well as clipped long reset countdowns.

**2.5.0** redesigns the main window for higher density and clearer onboarding: navigation and
buttons now use crisp painted vector icons instead of missing-glyph characters; Settings moves to
three icon tabs with a 3-step setup guide and direct console links for obtaining keys; Overview,
Balance and Subscriptions remove spare whitespace; and each subscription uses a single compact card
combining quota bars with a billing-cycle bar chart, manual per-account monthly reset day (1–31),
and fixed CodeArts / MiniMax chart queries via `primary_window()`.

<details>
<summary>Earlier versions (2.4.7 – 2.4.1)</summary>

**2.4.7** fixes desktop widget overflow and overlap under locked widths: cards and the panel frame
account for `inner_margin` plus stroke width, package windows use fixed-column rows with short
labels, the activity card wraps account tabs by measured pixel width above a two-column stats,
legend and 7×5 heat map layout, platform group fold arrows are drawn as vectors, and both release
workflows now write the same complete release notes. It also tightens credential feedback: a new
account whose key already belongs to another account is refused next to the AK/SK fields, and
settings notices appear in the card that produced them.

**2.4.6** completes the follow-up engineering pass: network polling is capped at four parallel
fetches, snapshots carry a revision that wakes the interface and gates tray/alert work, the large
storage/widget/app/notify files are split by responsibility, and CI runs fmt plus a zero-warning
clippy gate.

**2.4.5** is a full reliability and density pass: account-correct consumption history, atomic
configuration writes, safer backup/restore, a reusable HTTP client with bounded responses, a
five-week activity heat map, a compact one-line-per-window widget layout, and expanded CI gates.
The desktop widget and the main window share the same payload and wording throughout.

**2.4.3** reads OpenCode Go's quota from the Console's own Go status endpoint, which reports exact
`usedMicroCents` / `limitMicroCents` values, so the five-hour, weekly and monthly percentages keep
their decimal part. If that internal endpoint is unavailable the public usage endpoint is used
as-is — its integer percentages, with no local estimation. The old refinement model is gone.

**2.4.2** adds Huawei Cloud CodeArts. Enter only its AK and SK on the settings page; the
subscription card shows the total, basic, on-demand and bonus credit buckets. The request is
signed locally with `SDK-HMAC-SHA256` — no local proxy, environment variable or separate login
is involved. The desktop widget reads the same payload, so the same buckets appear there.

**2.4.1** switched both windows to the glow (OpenGL) renderer: the wgpu backend eframe 0.36
defaults to runs on D3D12 and cost each process about 300 MB of working set on Windows. Set
`DSMON_RENDERER=wgpu` to fall back on machines without usable OpenGL (remote desktops, some
virtual machines).

</details>

![Overview and desktop widget](assets/preview_overview.png)

## What it does

- **The reading is always in sight.** The tray icon carries the balance and turns colour with
  the state of the account; the tooltip spells out the figure. A click raises a summary: the
  balance, the burn rate, the service state, and how long ago the reading was taken.
- **Every provider in one window.** Twenty-three entries across ten families, in two kinds:
  accounts with a balance, and plans with quota windows or credit buckets.
- **Every account on one page.** The overview adds balances up per currency and puts the accounts
  closest to their line first; a card opens the platform page with that account selected.
- **Alerts that know which account.** Each account has its own line, monthly cap and mute; quiet
  hours postpone notifications without losing them, and repeated read failures are announced and
  retried with a backoff.
- **Keys you can test.** The settings page says whether a key is stored, tests it on demand, and
  refuses one already used by another account. A one-click backup copies the database, key and
  settings into a folder that can be restored on the next start.
- **Several keys per provider.** A provider can hold more than one account: each key is its own
  account with a name, its own history and its own alerts, and the balance page shows them side
  by side. Accounts are added, renamed and removed on the settings page.
- **History that stays on your machine.** Readings go into a local SQLite database, charted on
  the balance page and on each subscription card, and exportable to CSV. Every provider keeps
  its own history; DeepSeek's service status is charted with it, as a band of one colour per
  status across the same readings and the share of the window that was healthy.
- **Alerts when they are worth raising.** A low balance (once, every time, or never), a service
  status that moved, a plan window whose pace would spend it before it resets, a first run with
  nothing configured, a database that had to be rebuilt.
- **It says when it has been superseded.** The release page is asked once a day, and a newer
  version than the one running is marked on the settings page and announced once. The check can
  be switched off.
- **Out of the way.** Closing the window leaves it in the tray, and only the tray's quit entry
  ends the process. Starting with the session is a checkbox. Launching a second copy raises the
  window of the one already running instead of starting another.
- **A desktop widget as well.** A separate executable, `dsmon2-widget`: a frameless, translucent,
  always-on-top column of cards that sits on the desktop. One card per configured balance provider
  (balance, today's spending, burn rate, curve), one per subscription (each quota window with its
  reset countdown), and a heat map of the last twelve weeks at the bottom — every subscription
  added up, or any single one from its tabs. The bottom corners drag the height, so a long column
  fits; the width stays put. It **reads from the application only**: no API calls, no database and
  no keys of its own, and it says so plainly while the application is not running, reconnecting
  every ten seconds.

## Providers

| Provider | Entries | Reading |
|---|---|---|
| DeepSeek | `deepseek` | balance, service status, burn rate |
| OpenCode Go | `opencode_go` | 5h / weekly / monthly quota |
| Command Code | `command_code` | 5h / weekly / monthly quota |
| Huawei CodeArts | `codearts` | total / basic / on-demand / bonus credit buckets |
| GLM Coding | `glm_coding_cn`, `glm_coding_global` | 5h / weekly / monthly quota |
| GLM Balance | `glm_payg_cn`, `glm_payg_global` | balance |
| Kimi | `kimi_token_cn`, `kimi_token_global` | balance |
| Kimi For Coding | `kimi_coding_cn`, `kimi_coding_global` | 5h / weekly / monthly / monthly-code quota |
| MiniMax | `minimax_token_cn/global`, `minimax_coding_cn/global` | 5h / weekly quota |
| StepFun | `stepfun_token_cn`, `stepfun_token_global` | balance |
| StepFun Step Plan | `stepfun_plan_cn`, `stepfun_plan_global` | 5h / weekly quota or credit pool |
| OpenRouter | `openrouter` | balance (management key or capped inference key) |
| Xiaomi MiMo | `mimo`, `mimo_token_plan` | balance / Token Plan credit pool |

Each provider can hold several accounts, each with its own key field on the settings page. Only
the accounts that hold a key appear in the sidebar and on the subscription page.

## Requirements

- **Windows** 10 build 19041 (20H1) or later, x64 or arm64.
- **Linux** kernel 6.1 era or later — Debian 12, Ubuntu 24.04, Fedora 38 and up — amd64 or
  arm64. On a Wayland session XWayland is required (see below); the Chinese interface also needs
  a Simplified Chinese font, which the packages recommend. The English interface needs none.

## Install

**[Download the latest release](https://github.com/wenyinos/DeepSeekBalanceMonitor/releases/latest)** —
each release's notes carry a download table split by platform and architecture, with a link on every
file name, plus `checksums.txt` (covering all Linux and Windows packages) in the same release for verifying SHA256.

The application and the **desktop widget** are packaged apart: install the application alone, or
both, and upgrade the two separately. XWayland, OpenGL and EGL are required; Vulkan is only needed
for the opt-in wgpu renderer, and a Simplified Chinese font
is recommended, so a normal install pulls it in while the English interface works without one.

## First run

Open the settings page and paste a key for whichever provider you use. Keys are encrypted with
AES-256-GCM before they touch the disk, with a key file only your user can read; they are never
written to `config.json` and never leave the machine.

The interface is bilingual (Chinese and English), the scheme follows the desktop by default,
and the day/night switch sits at the bottom of the sidebar.

## Where things are kept

| What | Linux | Windows |
|---|---|---|
| Configuration | `~/.config/dsmon2/config.json` | `%APPDATA%\dsmon2\config.json` |
| History and log | `~/.local/state/dsmon2/` | `%APPDATA%\dsmon2\` |
| Keys | `secure_settings` table in `dsmon.db`, key file beside it | same |

This version keeps its own directory (`dsmon2`) and never writes to 1.x's
`~/.config/deepseek-balance-monitor`. The settings page can import keys and history from the 1.x
build; that database is only ever read, so both versions keep working side by side. The data page also shows the size of the
database and offers a cleanup that compacts the file rather than only deleting rows.

## About XWayland

On a Wayland session the window opens through XWayland. Wayland does not let an application
hide its own window or bring it back — the compositor owns both — so closing to the tray would
leave a window in the task bar that could not be called back. Through XWayland a close really
does put the window away, and the tray really does bring it back.

`DSMON_NATIVE_WAYLAND=1` asks for a native Wayland window instead; a session with no X display
falls back to it on its own.

## Build from source

```bash
cargo test --workspace --locked
cargo build --release -p dsmon-ui --bin dsmon2 --bin dsmon2-widget   # app + desktop widget
cargo build --release -p dsmon-ui --bin dsmon2 --target aarch64-pc-windows-msvc
cargo run -p dsmon-ui --example widget_preview          # the widget on its own, no tray
```

Toolchain: stable. The Linux packages are built in a Debian 12 container so the binary keeps a
glibc 2.36 floor:

```bash
packaging/build-packages.sh 2.5.1 arm64 target/release/dsmon2 dist
```

See [CHANGELOG.md](docs/CHANGELOG.md) for what changed in this version.
