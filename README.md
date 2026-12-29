# APBU First Officer

**简体中文** | [English](README_EN.md)

**v1.0.1** · **MIT License** · Windows 10/11 x64 · Rust 桌面飞行导航副驾

![APBU First Officer Hero Banner](docs/images/banner.jpg)

> **实机演示（Bilibili）**：[BV1Kt1ZzuERM](https://www.bilibili.com/video/BV1Kt1ZzuERM)（录制于 v0.1.1；**v1.0.1** 已支持中英双语界面与语音、公麦播报（虚拟麦克风）、航空缩写 HUD、深浅双主题、自然整句 `km/h` 播报与起飞简报）。

为《ALL PASSENGERS BUCKLE UP》Demo（Bonkworks，UE 5.8）打造的**非官方**语音与 HUD 副驾。纯外部只读（仅 `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` + `ReadProcessMemory`，不注入、不改文件、无运行时联网），所有语音离线播放。

> 内部 crate（`tj-*`）与游戏进程名 `TrashJet-Win64-Shipping.exe` 沿用游戏内虚构航司「Trash Jets」前缀；本项目与 Bonkworks 无关联，仓库不含任何游戏素材。

## 核心亮点

![HUD 与航线前瞻导航概念图](docs/images/hud_lookahead.jpg)

- **玻璃座舱 HUD**：顶部贴合、锁定态点击穿透；支持中文与航空缩写（`DOOR` / `BELT` / `GEAR` / `FLAP` / `AP`、`FU` / `HL`），实时显示角色、里程 / `ETA` / `HDG`、偏航箭头、威胁雷达、天气徽章、高度 / 时速（`km/h`）/ 升降率、油量与机身条、5 灯检查单及声波字幕。
- **前瞻导航与自然整句播报**：起飞简报目的机场与难度（覆盖 7 座官方机场），提前播报弯道、山脊爬升、恶劣天气、巡航 `km/h` 控速（`10 km/h` 档位）与进近减速/下降规划。`pro_nav` 与 `pro_nav_en` 各含 **173 条**自然整句/双分句语音；`meme_copilot`（仅中文）保留潮流梗整句并在字幕同步精确数值。
- **全新桌面设置与引导（深 / 浅双主题）**：支持 **Obsidian Cockpit（黑曜石深色）** 与 **Nordic Alabaster（北欧白浅色）** 实时切换并自动保存（游戏 HUD 保持深色毛玻璃）。首页精简为常用快捷开关，故障排查 / 日志导出 / `EXE SHA-256` 收纳于「关于」抽屉中。

![三套离线语音包概念图](docs/images/voice_packs.jpg)

| 级别 | 提示音 | 适用范围 |
|---|---|---|
| P2 / P3 | `p2_chime.ogg` · A1 单声轻叮 | 常规导航、检查单与提示 |
| P1 | `p1_alert.ogg` · B2 双短音注意 | 重要注意（鸟群、跳闸、结冰等） |
| P0 | `p0_alarm.ogg` · C1 双响主警报 | 紧急告警（近地、失速、失火、失压、引擎失效） |

## 2 分钟上手

1. 解压 **`APBU-First-Officer-v1.0.1-win64-portable.zip`**（保持 `assets\` 与 `apbu-first-officer.exe` 同目录；有提供时也可用 `*-setup.exe` 安装包）。
2. 按 3 步首次引导完成显示与风格设置（右上角可随时切换 **深色/浅色** 与 **中文/EN**）。
3. 游戏内将显示模式设为 **无边框窗口化**（独占全屏会遮挡悬浮条，语音不受影响）。
4. 坐上主驾 / 副驾位后，HUD 自动浮出并开始播报。

**环境要求**：Windows 10/11 x64 · OpenGL 2.0+ · 无边框窗口化。游戏更新若导致结构不匹配，会自动暂停播报并提示「版本暂未适配」。

## 默认快捷键

| 快捷键 | 功能 |
|---|---|
| `Ctrl+Alt+Shift+M` | 静音 / 取消静音 |
| `Ctrl+Alt+H` | 显示 / 隐藏悬浮条 |
| `Ctrl+Alt+L` | 解锁 / 锁定悬浮条拖动 |
| `Ctrl+Alt+V` | 切换语音风格 |
| `Ctrl+Alt+G` | 切换播报档位（极简 / 标准 / 详细） |

可在「设置 → 快捷键与常规」重绑（冲突会如实提示；不支持 Win 组合键）。

## 常见问题

- **悬浮条被遮挡**：切为「无边框窗口化」；双屏可按 `Ctrl+Alt+L` 解锁拖动。
- **无声音 / 语音包异常**：确认 `assets\` 与 exe 同目录；检查静音与默认输出设备，或在「设置 → 关于 → 故障排查」点「重连音频」。
- **权限不足**：游戏以管理员运行时，建议改以普通权限重启游戏；或右键以管理员运行本程序。
- **版本暂未适配**：在「设置 → 关于 → 故障排查」导出脱敏诊断包 `.zip`（自动移除用户名、路径、IP、PID 与内存地址）提交反馈。
- **SmartScreen 拦截**：未签名构建首次运行点「更多信息 → 仍要运行」，可对照发布页 `SHA256SUMS.txt` 与「关于 → 程序校验与技术信息」核验哈希。

## 开发与源码构建

需要 **Rust 1.89+**（MSVC）与 VS 2022 C++ Build Tools（release 构建需 `rc.exe`；安装包需 Inno Setup 6.5+）。

```powershell
cargo test --workspace
cargo build --release -p tj-app
powershell -ExecutionPolicy Bypass -File packaging\build_release.ps1  # 打包 ZIP + 可选安装包 + SHA256SUMS
```

离线回放与本地语音构建（仓库不提交合成 `.ogg`，发布包已内置 789 条预合成语音）：

```powershell
# 离线回放 QA 样本
apbu-first-officer.exe --replay logs\run5_multi2_snap.log --speed 3.0 --start-sec 705 --role pilot

# 本地生成语音（stub 免密钥；生产语音需 DOUBAO_API_KEY）
cargo run -p tj-voicegen -- check --pack all --strict
cargo run -p tj-voicegen -- build --pack all --provider stub
cargo run -p tj-voicegen -- build --pack pro-nav --provider doubao-3
cargo run -p tj-voicegen -- build --pack meme-copilot --provider doubao-3
cargo run -p tj-voicegen -- build --pack pro-nav-en --provider doubao-v3
```

## 目录一览

`crates/tj-core`（纯领域逻辑/检测器/回放） · `tj-reader`（UE 5.8 只读采样） · `tj-audio`（rodio 播放与提示音） · `tj-app`（HUD/设置/引导/托盘/热键） · `tj-voicegen`（离线 TTS 构建工具） · `assets/`（提示音/图标/manifest） · `logs/`（黄金回放） · `packaging/`（打包脚本与安装器）。

## 反馈与许可

- 问题反馈：GitHub Issues 或邮件 `949140960@qq.com`
- 作者：[HapyRain](https://github.com/HapyRain) · 仓库：<https://github.com/HapyRain/apbu-first-officer> · [MIT License](LICENSE) · 第三方许可：[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)
- 发布包内置 3 套预合成语音（`pro_nav` 141 整句 + 173 句库、`meme_copilot` 180 整句、`pro_nav_en` 122 整句 + 173 句库，共 **789 个语音文件** + 3 个原创提示音）；再分发合成语音请遵守对应 TTS 服务条款。
