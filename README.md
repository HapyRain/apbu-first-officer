# APBU First Officer · 《ALL PASSENGERS BUCKLE UP》飞行副驾

**简体中文** | [English](README_EN.md)

**v0.2.1** · **MIT License** · Rust 桌面飞行导航副驾

![APBU First Officer Hero Banner](docs/images/banner.jpg)

> **实机演示（Bilibili）**：[点击观看实机演示（BV1Kt1ZzuERM）](https://www.bilibili.com/video/BV1Kt1ZzuERM)
> *注：视频录制于 **v0.1.1**；当前 **v0.2.1** 已在此基础上支持完整**中英双语界面、航空缩写 HUD 与单一专业英文语音包（`pro_nav_en`）**，并升级为自然整句 `km/h` 播报与起飞机场/难度简报。*

**APBU First Officer** 是为《ALL PASSENGERS BUCKLE UP》Demo（开发商 / 发行商 **Bonkworks**，UE 5.8）打造的**非官方**语音与 HUD 副驾：玻璃座舱风格迷你悬浮条 + 中/英文双语界面与语音播报（起降检查单、起飞机场与难度简报、航线前瞻与偏航导航、巡航 `km/h` 定时控速、进近规划、险情预警与着陆评价）。

> **命名说明**：APBU = *ALL PASSENGERS BUCKLE UP* 的常见缩写；First Officer 即航空里的「副驾」。App ID（`APBUFirstOfficer.App`）、配置/数据目录（`%APPDATA%\APBUFirstOfficer` / `%LOCALAPPDATA%\APBUFirstOfficer`）、日志前缀（`apbu-first-officer`）、诊断包与单实例/开机自启标识均已统一为新名称。仅内部 Rust crate 名（`tj-*`）与游戏工程/进程名 `TrashJet-Win64-Shipping.exe` 沿用 `tj` / `TrashJet` 前缀（源自游戏内虚构廉航「Trash Jets」，**并非开发商名称**）。
>
> **非官方声明**：本项目是第三方爱好者作品，与 Bonkworks 无关联、未获其背书；游戏名称与相关商标归其权利人所有。仓库与发布包不包含游戏本体、游戏素材或官方美术资源。
>
> **只读与隐私**：APBU First Officer 是纯外部只读工具——只以 `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` 权限配合 `ReadProcessMemory` 读取游戏遥测，**不注入、不写内存、不改游戏文件**，运行时也不发起任何网络请求；语音在本地离线播放。

## 功能亮点

![HUD 与航线前瞻导航概念图](docs/images/hud_lookahead.jpg)

*概念示意图：顶部透明悬浮条与航线前瞻（山脊爬升引导 / 雷暴云绕飞）。*

- **玻璃座舱悬浮条（HUD）**：固定贴合游戏顶部、锁定态点击穿透；支持中文与航空标准英文缩写（`DOOR` / `BELT` / `GEAR` / `FLAP` / `AP`、`FU` / `HL`、`CRZ` / `APP` / `TURB` / `STRM` 等），展示角色信标、里程 / `ETA` / `HDG` 航向、登机未系带提醒、威胁雷达方位与逼近速率、三段流水转向箭头与中心偏距尺、天气微徽章、高度 / 时速（`km/h`）/ 升降率（`m/s`）、油量与机身双细条、5 项检查单状态灯，以及带实时声波律动的字幕胶囊。
- **车机级前瞻导航与自然整句播报**：
  - 起飞阶段自动播报目的机场官方名与主要航线难度（覆盖全部 7 座官方机场，如 `嘿哈国际机场` / `Yeehaw Intl`）；提前播报前方航路弯道、山脊爬升建议、雷暴 / 结冰 / 湍流 / 气穴区、巡航 `km/h` 定时报速（`10 km/h` 档位）与偏快偏慢提醒，以及进近前减速 / 下降 / 夜航 / 高危简报。
  - **专业中文（`pro_nav`）**与**专业英文（`pro_nav_en`）**均内置 **173 条**自然整句/双分句语音（零单字数字拼接，双分句间 `80 ms` 软停顿，运行时按压缩 OGG 缓存并按需解码）；**搞怪副驾（`meme_copilot`，仅中文）**保留潮流梗整句并在字幕同步显示精确数值。
- **独立设置窗（Obsidian Cockpit · 5 页签 · 中英双语）**：
  - **概览**：实时连接状态、当前座位/阶段、遥测详情、语音包状态与诊断包导出。
  - **语音与播报**：热切换专业导航 / 搞怪副驾（英文模式固定单一专业英音包 `pro_nav_en`）、播报档位、音量、提示音与 5 类独立开关。
  - **车机悬浮条**：内置实时预览舞台，实时调整透明度、缩放与锁定位。
  - **快捷键与常规**：立体键帽录制与真实冲突提示、界面/语音语言切换（侧边栏底部也提供 `中文 | EN` 快捷切换）、开机自启与重看引导。
  - **关于**：应用 ID（`APBUFirstOfficer.App`）、作者（`HapyRain`）、开源协议及**当前 EXE 完整 SHA-256 指纹**一键复制。
- **分级原创航空提示音**（48 kHz 纯 Rust 合成，零前导延迟，播完即止）：

![三套离线语音包概念图](docs/images/voice_packs.jpg)

*概念示意图：三套离线语音包——专业中文导航（`pro_nav`）、搞怪副驾（`meme_copilot`）、专业英文导航（`pro_nav_en`）。*

| 级别 | 文件 | 风格 | 适用范围 |
|---|---|---|---|
| P2 / P3 | `assets/earcons/p2_chime.ogg` | A1 · ARINC 715 D5 单声轻叮 | 常规导航、检查单与提示 |
| P1 | `assets/earcons/p1_alert.ogg` | B2 · 波音风双短音 Master Caution | 重要注意（鸟群、跳闸、结冰等） |
| P0 | `assets/earcons/p0_alarm.ogg` | C1 · 空客风双响 CRC 主警报 | 紧急告警（近地、失速、失火、失压、引擎失效） |

## 2 分钟快速上手

1. 解压绿色版 `APBU-First-Officer-v0.2.1-win64-portable.zip`（内含 `apbu-first-officer.exe`、`assets\`、`portable.flag`、`README.txt`、`LICENSE`、`THIRD_PARTY_LICENSES.md`；配置与日志保存在同目录 `data\`）。请保持 `assets\` 与 `apbu-first-officer.exe` 同目录，否则语音包无法加载（设置页会提示「语音包异常」）。
   - 若发布页同时提供 `APBU-First-Officer-v0.2.1-win64-setup.exe`，也可使用安装程序（由仓库内 `packaging\installer.iss` 通过 Inno Setup 6.5+ 构建；未随附时可用下面的脚本自行生成）。
2. 首次启动按 3 步向导完成设置（功能介绍 → 显示准备 → 风格与起飞）。
3. 在游戏中将显示模式设为 **「无边框窗口化」**（游戏设置 → 显示 → 窗口模式）。全屏独占会遮盖悬浮窗（语音播报不受影响）。
4. 进入游戏坐上主驾 / 副驾位，悬浮条自动浮出并开始播报。

### 系统要求

- Windows 10 / 11 x64（仅支持 64 位 Windows；源码构建需见下文 Rust 版本要求）。
- 显卡与驱动支持 OpenGL 2.0+（HUD 使用 eframe/glow 透明渲染）。
- 游戏需运行在「无边框窗口化」模式；游戏若以管理员身份启动，请参考下方「提示权限不足」。
- 技术说明：助手自动识别并只读附着游戏进程 `TrashJet-Win64-Shipping.exe`（游戏内虚构航司「Trash Jets」得名，非开发商名）；当前反射/校验针对《ALL PASSENGERS BUCKLE UP》Demo（UE 5.8）构建，游戏更新后若结构不匹配会提示「当前游戏版本暂未适配」并停止播报，不会乱报。

### 发布资产说明（v0.2.1）

| 文件 | 说明 |
|---|---|
| `APBU-First-Officer-v0.2.1-win64-portable.zip` | 绿色版，已内置 3 套语音包共 **443 条整句 + 346 条动态整句/分句**（789 个语音文件，详见音频说明） |
| `SHA256SUMS.txt` | 发布包校验和：`*.zip` 与（若构建）`*-setup.exe` 的文件哈希，以及 zip 内 `apbu-first-officer.exe` 的哈希 |
| `APBU-First-Officer-v0.2.1-win64-setup.exe`（可选） | 仅当维护者本机装有 Inno Setup 6.5+ 时由 `packaging\build_release.ps1` 生成 |

## 默认全局快捷键

| 快捷键 | 功能 |
|---|---|
| `Ctrl+Alt+Shift+M` | 一键静音 / 取消静音（多一个 Shift，避免与常见输入法/软件占用的 `Ctrl+Alt+M` 冲突） |
| `Ctrl+Alt+H` | 显示 / 隐藏悬浮条 |
| `Ctrl+Alt+L` | 解锁 / 锁定悬浮条拖动 |
| `Ctrl+Alt+V` | 切换语音风格 |
| `Ctrl+Alt+G` | 切换播报档位（极简 / 标准 / 详细） |

可在「设置 → 快捷键与常规」中修改；若被其他软件占用会如实标红提示，其余热键不受影响。录制新快捷键时请勿按 Windows 徽标键（Win 组合键无法可靠录制，会被拒绝）。

## 离线回放模式（开发 / QA）

```powershell
apbu-first-officer.exe --replay logs\run5_multi2_snap.log --speed 3.0 --start-sec 705 --role pilot
```

常用参数：`--replay <path>`（路径不存在时设置页会提示「回放文件打开失败」）、`--speed <0.25..=16.0>`、`--start-sec <s>`、`--role <auto|pilot|copilot>`、`--no-audio`、`--silent`（静默驻留托盘）、`--reset-hud`（重置悬浮条位置）。

## 仓库结构

```text
apbu-first-officer/
├─ Cargo.toml / Cargo.lock     # Rust 2021 workspace（统一版本 0.2.1，MSRV 1.89；crate 名沿用 tj-*）
├─ crates/
│  ├─ tj-core/                 # 纯领域逻辑、遥测契约、导航/检查单/险情检测器、回放器、语音词元
│  ├─ tj-reader/               # Windows 遥测采样与 UE 5.8 反射定位
│  ├─ tj-audio/                # rodio 播放引擎、优先级队列、WASAPI 监听、提示音合成
│  ├─ tj-app/                  # 桌面覆盖层 HUD、设置窗、新手引导、托盘/热键、诊断脱敏
│  └─ tj-voicegen/             # 开发者离线语音包构建 CLI（仅开发端依赖 tokio/reqwest）
├─ assets/                     # 原创提示音、图标与语音包 manifest（不含合成 .ogg）
├─ docs/images/                # README 宣传概念图（不随发布包分发）
├─ logs/                       # 4 份黄金回放测试样本（cargo test 依赖）
├─ packaging/                  # 打包脚本、Inno Setup 脚本与简体中文语言文件、图标生成器与 exe manifest
├─ .github/workflows/ci.yml    # Windows CI：cargo test + clippy -D warnings
├─ LICENSE / THIRD_PARTY_LICENSES.md
└─ README.md
```

## 从源码构建

需要 **Rust 1.89 或更新**（stable，MSVC 工具链；`egui/eframe 0.33` 要求 1.88，`uuid 1.30` 要求 1.89）与 VS 2022 C++ Build Tools（release 构建需在含 `rc.exe` 的 Developer PowerShell 中运行）。

```powershell
cargo test --workspace
cargo build --release -p tj-app                                      # 产出 target\release\apbu-first-officer.exe
powershell -ExecutionPolicy Bypass -File packaging\build_release.ps1 # 绿色版 ZIP + (可选) 安装包 + SHA256SUMS
```

`build_release.ps1` 会从当前源码重建 `tj-voicegen` 并执行 `check --pack all --strict --require-clips`：如果 `assets/voicepacks/*/clips` 或 `tokens` 缺少任何 `.ogg`，打包会直接失败，避免产出无声的发布包。请先生成语音包（见下节）。可选安装包需要本机安装 Inno Setup 6.5+（脚本自带简体中文语言文件 `packaging\ChineseSimplified.isl`）。

### 生成语音包（源码构建用户 / 开发者）

本仓库仅提交语音文案配置（`manifest.toml`）与原创程序化提示音（`assets/earcons/*.ogg`），**源码仓库不包含合成语音文件**（`assets/voicepacks/*/{clips,tokens}/*.ogg` 已被 `.gitignore` 排除）。从源码构建后可按需本地生成：

```powershell
cargo run -p tj-voicegen -- check --pack all --strict                 # 只校验 manifest；加 --require-clips 同时校验磁盘音频
cargo run -p tj-voicegen -- earcons
# 离线占位音（无需密钥，立即可用）：
cargo run -p tj-voicegen -- build --pack all --provider stub
# 正式中文音（豆包 Seed-TTS 3.0，需自行设置 DOUBAO_API_KEY）：
cargo run -p tj-voicegen -- build --pack pro-nav --provider doubao-3
cargo run -p tj-voicegen -- build --pack meme-copilot --provider doubao-3
# 正式英文音（豆包 Seed-TTS 2.0，单一专业英音女声）：
cargo run -p tj-voicegen -- build --pack pro-nav-en --provider doubao-v3
```

## 常见问题

- **悬浮条被游戏挡住**：将游戏切换为「无边框窗口化」；双屏可用 `Ctrl+Alt+L` 解锁后拖到副屏。调整缩放后顶部居中会自动保持居中，自定义位置会自动夹回屏幕内。
- **听不到声音 / 设置页显示「语音包异常」**：确认 `assets\` 与 `apbu-first-officer.exe` 同目录且完整（`assets\voicepacks\pro_nav\manifest.toml` 等存在）；检查是否静音（托盘 / `Ctrl+Alt+Shift+M`）、音量、系统默认输出设备；设置页可点「重连音频」。
- **提示「游戏版本暂未适配」**：等待更新，并在设置页「导出诊断包 (.zip)」反馈。诊断包包含 `system_info.txt` 环境摘要、脱敏后的 `config.toml`、移除 `by_pid` 表的 `scan_cache.json`，以及最近 1–3 份 `.log` 尾部；导出时会自动脱敏用户目录、用户名、计算机名、本地路径前缀、UNC 共享路径、IPv4 地址，以及进程 / 线程 / 窗口 / 句柄编号和内存地址数值（`pid=`、`tid=`、`base=0x…` 等）。
- **提示「权限不足」**：游戏以管理员身份运行，而本程序以普通权限（asInvoker）启动。请优先以普通权限重启游戏/Steam；若无法重启，也可右键以管理员身份运行 APBU First Officer。
- **Windows SmartScreen 提示**：未签名的新程序首次运行可能被拦截，点击「更多信息 → 仍要运行」。校验方式：下载后的 zip 哈希应与发布页 `SHA256SUMS.txt` 中的 `APBU-First-Officer-v0.2.1-win64-portable.zip` 行一致；解压出的 `apbu-first-officer.exe` 哈希应与 `SHA256SUMS.txt` 中的 `apbu-first-officer.exe` 行、以及程序内「设置 → 关于」显示的 EXE SHA-256 指纹一致。


## 关于反馈

- **如果你在使用过程中发现问题或 BUG**：欢迎提 Issues，或发送邮箱：949140960@qq.com

## 开源许可与致谢

本项目由 [HapyRain](https://github.com/HapyRain) 维护，仓库地址：<https://github.com/HapyRain/apbu-first-officer>，采用 [MIT License](LICENSE) 开源（`Copyright (c) 2026 HapyRain`）。第三方依赖与内嵌字体的许可信息见 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)。

> **音频说明**：`assets/earcons/*.ogg` 为本项目原创程序化合成提示音，可随仓库自由分发。第三方 TTS 合成语音文件（`assets/voicepacks/*/{clips,tokens}/*.ogg`）不提交到 Git 仓库，但**发布页的绿色版 zip 已内置由 `tj-voicegen` 预先合成好的语音文件**（当前版本：`pro_nav` 141 条整句 + 173 条自然句库、`meme_copilot` 180 条整句、`pro_nav_en` 122 条整句 + 173 条英文自然句库，共 **789 个**语音文件 + 3 个原创提示音）；自行生成或再分发这些合成语音时，请遵守对应 TTS 服务条款。

感谢 Rust、`egui`/`eframe`、`rodio`、`tray-icon`、`global-hotkey`、`windows-rs`、`sha2`、`zip` 等开源项目。
