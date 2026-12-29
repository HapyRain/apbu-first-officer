(() => {
  "use strict";

  const cfg = window.SITE_CONFIG || {};
  const THEME_KEY = "apbu_site_theme";
  const LANG_KEY = "apbu_site_lang";
  const VALID_THEMES = ["cockpit", "alabaster", "amber", "radar"];

  const I18N = {
    zh: {
      page_title: "APBU First Officer — 飞行导航与语音副驾",
      nav_hud: "交互演示",
      nav_features: "核心亮点",
      nav_earcons: "提示音",
      nav_setup: "上手教程",
      nav_download: "立即下载",
      hero_eyebrow: "开源免费 · 离线语音 · 解压即玩",
      hero_h1_a: "飞得更稳，",
      hero_h1_b: "你的专属飞行语音副驾",
      hero_lead:
        "为《ALL PASSENGERS BUCKLE UP》Demo 打造的中文 / 英文双语导航副驾。顶部悬浮仪表、起飞简报、弯道与山脊提前提醒、搞怪语音包，还能一键推流到游戏公开麦。",
      cta_github: "GitHub Release 下载",
      cta_github_direct: "直接下载便携包 (.zip)",
      cta_direct: "立即下载（直连节点）",
      cta_release_page: "查看 Release 更新日志 →",
      cta_baidu_ready: "百度网盘 · 国内高速",
      cta_baidu_pending: "百度网盘 · 即将上线",
      hero_bili: "观看 B站实机演示",
      hero_hash: "SHA-256 校验与网盘说明",
      stat_audio: "内置离线语音",
      stat_packs: "语音风格包",
      stat_size: "便携免安装",
      stat_hotkeys: "全局快捷键",
      badge_bot: `${cfg.version || "v1.0.1"} · 中英双语 · 公麦播报`,
      hud_eye: "3 秒看懂",
      hud_title: "互动悬浮条预览",
      hud_desc:
        "点切换不同飞行场景，感受顶部玻璃座舱 HUD 与分级告警字幕的真实联动。锁定状态下自动点击穿透，不抢焦点、不遮挡操作。",
      sc_cruise: "巡航前瞻",
      sc_ridge: "山脊爬升 · P1",
      sc_fire: "紧急告警 · P0",
      sc_mic: "公麦播报 · MIC",
      sc_en: "英文航电 · EN",
      hud_note:
        "网页演示为等比例概念复刻；真实客户端采用全硬件渲染透明窗口，支持 80%–140% 无级缩放。",
      feat_eye: "核心亮点",
      feat_title: "不止会报警告，更像坐在旁边的真副驾",
      st1_title: "航线前瞻与起飞简报",
      st1_desc:
        "起飞瞬间简报目的机场与风险等级（覆盖 7 座官方机场）。飞行途中提前提示弯道、山脊爬升、恶劣天气与巡航 km/h 控速，进近前主动提醒减速与下降。",
      st1_li1: "实时里程、ETA、航向与偏航箭头，末段自动静默防骚扰",
      st1_li2: "中文 / 英文航空缩写（DOOR / BELT / GEAR / FLAP / AP）一键切换",
      st1_li3: "近地、失速、火情、失压与厨房隐藏火情分级抢占播报",
      st2_title: "三套预合成离线语音包",
      st2_desc:
        "发布包已内置全部 789 个语音文件，零网络延迟、零额外 API 费用。既能体验克制干练的航空质感，也能切到搞笑拉满的副驾整活模式。",
      pk1_n: "专业车机导航",
      pk1_d: "141 整句 + 173 句库",
      pk2_n: "搞怪副驾",
      pk2_d: "180 潮流梗整句（中文）",
      pk3_d: "122 整句 + 173 句库",
      st3_title: "一键公麦播报，联机整活神器",
      st3_desc:
        "搭配免费虚拟声卡（如 VB-CABLE），把副驾导航声音直接送进游戏公开麦，让同机朋友和直播间观众一起听到！公麦开关独立于本地静音，每次启动默认关闭防止误播。",
      st3_li1: "全局热键 Ctrl+Alt+Shift+B 秒开秒关，自带防回声保护",
      st3_li2: "设置页内置黑曜石深色 / 北欧雪白浅色实时切换",
      st3_li3: "3 步首次引导 + 极简 / 标准 / 详细三档播报密度",
      mic_tip_title: "公麦 3 步快速配置",
      mic_s1: "安装免费虚拟声卡 VB-CABLE（重启生效）",
      mic_s2: "副驾设置 → 虚拟声卡设备选 CABLE Input；游戏内麦克风选 CABLE Output",
      mic_s3: "按 Ctrl+Alt+Shift+B 开启公麦，HUD 亮起绿标即正在推流",
      ear_eye: "航空提示音",
      ear_title: "点一下，听听三级提示音节奏",
      ear_desc:
        "先用提示音抓注意力，再切入清晰人声。以下为浏览器实时合成示意，客户端内置高采样率 .ogg 提示音文件。",
      ear_a1: "常规单声轻叮，柔和克制，用于导航转向、检查单与控速提醒。",
      ear_b2: "双短音注意提示，用于鸟群、跳闸、结冰、山脊爬升等重要事件。",
      ear_c1: "双响主警报，瞬时抢占队列，用于近地、失速、失火、失压与双发失效。",
      ear_play: "点击试听",
      ear_playing: "正在播放…",
      vid_title: "先看 1 分钟实机演示",
      vid_desc:
        "演示视频录制于 v0.1.1；最新的 v1.0.1 已全面升级英文界面与语音、公麦播报、深浅双主题与前瞻导航稳定性。",
      vid_btn: "前往 B站观看",
      stp_eye: "新手友好",
      stp_title: "2 分钟上手，不需要任何命令行",
      s1_t: "解压便携包",
      s1_d: "把压缩包解压到任意文件夹，保持 assets 目录和 apbu-first-officer.exe 放在一起。",
      s2_t: "完成 3 步引导",
      s2_d: "双击运行程序，按向导选好语言、深浅主题与喜欢的副驾语音风格和播报档位。",
      s3_t: "无边框开飞",
      s3_d: "游戏显示模式切为「无边框窗口化」。坐上主驾 / 副驾位后，悬浮条自动浮出开始播报！",
      hk_mute: "静音 / 取消静音",
      hk_mic: "公麦播报开关",
      hk_hud: "显示 / 隐藏悬浮条",
      hk_lock: "解锁 / 锁定拖动",
      hk_pack: "切换语音风格",
      hk_tier: "切换播报档位",
      faq1_q: "悬浮条看不见 / 被游戏盖住了怎么办？",
      faq1_a:
        "请把游戏设为「无边框窗口化」（独占全屏会遮挡所有置顶悬浮窗，但语音播报不受影响）。多屏玩家可按 <code>Ctrl+Alt+L</code> 解锁后拖动到喜欢的位置。",
      faq2_q: "Windows SmartScreen 弹窗拦截怎么办？",
      faq2_a:
        "开源免费项目暂无商业代码签名证书，首次运行点击「更多信息 → 仍要运行」即可。你也可以用下方公布的 SHA-256 哈希核验压缩包和主程序是否原版未被篡改。",
      faq3_q: "会不会影响存档或修改游戏文件？",
      faq3_a:
        "不会。本软件为独立桌面伴侣程序，不修改任何游戏文件、不含广告，也不在运行时联网上传任何数据；全部语音均离线本地播放。",
      faq4_q: "提示「语音包异常」或没有声音？",
      faq4_a:
        "请确认 <code>assets</code> 文件夹与 <code>apbu-first-officer.exe</code> 处于同一目录，不要单独拖出 exe 运行。也可以在「设置 → 关于 → 故障排查」点「重连音频」。",
      dl_title: "选择最顺手的下载渠道",
      dl_desc:
        "国内观众优先点百度网盘（免翻墙不卡顿）；能直连 GitHub 的玩家也可直接一键拉取官方 Release 便携包；作者临时直连节点在线时还能免登录高速下载。所有渠道文件完全一致，均可核验下方哈希。",
      dl_direct_title: "立即下载（直连节点）",
      dl_direct_badge: "高速直链",
      dl_direct_desc:
        "作者本地临时节点直连下载，零注册免等待；若节点关闭请改用右侧百度网盘或 GitHub Release。",
      dl_direct_cta: "立即下载 (.zip)",
      dl_bd_title: "百度网盘（国内推荐）",
      dl_bd_pending_badge: "待上传链接",
      dl_bd_ready_badge: "镜像已就绪",
      dl_bd_pending_desc:
        "网盘镜像正在同步上传中，填入分享链接后此按钮会自动启用；当前可先使用右侧 GitHub 直链下载。",
      dl_bd_ready_desc: "国内高速分流镜像，与 GitHub Release 官方包 SHA-256 完全一致。",
      dl_code_prefix: "提取码：",
      dl_gh_title: "GitHub Release（备用直链）",
      dl_gh_desc:
        "官方开源发布页直链，包含完整 789 条预合成语音与便携配置。支持 Windows 10 / 11 x64。",
      btn_copy: "复制",
      copied: "已复制到剪贴板",
      copy_fail: "复制失败，请手动选中复制",
      baidu_soon: "百度网盘链接暂未填入，请先使用 GitHub Release 下载",
      footer_disclaimer:
        "《ALL PASSENGERS BUCKLE UP》非官方开源伴侣工具，与 Bonkworks 无关联，不含任何游戏素材。",
    },
    en: {
      page_title: "APBU First Officer — Aviation HUD & Voice Copilot",
      nav_hud: "HUD Demo",
      nav_features: "Features",
      nav_earcons: "Earcons",
      nav_setup: "Quick Start",
      nav_download: "Download",
      hero_eyebrow: "Open Source · Offline Audio · Portable",
      hero_h1_a: "Fly smoother with",
      hero_h1_b: "your own Voice First Officer",
      hero_lead:
        "Bilingual EN/ZH glass-cockpit HUD and offline voice copilot for ALL PASSENGERS BUCKLE UP Demo. Takeoff briefings, lookahead callouts, meme voice pack, and optional game-mic broadcast.",
      cta_github: "Download on GitHub",
      cta_github_direct: "Download Portable (.zip)",
      cta_direct: "Direct Download (Node)",
      cta_release_page: "View Release Notes →",
      cta_baidu_ready: "Baidu Netdisk (CN Mirror)",
      cta_baidu_pending: "Baidu Netdisk · Coming Soon",
      hero_bili: "Watch Bilibili Demo",
      hero_hash: "SHA-256 & Mirror Info",
      stat_audio: "Offline Audio Files",
      stat_packs: "Voice Packs",
      stat_size: "Portable Zip",
      stat_hotkeys: "Global Hotkeys",
      badge_bot: `${cfg.version || "v1.0.1"} · EN/ZH · Public Mic`,
      hud_eye: "LIVE MOCK",
      hud_title: "Interactive HUD Preview",
      hud_desc:
        "Switch flight scenarios below to preview the top-edge glass cockpit bar and tiered caption pills. Click-through while locked so it never steals focus.",
      sc_cruise: "Cruise Lookahead",
      sc_ridge: "Ridge Climb · P1",
      sc_fire: "Emergency · P0",
      sc_mic: "Public Mic · MIC",
      sc_en: "EN Avionics · EN",
      hud_note:
        "Scaled web mock; the native desktop app renders a hardware-accelerated transparent overlay (80%–140% scale).",
      feat_eye: "FEATURES",
      feat_title: "More than alarms — a real co-pilot beside you",
      st1_title: "Lookahead Navigation & Briefings",
      st1_desc:
        "Hear destination airport and risk briefings on takeoff (7 airports). Ahead-of-time turns, ridge climb targets, weather cells, cruise km/h pacing, and pre-approach calls.",
      st1_li1: "Live distance, ETA, heading & off-route guidance (auto-muted on final)",
      st1_li2: "Instant switch between Chinese labels and DOOR / BELT / GEAR / FLAP / AP",
      st1_li3: "Priority preemption for GPWS, stall, fire, breach & hidden kitchen fires",
      st2_title: "Three Offline Pre-Synthesized Packs",
      st2_desc:
        "All 789 audio files ship inside the portable zip — zero API keys, zero network latency. Swap freely between crisp aviation nav and chaotic Chinese meme mode.",
      pk1_n: "Pro Nav (ZH)",
      pk1_d: "141 clips + 173 token phrases",
      pk2_n: "Meme Copilot",
      pk2_d: "180 humor clips (ZH)",
      pk3_d: "122 clips + 173 token phrases",
      st3_title: "Public Mic Broadcast via Virtual Cable",
      st3_desc:
        "Route copilot callouts into your open game microphone with free VB-CABLE so crewmates and stream viewers hear it live. Independent of local mute and always boots OFF.",
      st3_li1: "Toggle anytime with Ctrl+Alt+Shift+B with built-in echo protection",
      st3_li2: "Obsidian Cockpit dark & Nordic Alabaster light settings themes",
      st3_li3: "3-step onboarding + Minimal / Standard / Detailed guidance tiers",
      mic_tip_title: "3-Step Public Mic Setup",
      mic_s1: "Install free VB-CABLE virtual audio driver (reboot once)",
      mic_s2: "Set Output Device to CABLE Input; set game mic to CABLE Output",
      mic_s3: "Press Ctrl+Alt+Shift+B — green MIC badge confirms live broadcast",
      ear_eye: "TIERED EARCONS",
      ear_title: "Preview the 3-Level Aviation Cues",
      ear_desc:
        "Short tonal cues catch your eye/ear before speech begins. Synthesized live via Web Audio API; the desktop app bundles crisp offline .ogg cues.",
      ear_a1: "Soft single chime for routine navigation turns, checklists & speed pacing.",
      ear_b2: "Crisp double-blip attention cue for birds, icing, trips & ridge climbs.",
      ear_c1: "Urgent dual master alarm that preempts the queue for P0 emergencies.",
      ear_play: "Play Cue",
      ear_playing: "Playing…",
      vid_title: "Watch the 1-Minute Gameplay Demo",
      vid_desc:
        "Recorded on v0.1.1; v1.0.1 adds full English UI & voice, public mic broadcast, dual settings themes, and improved stability.",
      vid_btn: "Open on Bilibili",
      stp_eye: "QUICK START",
      stp_title: "Ready in 2 Minutes — No Terminal Needed",
      s1_t: "Extract the Portable Zip",
      s1_d: "Unzip anywhere and keep the assets folder next to apbu-first-officer.exe.",
      s2_t: "Run the 3-Step Guide",
      s2_d: "Pick your language, dark/light theme, voice style, and guidance tier.",
      s3_t: "Borderless & Fly",
      s3_d: "Use Borderless Windowed in-game. Sit in the Pilot or Copilot seat and go!",
      hk_mute: "Mute / Unmute",
      hk_mic: "Public Mic Toggle",
      hk_hud: "Show / Hide HUD",
      hk_lock: "Lock / Unlock Drag",
      hk_pack: "Cycle Voice Pack",
      hk_tier: "Cycle Tier",
      faq1_q: "HUD hidden behind the game?",
      faq1_a:
        "Switch the game to Borderless Windowed mode (exclusive fullscreen covers overlays; voice still plays). Press <code>Ctrl+Alt+L</code> to unlock and drag across monitors.",
      faq2_q: "Windows SmartScreen warning?",
      faq2_a:
        "Unsigned open-source build — click More info → Run anyway. Verify the published SHA-256 checksums below anytime.",
      faq3_q: "Does it modify game files or require internet?",
      faq3_a:
        "No. It is a standalone companion app with zero ads, zero game-file edits, and 100% offline audio playback.",
      faq4_q: "No sound or voicepack error?",
      faq4_a:
        "Keep the <code>assets</code> folder beside <code>apbu-first-officer.exe</code>. You can also click Reconnect Audio inside Settings → About.",
      dl_title: "Pick Your Fastest Download",
      dl_desc:
        "Use Baidu Netdisk in mainland China, GitHub Release globally, or the temporary author-hosted direct node when it is online. Every channel delivers the exact same verified v1.0.1 portable archive — check the SHA-256 hash below.",
      dl_direct_title: "Direct Download (Node)",
      dl_direct_badge: "Live Node",
      dl_direct_desc:
        "Direct download from the temporary self-hosted node. If offline, use Baidu Netdisk or GitHub Release.",
      dl_direct_cta: "Download Now (.zip)",
      dl_bd_title: "Baidu Netdisk (CN Mirror)",
      dl_bd_pending_badge: "Link Pending",
      dl_bd_ready_badge: "Ready",
      dl_bd_pending_desc:
        "China mirror is being uploaded. Once configured in config.js, this button activates automatically. Use GitHub Release in the meantime.",
      dl_bd_ready_desc: "Fast mirror for mainland China — identical SHA-256 to GitHub Release.",
      dl_code_prefix: "Code: ",
      dl_gh_title: "GitHub Release (Backup Direct)",
      dl_gh_desc:
        "Official open-source release with all 789 offline voice files. Windows 10 / 11 x64.",
      btn_copy: "Copy",
      copied: "Copied to clipboard",
      copy_fail: "Copy failed — please copy manually",
      baidu_soon: "Baidu Netdisk link is not configured yet — use GitHub Release for now",
      footer_disclaimer:
        "Unofficial open-source companion for ALL PASSENGERS BUCKLE UP. Not affiliated with Bonkworks; contains no game assets.",
    },
  };

  const SCENARIOS = {
    cruise: {
      severity: "p2",
      role: { zh: "主驾", en: "Pilot" },
      roleColor: "#34d399",
      session: { zh: "单人 · 标准", en: "SOLO · STD" },
      mic: false,
      dist: "24.6 km",
      phase: { zh: "巡航", en: "CRUISE", cls: "" },
      navBot: { zh: "ETA 03:42   HDG 274°   晴朗", en: "ETA 03:42   HDG 274°   CLR" },
      telem: "H 920m   S 380   VS +2",
      fuel: { w: "78%", c: "#34d399" },
      hull: { w: "96%", c: "#34d399" },
      lamps: [
        { zh: "门", en: "DOOR", cls: "" },
        { zh: "带", en: "BELT", cls: "" },
        { zh: "轮", en: "GEAR", cls: "" },
        { zh: "襟", en: "FLAP", cls: "" },
        { zh: "AP", en: "AP", cls: "" },
      ],
      caption: {
        zh: "前方 2 公里右转，当前时速 380 公里每小时",
        en: "Turn right in 2 km · Groundspeed 380 km/h",
      },
    },
    ridge: {
      severity: "p1",
      role: { zh: "主驾", en: "Pilot" },
      roleColor: "#f59e0b",
      session: { zh: "单人 · 标准", en: "SOLO · STD" },
      mic: false,
      dist: "16.8 km",
      phase: { zh: "巡航", en: "CRUISE", cls: "warn" },
      navBot: { zh: "ETA 02:35   HDG 281°   山脊", en: "ETA 02:35   HDG 281°   RDG" },
      telem: "H 680m   S 395   VS +11",
      fuel: { w: "62%", c: "#34d399" },
      hull: { w: "92%", c: "#34d399" },
      lamps: [
        { zh: "门", en: "DOOR", cls: "" },
        { zh: "带", en: "BELT", cls: "" },
        { zh: "轮", en: "GEAR", cls: "" },
        { zh: "襟", en: "FLAP", cls: "" },
        { zh: "AP", en: "AP", cls: "warn" },
      ],
      caption: {
        zh: "前方 3.5 公里山脊，建议拉升至 1100 米（当前 680 米）",
        en: "Ridge ahead in 3.5 km — climb to 1100 m (cur 680 m)",
      },
    },
    fire: {
      severity: "p0",
      role: { zh: "主驾", en: "Pilot" },
      roleColor: "#f43f5e",
      session: { zh: "多人 3 · 详细", en: "MULTI 3 · DET" },
      mic: true,
      dist: "11.2 km",
      phase: { zh: "紧急", en: "EMERG", cls: "crit" },
      navBot: { zh: "ETA 01:58   HDG 262°   雷暴", en: "ETA 01:58   HDG 262°   STRM" },
      telem: "H 410m   S 440   VS -18",
      fuel: { w: "44%", c: "#f59e0b" },
      hull: { w: "34%", c: "#f43f5e" },
      lamps: [
        { zh: "门", en: "DOOR", cls: "crit" },
        { zh: "带", en: "BELT", cls: "warn" },
        { zh: "轮", en: "GEAR", cls: "" },
        { zh: "襟", en: "FLAP", cls: "warn" },
        { zh: "AP", en: "AP", cls: "crit" },
      ],
      caption: {
        zh: "警报！后舱火情 · 近地告警，立即拉起！",
        en: "MASTER ALARM! Cabin Fire · Pull Up Now!",
      },
    },
    mic: {
      severity: "p2",
      role: { zh: "副驾", en: "Copilot" },
      roleColor: "#38bdf8",
      session: { zh: "多人 4 · 标准", en: "MULTI 4 · STD" },
      mic: true,
      dist: "8.4 km",
      phase: { zh: "进近", en: "APPR", cls: "warn" },
      navBot: { zh: "ETA 01:22   HDG 270°   顺风", en: "ETA 01:22   HDG 270°   CLR" },
      telem: "H 540m   S 310   VS -6",
      fuel: { w: "36%", c: "#f59e0b" },
      hull: { w: "88%", c: "#34d399" },
      lamps: [
        { zh: "门", en: "DOOR", cls: "" },
        { zh: "带", en: "BELT", cls: "" },
        { zh: "轮", en: "GEAR", cls: "warn" },
        { zh: "襟", en: "FLAP", cls: "warn" },
        { zh: "AP", en: "AP", cls: "" },
      ],
      caption: {
        zh: "公麦播报中：准备进近，请提前减速并放下起落架",
        en: "MIC LIVE: Approaching runway — reduce speed & gear down",
      },
    },
    en: {
      severity: "p2",
      role: { zh: "Pilot", en: "Pilot" },
      roleColor: "#34d399",
      session: { zh: "SOLO · STD", en: "SOLO · STD" },
      mic: false,
      dist: "31.0 km",
      phase: { zh: "TAKEOFF", en: "TKOF", cls: "" },
      navBot: { zh: "ETA 04:55   HDG 090°   RAIN", en: "ETA 04:55   HDG 090°   RAIN" },
      telem: "H 260m   S 290   VS +14",
      fuel: { w: "94%", c: "#34d399" },
      hull: { w: "100%", c: "#34d399" },
      lamps: [
        { zh: "DOOR", en: "DOOR", cls: "" },
        { zh: "BELT", en: "BELT", cls: "" },
        { zh: "GEAR", en: "GEAR", cls: "warn" },
        { zh: "FLAP", en: "FLAP", cls: "" },
        { zh: "AP", en: "AP", cls: "" },
      ],
      caption: {
        zh: "TKOF · Coconut Intl · 31 km · Rain · RSK 2",
        en: "TKOF · Coconut Intl · 31 km · Rain · RSK 2",
      },
    },
  };

  let curLang = localStorage.getItem(LANG_KEY) === "en" ? "en" : "zh";
  let curScenario = "cruise";
  let toastTimer = null;
  let audioCtx = null;

  function showToast(msg) {
    const el = document.getElementById("toast");
    if (!el) return;
    el.textContent = msg;
    el.classList.add("show");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("show"), 2200);
  }

  function applyTheme(theme) {
    const next = VALID_THEMES.includes(theme) ? theme : "cockpit";
    document.documentElement.setAttribute("data-theme", next);
    localStorage.setItem(THEME_KEY, next);
    document.querySelectorAll("[data-set-theme]").forEach((btn) => {
      btn.setAttribute("aria-pressed", String(btn.getAttribute("data-set-theme") === next));
    });
  }

  function syncConfigBindings() {
    const version = cfg.version || "v1.0.1";
    const sizeLabel = cfg.fileSizeLabel || "24.0 MiB";
    const mbShort = sizeLabel.replace(/\.0\s*MiB/i, " MB");
    const ghUrl = (cfg.downloads && cfg.downloads.github && cfg.downloads.github.url) || "#";
    const relPage = (cfg.downloads && cfg.downloads.github && cfg.downloads.github.releasePage) || "#";
    const bdUrl = ((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.url) || "").trim();
    const bdCode = ((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.code) || "").trim();
    const directUrl = ((cfg.downloads && cfg.downloads.direct && cfg.downloads.direct.url) || "").trim();
    const links = cfg.links || {};

    document.querySelectorAll('[data-cfg="version"]').forEach((el) => (el.textContent = version));
    document.querySelectorAll('[data-cfg="sizeShort"]').forEach((el) => (el.textContent = mbShort));
    document.querySelectorAll('[data-cfg="fileSizeLabel"]').forEach((el) => (el.textContent = sizeLabel));
    document
      .querySelectorAll('[data-cfg="fileMeta"]')
      .forEach((el) => (el.textContent = `Windows 10/11 x64 · ${sizeLabel}`));
    document
      .querySelectorAll('[data-cfg="versionMeta"]')
      .forEach((el) => (el.textContent = `${version} · ${cfg.releaseDate || ""}`));
    document
      .querySelectorAll('[data-cfg="zipLabel"]')
      .forEach((el) => (el.textContent = `ZIP SHA-256 · ${cfg.fileName || ""}`));
    document
      .querySelectorAll('[data-cfg="sha256Zip"]')
      .forEach((el) => (el.textContent = cfg.sha256Zip || ""));
    document
      .querySelectorAll('[data-cfg="sha256Exe"]')
      .forEach((el) => (el.textContent = cfg.sha256Exe || ""));
    document
      .querySelectorAll('[data-cfg="bvid"]')
      .forEach((el) => (el.textContent = links.bilibiliBvid || ""));

    const setHref = (id, url) => {
      const el = document.getElementById(id);
      if (el && url) el.href = url;
    };
    setHref("heroGithubBtn", ghUrl);
    setHref("dlGithubBtn", ghUrl);
    setHref("dlReleasePageBtn", relPage);
    setHref("heroBiliLink", links.bilibili);
    setHref("videoCardLink", links.bilibili);
    setHref("videoBtnLink", links.bilibili);
    setHref("footerAuthor", links.author);
    setHref("footerRepo", links.repo);
    setHref("footerIssues", links.issues);
    setHref("footerBili", links.bilibili);
    setHref("footerMail", links.email ? `mailto:${links.email}` : "");

    const heroDirect = document.getElementById("heroDirectBtn");
    const dlDirect = document.getElementById("dlDirectBtn");
    const directCard = document.getElementById("dlDirectCard");
    const baiduCard = document.getElementById("baiduCard");
    const heroGh = document.getElementById("heroGithubBtn");
    const dlCards = document.querySelector(".dl-cards");

    if (heroDirect && dlDirect && directCard && dlCards) {
      if (directUrl) {
        [heroDirect, dlDirect].forEach((btn) => {
          btn.href = directUrl;
          btn.setAttribute("download", cfg.fileName || "");
          btn.removeAttribute("target");
          btn.removeAttribute("rel");
        });
        heroDirect.hidden = false;
        directCard.hidden = false;
        directCard.classList.add("featured");
        if (baiduCard) baiduCard.classList.remove("featured");
        dlCards.classList.remove("cols-2");
        heroDirect.classList.remove("btn-secondary");
        heroDirect.classList.add("btn-primary");
        if (heroGh) {
          heroGh.classList.remove("btn-primary");
          heroGh.classList.add("btn-secondary");
        }
      } else {
        heroDirect.hidden = true;
        directCard.hidden = true;
        directCard.classList.remove("featured");
        if (baiduCard) baiduCard.classList.add("featured");
        dlCards.classList.add("cols-2");
        [heroDirect, dlDirect].forEach((btn) => {
          btn.href = "#";
          btn.removeAttribute("download");
        });
        heroDirect.classList.remove("btn-secondary");
        heroDirect.classList.add("btn-primary");
        if (heroGh) {
          heroGh.classList.remove("btn-secondary");
          heroGh.classList.add("btn-primary");
        }
      }
    }

    const t = I18N[curLang];
    const heroBd = document.getElementById("heroBaiduBtn");
    const dlBd = document.getElementById("dlBaiduBtn");
    const bdBadge = document.getElementById("baiduStatusBadge");
    const bdDesc = document.getElementById("baiduDesc");
    const bdCodeRow = document.getElementById("baiduCodeRow");
    const bdCodeText = document.getElementById("baiduCodeText");

    if (bdUrl) {
      [heroBd, dlBd].forEach((btn) => {
        if (!btn) return;
        btn.href = bdUrl;
        btn.target = "_blank";
        btn.rel = "noopener noreferrer";
        btn.classList.remove("btn-disabled");
        btn.removeAttribute("aria-disabled");
      });
      if (bdBadge) {
        bdBadge.textContent = t.dl_bd_ready_badge;
        bdBadge.classList.remove("pending");
      }
      if (bdDesc) bdDesc.textContent = t.dl_bd_ready_desc;
      document.getElementById("heroBaiduLabel").textContent = t.cta_baidu_ready;
      document.getElementById("dlBaiduLabel").textContent = t.cta_baidu_ready;
      if (bdCode && bdCodeRow && bdCodeText) {
        bdCodeRow.hidden = false;
        bdCodeText.textContent = bdCode;
      } else if (bdCodeRow) {
        bdCodeRow.hidden = true;
      }
    } else {
      [heroBd, dlBd].forEach((btn) => {
        if (!btn) return;
        btn.href = "#download";
        btn.removeAttribute("target");
        btn.removeAttribute("rel");
        btn.classList.add("btn-disabled");
        btn.setAttribute("aria-disabled", "true");
      });
      if (bdBadge) {
        bdBadge.textContent = t.dl_bd_pending_badge;
        bdBadge.classList.add("pending");
      }
      if (bdDesc) bdDesc.textContent = t.dl_bd_pending_desc;
      document.getElementById("heroBaiduLabel").textContent = t.cta_baidu_pending;
      document.getElementById("dlBaiduLabel").textContent = t.cta_baidu_pending;
      if (bdCodeRow) bdCodeRow.hidden = true;
    }
  }

  function renderScenario(key) {
    const sc = SCENARIOS[key] || SCENARIOS.cruise;
    curScenario = key;
    const isEn = curLang === "en";
    const bar = document.getElementById("simBar");
    if (!bar) return;

    bar.dataset.severity = sc.severity;
    document.getElementById("simRoleDot").style.background = sc.roleColor;
    document.getElementById("simRoleDot").style.boxShadow = `0 0 10px ${sc.roleColor}`;
    document.getElementById("simRole").textContent = isEn ? sc.role.en : sc.role.zh;
    document.getElementById("simSession").textContent = isEn ? sc.session.en : sc.session.zh;

    const micBadge = document.getElementById("simMicBadge");
    micBadge.textContent = isEn ? "MIC" : "公麦";
    micBadge.classList.toggle("on", sc.mic);

    document.getElementById("simDist").textContent = sc.dist;
    const phaseEl = document.getElementById("simPhase");
    phaseEl.textContent = isEn ? sc.phase.en : sc.phase.zh;
    phaseEl.className = "hud-phase" + (sc.phase.cls ? ` ${sc.phase.cls}` : "");

    const navBot = document.getElementById("simNavBot");
    navBot.innerHTML = "";
    (isEn ? sc.navBot.en : sc.navBot.zh).split(/\s{3}/).forEach((seg) => {
      const span = document.createElement("span");
      span.textContent = seg;
      navBot.appendChild(span);
    });

    const telemEl = document.getElementById("simTelem");
    telemEl.innerHTML = "";
    sc.telem.split(/\s{3}/).forEach((seg) => {
      const span = document.createElement("span");
      span.textContent = seg;
      telemEl.appendChild(span);
    });

    const fuelBar = document.getElementById("simFuelBar");
    fuelBar.style.width = sc.fuel.w;
    fuelBar.style.background = sc.fuel.c;
    const hullBar = document.getElementById("simHullBar");
    hullBar.style.width = sc.hull.w;
    hullBar.style.background = sc.hull.c;

    const lampsEl = document.getElementById("simLamps");
    lampsEl.innerHTML = "";
    sc.lamps.forEach((l) => {
      const s = document.createElement("span");
      s.className = "hud-lamp" + (l.cls ? ` ${l.cls}` : "");
      s.textContent = isEn ? l.en : l.zh;
      lampsEl.appendChild(s);
    });

    const cap = document.getElementById("simCaption");
    cap.dataset.severity = sc.severity;
    document.getElementById("simCaptionText").textContent = isEn ? sc.caption.en : sc.caption.zh;

    document.querySelectorAll(".scenario-tab").forEach((tab) => {
      tab.setAttribute("aria-selected", String(tab.dataset.scenario === key));
    });
  }

  function applyLang(lang) {
    curLang = lang === "en" ? "en" : "zh";
    localStorage.setItem(LANG_KEY, curLang);
    document.documentElement.lang = curLang === "en" ? "en" : "zh-CN";
    const dict = I18N[curLang];
    document.title = dict.page_title;
    const langBtn = document.getElementById("langToggle");
    if (langBtn) langBtn.textContent = curLang === "en" ? "中文" : "EN";

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      const val = dict[key];
      if (!val) return;
      if (val.includes("<code>")) {
        el.innerHTML = val;
      } else {
        el.textContent = val;
      }
    });

    syncConfigBindings();
    renderScenario(curScenario);
  }

  async function copyText(text) {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      showToast(I18N[curLang].copied);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(ta);
      showToast(ok ? I18N[curLang].copied : I18N[curLang].copy_fail);
    }
  }

  function playTone(ctx, freq, startOffset, dur, peak, type = "sine") {
    const t0 = ctx.currentTime + startOffset;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = type;
    osc.frequency.setValueAtTime(freq, t0);
    gain.gain.setValueAtTime(0.0001, t0);
    gain.gain.exponentialRampToValueAtTime(peak, t0 + 0.012);
    gain.gain.exponentialRampToValueAtTime(0.0001, t0 + dur);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(t0);
    osc.stop(t0 + dur + 0.02);
  }

  function auditionEarcon(kind, btn) {
    try {
      const AudioCtor = window.AudioContext || window.webkitAudioContext;
      if (!AudioCtor) return;
      if (!audioCtx) audioCtx = new AudioCtor();
      if (audioCtx.state === "suspended") audioCtx.resume();

      let totalMs = 360;
      if (kind === "a1") {
        // Soft aviation single chime
        playTone(audioCtx, 880, 0.0, 0.34, 0.14, "sine");
        playTone(audioCtx, 1760, 0.0, 0.16, 0.04, "sine");
        totalMs = 380;
      } else if (kind === "b2") {
        // Crisp double caution blip
        playTone(audioCtx, 740, 0.0, 0.12, 0.16, "triangle");
        playTone(audioCtx, 987.77, 0.15, 0.18, 0.17, "triangle");
        totalMs = 420;
      } else {
        // Dual master warning cadence
        playTone(audioCtx, 932, 0.0, 0.14, 0.18, "triangle");
        playTone(audioCtx, 698, 0.15, 0.16, 0.18, "triangle");
        playTone(audioCtx, 932, 0.38, 0.14, 0.18, "triangle");
        playTone(audioCtx, 698, 0.53, 0.22, 0.18, "triangle");
        totalMs = 780;
      }

      const span = btn.querySelector("span");
      btn.classList.add("playing");
      if (span) span.textContent = I18N[curLang].ear_playing;
      setTimeout(() => {
        btn.classList.remove("playing");
        if (span) span.textContent = I18N[curLang].ear_play;
      }, totalMs);
    } catch {
      showToast(curLang === "en" ? "Audio playback blocked by browser" : "浏览器阻止了音频播放");
    }
  }

  function setupReveal() {
    const els = document.querySelectorAll(".reveal");
    if (!("IntersectionObserver" in window)) {
      els.forEach((e) => e.classList.add("is-visible"));
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) {
            entry.target.classList.add("is-visible");
            io.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.12, rootMargin: "0px 0px -30px 0px" }
    );
    els.forEach((el) => io.observe(el));
  }

  function setupHeroTilt() {
    const frame = document.getElementById("heroTilt");
    if (!frame || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    frame.addEventListener("pointermove", (ev) => {
      const r = frame.getBoundingClientRect();
      const x = (ev.clientX - r.left) / r.width - 0.5;
      const y = (ev.clientY - r.top) / r.height - 0.5;
      frame.style.transform = `rotateY(${x * 7}deg) rotateX(${-y * 6}deg)`;
    });
    frame.addEventListener("pointerleave", () => {
      frame.style.transform = "rotateY(0deg) rotateX(0deg)";
    });
  }

  document.addEventListener("DOMContentLoaded", () => {
    applyTheme(localStorage.getItem(THEME_KEY) || "cockpit");
    applyLang(curLang);

    document.querySelectorAll("[data-set-theme]").forEach((btn) => {
      btn.addEventListener("click", () => applyTheme(btn.getAttribute("data-set-theme")));
    });
    document.getElementById("langToggle")?.addEventListener("click", () => {
      applyLang(curLang === "zh" ? "en" : "zh");
    });
    document.querySelectorAll(".scenario-tab").forEach((tab) => {
      tab.addEventListener("click", () => renderScenario(tab.dataset.scenario));
    });
    document.querySelectorAll(".play-earcon-btn").forEach((btn) => {
      btn.addEventListener("click", () => auditionEarcon(btn.dataset.earcon, btn));
    });
    document.querySelectorAll("[data-copy-cfg]").forEach((btn) => {
      btn.addEventListener("click", () => copyText(cfg[btn.getAttribute("data-copy-cfg")]));
    });
    document.getElementById("copyBaiduCode")?.addEventListener("click", () => {
      copyText(cfg.downloads?.baidu?.code || "");
    });
    ["heroBaiduBtn", "dlBaiduBtn"].forEach((id) => {
      document.getElementById(id)?.addEventListener("click", (ev) => {
        if (!(cfg.downloads?.baidu?.url || "").trim()) {
          ev.preventDefault();
          showToast(I18N[curLang].baidu_soon);
        }
      });
    });

    setupReveal();
    setupHeroTilt();
  });
})();
