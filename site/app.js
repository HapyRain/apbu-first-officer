(() => {
  "use strict";

  const cfg = window.SITE_CONFIG || {};
  const LANG_KEY = "apbu_site_lang";

  const I18N = {
    zh: {
      page_title: "胡闹航班-飞行导航副驾驶 | APBU First Officer",
      hero_tag: "胡闹航班-飞行导航副驾驶",
      hero_by: "作者",
      hero_desc:
        "《ALL PASSENGERS BUCKLE UP》非官方开源副驾工具。提供顶部悬浮条、离线语音报点与一键公麦播报，24 MB 解压即用。",
      cta_direct: "立即下载 (.zip)",
      cta_github: "GitHub Release 下载",
      cta_baidu: "百度网盘下载",
      cta_baidu_pending: "百度网盘（待更新）",
      code_label: "提取码",
      release_notes: "更新日志",
      star_prompt: "开源免费 · 觉得好用的话，欢迎去 GitHub 点个 Star",
      star_btn: "Star on GitHub",
      bili_label: "B站实机演示",
      bili_desc: "点击查看游戏内悬浮条与语音实际效果",
      hud_title: "悬浮条预览",
      sc_cruise: "巡航前瞻",
      sc_ridge: "山脊爬升 · P1",
      sc_fire: "紧急告警 · P0",
      sc_mic: "公麦播报 · MIC",
      sc_en: "英文航电 · EN",
      hud_note:
        "示意图仅作演示；真实客户端为无边框置顶透明窗口，锁定后自动穿透鼠标，支持 80%–140% 缩放。",
      setup_title: "快速上手",
      s1_t: "解压便携包",
      s1_d: "解压到任意目录，保持 assets 文件夹与主程序在同一层，无需安装环境。",
      s2_t: "首次引导",
      s2_d: "运行程序，按提示选好语音包、播报档位和公麦（可选）。",
      s3_t: "无边框开飞",
      s3_d: "游戏设为无边框窗口，坐上主驾或副驾位后悬浮条自动出现。",
      contrib_title: "语音文案共创 & 定制音色",
      contrib_desc: "下载全部语音文案 Excel，改写台词或投稿新梗后发送到 949140960@qq.com；也支持定制专属音色合作。",
      contrib_dl: "下载文案表格 (.xlsx)",
      contrib_copy_mail: "复制邮箱",
      acc_hotkeys: "快捷键与公麦说明",
      hk_mute: "静音 / 取消静音",
      hk_mic: "公麦播报开关",
      hk_hud: "显示 / 隐藏悬浮条",
      hk_lock: "解锁 / 锁定拖动",
      hk_pack: "切换语音风格",
      hk_tier: "切换播报档位",
      mic_title: "公麦播报配置（可选 · VB-CABLE）",
      mic_s1: "安装免费虚拟声卡 VB-CABLE 并重启一次系统。",
      mic_s2: "在副驾设置中将虚拟声卡输出选为 CABLE Input，游戏内麦克风选为 CABLE Output。",
      mic_s3: "按 Ctrl+Alt+Shift+B 开关公麦；每次启动默认关闭，防止误播。",
      acc_hash: "文件校验（SHA-256）",
      acc_faq: "常见问题（FAQ）",
      faq1_q: "悬浮条不显示或被游戏遮挡？",
      faq1_a:
        "请将游戏显示模式设为「无边框窗口化」（独占全屏会盖住置顶窗口，语音仍正常）。多屏可按 Ctrl+Alt+L 解锁拖动位置。",
      faq2_q: "Windows SmartScreen 提示拦截？",
      faq2_a:
        "开源免费构建暂无商业代码签名，点「更多信息 → 仍要运行」即可。也可展开上方 SHA-256 核验压缩包和主程序。",
      faq3_q: "会不会影响存档或修改游戏文件？",
      faq3_a:
        "不会。工具只读取游戏内存中的飞行状态，不写入游戏文件或存档，运行期间不联网上传数据。",
      faq4_q: "提示「语音包异常」或没有声音？",
      faq4_a:
        "确认 assets 目录与 apbu-first-officer.exe 位于同一文件夹，不要单独移动 exe。也可在「设置 → 关于」里点重连音频。",
      btn_copy: "复制",
      copied: "已复制到剪贴板",
      copied_code_prefix: "已复制提取码 ",
      copy_fail: "复制失败，请手动选中复制",
      baidu_pending_toast: "百度网盘链接暂未配置，请先使用 GitHub Release 下载",
      footer_disclaimer:
        "《ALL PASSENGERS BUCKLE UP》非官方开源伴侣工具，与 Bonkworks 无关联，不含任何游戏素材。",
    },
    en: {
      page_title: "APBU First Officer — Flight Navigation Copilot",
      hero_tag: "ALL PASSENGERS BUCKLE UP · Copilot",
      hero_by: "by",
      hero_desc:
        "Unofficial open-source copilot for ALL PASSENGERS BUCKLE UP. Top-edge HUD overlay, offline voice callouts, and optional game-mic broadcast in a 24 MB portable zip.",
      cta_direct: "Direct Download (.zip)",
      cta_github: "GitHub Release",
      cta_baidu: "Baidu Netdisk",
      cta_baidu_pending: "Baidu Netdisk (Soon)",
      code_label: "Code",
      release_notes: "Release notes",
      star_prompt: "Free & open source · If this helps, consider starring on GitHub",
      star_btn: "Star on GitHub",
      bili_label: "Bilibili Demo",
      bili_desc: "Watch the in-game overlay and voice callouts",
      hud_title: "HUD Preview",
      sc_cruise: "Cruise",
      sc_ridge: "Ridge Climb · P1",
      sc_fire: "Alert · P0",
      sc_mic: "Public Mic · MIC",
      sc_en: "EN Avionics · EN",
      hud_note:
        "Illustrative mock; the native app is a borderless transparent overlay with click-through when locked and 80%–140% scaling.",
      setup_title: "Quick Start",
      s1_t: "Extract the zip",
      s1_d: "Unzip anywhere and keep the assets folder beside the executable. No installer needed.",
      s2_t: "First-run guide",
      s2_d: "Launch the app and pick your voice pack, verbosity tier, and optional public mic.",
      s3_t: "Fly borderless",
      s3_d: "Set the game to Borderless Windowed. Sit in Pilot or Copilot to show the HUD.",
      contrib_title: "Voice Scripts & Custom Voices",
      contrib_desc: "Download the full Excel script sheet, edit or pitch new lines, and email them to 949140960@qq.com. Custom voice collaborations welcome.",
      contrib_dl: "Download Script (.xlsx)",
      contrib_copy_mail: "Copy email",
      acc_hotkeys: "Hotkeys & Public Mic",
      hk_mute: "Mute / Unmute",
      hk_mic: "Public Mic Toggle",
      hk_hud: "Show / Hide HUD",
      hk_lock: "Lock / Unlock Drag",
      hk_pack: "Cycle Voice Pack",
      hk_tier: "Cycle Tier",
      mic_title: "Public Mic Setup (Optional · VB-CABLE)",
      mic_s1: "Install free VB-CABLE and reboot once.",
      mic_s2: "Select CABLE Input as the virtual output in settings and CABLE Output as your game mic.",
      mic_s3: "Toggle with Ctrl+Alt+Shift+B. It always starts OFF to prevent accidental broadcast.",
      acc_hash: "Checksums (SHA-256)",
      acc_faq: "FAQ",
      faq1_q: "HUD hidden or behind the game?",
      faq1_a:
        "Switch the game to Borderless Windowed (exclusive fullscreen covers overlays; audio still plays). Press Ctrl+Alt+L to unlock and drag.",
      faq2_q: "Windows SmartScreen warning?",
      faq2_a:
        "Unsigned open-source build — click More info → Run anyway. You can verify the SHA-256 checksums above.",
      faq3_q: "Does it modify game files or saves?",
      faq3_a:
        "No. It only reads telemetry from game memory, never writes to game files or saves, and does not upload data.",
      faq4_q: "Voice pack error or no audio?",
      faq4_a:
        "Keep the assets folder beside apbu-first-officer.exe. You can also click Reconnect Audio under Settings → About.",
      btn_copy: "Copy",
      copied: "Copied to clipboard",
      copied_code_prefix: "Copied code ",
      copy_fail: "Copy failed — please copy manually",
      baidu_pending_toast: "Baidu Netdisk link is not configured yet — use GitHub Release for now",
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

  function showToast(msg) {
    const el = document.getElementById("toast");
    if (!el) return;
    el.textContent = msg;
    el.classList.add("show");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("show"), 2000);
  }

  function setHref(id, url) {
    const el = document.getElementById(id);
    if (el && url) el.href = url;
  }

  function syncConfig() {
    const version = cfg.version || "v1.0.1";
    const sizeLabel = cfg.fileSizeLabel || "24.0 MiB";
    const directUrl = ((cfg.downloads && cfg.downloads.direct && cfg.downloads.direct.url) || "").trim();
    const ghUrl = ((cfg.downloads && cfg.downloads.github && cfg.downloads.github.url) || "").trim();
    const releasePage = ((cfg.downloads && cfg.downloads.github && cfg.downloads.github.releasePage) || "").trim();
    const bdUrl = ((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.url) || "").trim();
    const bdCode = ((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.code) || "").trim();
    const links = cfg.links || {};
    const dict = I18N[curLang];

    document.querySelectorAll('[data-cfg="version"]').forEach((el) => {
      el.textContent = version;
    });
    document.querySelectorAll('[data-cfg="fileMeta"]').forEach((el) => {
      el.textContent = `Windows 10/11 x64 · ${sizeLabel}`;
    });
    document.querySelectorAll('[data-cfg="zipLabel"]').forEach((el) => {
      el.textContent = cfg.fileName ? `ZIP SHA-256 · ${cfg.fileName}` : "ZIP SHA-256";
    });
    document.querySelectorAll('[data-cfg="sha256Zip"]').forEach((el) => {
      el.textContent = cfg.sha256Zip || "";
    });
    document.querySelectorAll('[data-cfg="sha256Exe"]').forEach((el) => {
      el.textContent = cfg.sha256Exe || "";
    });
    document.querySelectorAll('[data-cfg="bvid"]').forEach((el) => {
      el.textContent = links.bilibiliBvid || "";
    });

    setHref("headerGithubLink", links.repo);
    setHref("heroAuthorLink", links.author);
    setHref("heroStarBtn", links.repo);
    setHref("githubBtn", ghUrl);
    setHref("releaseNotesLink", releasePage);
    setHref("biliCard", links.bilibili);
    setHref("footerLicense", links.license);
    setHref("footerAuthor", links.author);
    setHref("footerRepo", links.repo);
    setHref("footerIssues", links.issues);

    const footerMail = document.getElementById("footerMail");
    if (footerMail && links.email) {
      footerMail.href = `mailto:${links.email}`;
      footerMail.textContent = links.email;
    }

    // Direct node button toggles primary CTA priority.
    const directBtn = document.getElementById("directBtn");
    const githubBtn = document.getElementById("githubBtn");
    if (directBtn && githubBtn) {
      if (directUrl) {
        directBtn.hidden = false;
        directBtn.href = directUrl;
        directBtn.setAttribute("download", cfg.fileName || "");
        directBtn.classList.add("btn-primary");
        directBtn.classList.remove("btn-secondary");
        githubBtn.classList.remove("btn-primary");
        githubBtn.classList.add("btn-secondary");
      } else {
        directBtn.hidden = true;
        directBtn.href = "#";
        directBtn.removeAttribute("download");
        githubBtn.classList.add("btn-primary");
        githubBtn.classList.remove("btn-secondary");
      }
    }

    // Baidu Netdisk button + explicit extraction code chip.
    const baiduBtn = document.getElementById("baiduBtn");
    const baiduBtnLabel = document.getElementById("baiduBtnLabel");
    const baiduCodeChip = document.getElementById("baiduCodeChip");
    const baiduCodeText = document.getElementById("baiduCodeText");

    if (baiduBtn && baiduBtnLabel) {
      if (bdUrl) {
        baiduBtn.href = bdUrl;
        baiduBtn.target = "_blank";
        baiduBtn.rel = "noopener noreferrer";
        baiduBtn.classList.remove("btn-disabled");
        baiduBtn.removeAttribute("aria-disabled");
        baiduBtnLabel.textContent = dict.cta_baidu;
      } else {
        baiduBtn.href = "#";
        baiduBtn.removeAttribute("target");
        baiduBtn.removeAttribute("rel");
        baiduBtn.classList.add("btn-disabled");
        baiduBtn.setAttribute("aria-disabled", "true");
        baiduBtnLabel.textContent = dict.cta_baidu_pending;
      }
    }

    if (baiduCodeChip && baiduCodeText) {
      if (bdUrl && bdCode) {
        baiduCodeChip.hidden = false;
        baiduCodeText.textContent = bdCode;
      } else {
        baiduCodeChip.hidden = true;
        baiduCodeText.textContent = "";
      }
    }
  }

  function renderScenario(key) {
    const sc = SCENARIOS[key] || SCENARIOS.cruise;
    curScenario = key in SCENARIOS ? key : "cruise";
    const isEn = curLang === "en";
    const bar = document.getElementById("simBar");
    if (!bar) return;

    bar.dataset.severity = sc.severity;
    const roleDot = document.getElementById("simRoleDot");
    if (roleDot) roleDot.style.background = sc.roleColor;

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
    navBot.textContent = "";
    (isEn ? sc.navBot.en : sc.navBot.zh).split(/\s{3}/).forEach((seg) => {
      const span = document.createElement("span");
      span.textContent = seg;
      navBot.appendChild(span);
    });

    const telemEl = document.getElementById("simTelem");
    telemEl.textContent = "";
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
    lampsEl.textContent = "";
    sc.lamps.forEach((lamp) => {
      const span = document.createElement("span");
      span.className = "hud-lamp" + (lamp.cls ? ` ${lamp.cls}` : "");
      span.textContent = isEn ? lamp.en : lamp.zh;
      lampsEl.appendChild(span);
    });

    const cap = document.getElementById("simCaption");
    cap.dataset.severity = sc.severity;
    document.getElementById("simCaptionText").textContent = isEn ? sc.caption.en : sc.caption.zh;

    document.querySelectorAll(".hud-tab").forEach((tab) => {
      tab.setAttribute("aria-selected", String(tab.dataset.scenario === curScenario));
    });
  }

  function applyLang(lang) {
    curLang = lang === "en" ? "en" : "zh";
    try {
      localStorage.setItem(LANG_KEY, curLang);
    } catch {
      // ignore storage errors
    }
    document.documentElement.lang = curLang === "en" ? "en" : "zh-CN";
    const dict = I18N[curLang];
    document.title = dict.page_title;

    const langBtn = document.getElementById("langToggle");
    if (langBtn) langBtn.textContent = curLang === "en" ? "中文" : "EN";

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      if (dict[key]) el.textContent = dict[key];
    });

    syncConfig();
    renderScenario(curScenario);
  }

  async function copyText(text, successMsg) {
    if (!text) return false;
    try {
      await navigator.clipboard.writeText(text);
      showToast(successMsg || I18N[curLang].copied);
      return true;
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = text;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        const ok = document.execCommand("copy");
        document.body.removeChild(ta);
        showToast(ok ? successMsg || I18N[curLang].copied : I18N[curLang].copy_fail);
        return ok;
      } catch {
        showToast(I18N[curLang].copy_fail);
        return false;
      }
    }
  }

  document.addEventListener("DOMContentLoaded", () => {
    applyLang(curLang);

    document.getElementById("langToggle")?.addEventListener("click", () => {
      applyLang(curLang === "zh" ? "en" : "zh");
    });

    document.querySelectorAll(".hud-tab").forEach((tab) => {
      tab.addEventListener("click", () => renderScenario(tab.dataset.scenario));
    });

    document.querySelectorAll("[data-copy-cfg]").forEach((btn) => {
      btn.addEventListener("click", () => {
        copyText(cfg[btn.getAttribute("data-copy-cfg")]);
      });
    });

    document.getElementById("copyBaiduCode")?.addEventListener("click", () => {
      copyText((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.code) || "");
    });
    document.getElementById("copyEmailBtn")?.addEventListener("click", () => {
      copyText((cfg.links && cfg.links.email) || "");
    });

    document.getElementById("baiduBtn")?.addEventListener("click", (ev) => {
      const bdUrl = ((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.url) || "").trim();
      const bdCode = ((cfg.downloads && cfg.downloads.baidu && cfg.downloads.baidu.code) || "").trim();
      if (!bdUrl) {
        ev.preventDefault();
        showToast(I18N[curLang].baidu_pending_toast);
        return;
      }
      if (bdCode && navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard
          .writeText(bdCode)
          .then(() => showToast(`${I18N[curLang].copied_code_prefix}${bdCode}`))
          .catch(() => {
            // Silent bonus copy; explicit visible code chip remains available.
          });
      }
    });
  });
})();
