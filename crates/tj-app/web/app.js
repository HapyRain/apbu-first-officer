/* ==========================================================================
 * APBU First Officer · Mobile Navigator PWA (WP-1C)
 * Pure native ES6. No external dependencies, no network resources besides
 * the same-origin LAN server endpoints defined in the frozen protocol.
 * ========================================================================== */
(function () {
  'use strict';

  /* ======================================================================
   * 1. Tiny DOM / utility helpers
   * ====================================================================== */

  function byId(id) { return document.getElementById(id); }

  function $all(sel, root) {
    return Array.prototype.slice.call((root || document).querySelectorAll(sel));
  }

  function clamp(v, lo, hi) { return v < lo ? lo : (v > hi ? hi : v); }

  function isFiniteNum(v) { return typeof v === 'number' && isFinite(v); }

  function toNum(v) {
    if (v === null || v === undefined || v === '') return null;
    var n = typeof v === 'number' ? v : Number(v);
    return isFinite(n) ? n : null;
  }

  function clearNode(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
  }

  function el(tag, cls, text) {
    var n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined && text !== null) n.textContent = String(text);
    return n;
  }

  function pad2(n) { return n < 10 ? '0' + n : String(n); }

  function safeJson(text) {
    try { return JSON.parse(text); } catch (e) { return null; }
  }

  function fmtInt(v) {
    var n = Math.round(Number(v) || 0);
    return String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  }

  function fmtKmNum(km) {
    if (!isFiniteNum(km)) return null;
    km = Math.max(0, km);
    if (km >= 100) return String(Math.round(km));
    return km.toFixed(1);
  }

  function formatKm(km) {
    var s = fmtKmNum(km);
    return s === null ? '—' : s + ' km';
  }

  function formatDist(m) {
    if (!isFiniteNum(m)) return '—';
    m = Math.max(0, m);
    if (m >= 1000) return (m / 1000).toFixed(m >= 10000 ? 0 : 1) + ' km';
    return Math.round(m) + ' m';
  }

  function formatDuration(sec) {
    if (!isFiniteNum(sec) || sec < 0) return '—';
    var s = Math.round(sec);
    var h = Math.floor(s / 3600);
    var m = Math.floor((s % 3600) / 60);
    var r = s % 60;
    if (h > 0) return h + ':' + pad2(m) + ':' + pad2(r);
    return m + ':' + pad2(r);
  }

  function formatEta(sec) {
    if (!isFiniteNum(sec) || sec <= 0) return '--:--';
    var s = Math.round(sec);
    var h = Math.floor(s / 3600);
    var m = Math.floor((s % 3600) / 60);
    var r = s % 60;
    if (h > 0) return h + ':' + pad2(m) + ':' + pad2(r);
    return pad2(m) + ':' + pad2(r);
  }

  /* ======================================================================
   * 2. Bilingual dictionary (zh_cn / en_us)
   * ====================================================================== */

  var I18N = {
    zh_cn: {
      'docTitle': 'APBU 副驾 · 手机航空导航仪',
      'app.brand': 'APBU 副驾',
      'app.sub': '数字孪生航空导航仪',
      'standby.sticker': '雷达',
      'badge.replay': '回放',

      'briefing.title': '航前简报',
      'briefing.distance': '航程',
      'briefing.danger': '危险度',
      'briefing.time': '时段',
      'briefing.ridge': '山脊',
      'briefing.weather': '天气',
      'briefing.checklist': '起飞检查单',
      'brief.night': '夜航',
      'brief.day': '昼间',
      'brief.ridgeNone': '无山脊',
      'brief.dest': '目的地：{name}',
      'brief.replay': '回放数据 · 合同信息可能不完整',

      'rig.title': '副驾起飞前速调台',
      'rig.tag': '机库速调',
      'rig.theme': '快捷皮肤',
      'topbar.toggleTarget': '切换播报端',
      'topbar.keepAwake': '屏幕常亮',
      'topbar.keepAwakeOn': '常亮',
      'topbar.keepAwakeOff': '休眠',

      'weather.Clear': '晴空',
      'weather.Turbulence': '颠簸',
      'weather.Storm': '雷暴',
      'weather.Ice': '结冰',
      'weather.AirPockets': '气穴',

      'checklist.doors': '舱门',
      'checklist.belts': '安全带',
      'checklist.gear': '起落架',
      'checklist.flaps': '襟翼',
      'checklist.ap': '自动驾驶',

      'nav.rem': '剩余航程',
      'nav.eta': '预计到达',
      'nav.offroute': '偏航 {m} m',
      'turn.hold': '保持直飞',
      'turn.slightLeft': '微偏左',
      'turn.slightRight': '微偏右',
      'turn.left': '左转',
      'turn.right': '右转',

      'telem.alt': '高度 ALT',
      'telem.spd': '空速 SPD',
      'telem.fuel': '油量 FUEL',
      'telem.hull': '机壳 HULL',
      'telem.throttle': '油门 {v}%',
      'telem.endurance': '续航 {v}',
      'telem.bleeding': '失血中!',
      'telem.integrity': '结构完整',

      'alerts.clear': '全部正常',
      'caption.standby': '语音待命',

      'conn.waiting': '等待连接',
      'conn.connected': '已连接',
      'conn.fallback': '已回退电脑',
      'banner.reconnecting': '连接中断，正在重连…',

      'status.waiting': '等待游戏',
      'status.lobby': '大厅待命',
      'status.boarding': '登机中',
      'status.results': '结算中',
      'status.gameover': '航班结束',
      'status.sub.waiting': '在电脑上启动游戏 · 保持同一 Wi-Fi',
      'status.sub.accessDenied': '游戏以管理员运行，请同样以管理员启动副驾',
      'status.sub.unsupported': '游戏版本暂不受支持',
      'status.sub.attaching': '正在接入游戏遥测…',
      'status.sub.lobby': '电脑端已就位 · 机库待命中',
      'status.sub.boarding': '登机中 · 系好安全带准备起飞',
      'status.sub.flight': '驾驶舱已连接 · 实时导航中',
      'status.sub.results': '本班结束 · 等待下一班',
      'status.sub.gameover': '航班结束 · 等待重新开始',

      'phase.Lobby': '大厅',
      'phase.Boarding': '登机',
      'phase.Takeoff': '起飞',
      'phase.Cruise': '巡航',
      'phase.Approach': '进近',
      'phase.Landed': '已落地',
      'phase.Results': '结算',
      'phase.GameOver': '结束',

      'gate.loadingTitle': '正在连接副驾…',
      'gate.loadingBody': '请保持手机与电脑在同一 Wi-Fi。',
      'gate.missingTitle': '缺少配对令牌',
      'gate.missingBody': '请用手机扫描电脑端“手机导航”页面上的二维码重新进入。',
      'gate.invalidTitle': '配对令牌无效或已过期',
      'gate.invalidBody': '请在电脑端重新打开二维码页面，并再次扫码。',
      'gate.networkTitle': '无法连接电脑端副驾',
      'gate.networkBody': '请确认手机与电脑连接同一 Wi-Fi 且副驾正在运行；正在自动重试…',
      'gate.sessionTitle': '配对会话已失效',
      'gate.sessionBody': '请在电脑端重新打开二维码页面，并再次扫码。',
      'gate.retry': '重新连接',

      'unlock.tag': '登机牌 · BOARDING PASS',
      'unlock.from': '出发',
      'unlock.to': '导航席',
      'unlock.flight': '航班',
      'unlock.seat': '座位',
      'unlock.gate': '登机口',
      'unlock.title': '手机航空导航仪',
      'unlock.subtitle': '轻点下方按钮，解锁手机语音播报',
      'unlock.iosNote': 'iOS 若无声请确认未开启侧边静音键并调高媒体音量',
      'unlock.button': '登机就绪 · 开启导航语音',
      'unlock.hint': '将同时开启屏幕常亮 · 音量由副驾掌控',
      'unlock.usePc': '暂用电脑播报进入',
      'unlock.unlocking': '正在解锁语音…',
      'unlock.failed': '解锁失败，请检查网络后重试',
      'unlock.unsupported': '当前浏览器不支持网页音频解码',
      'audio.tapToResume': '语音已暂停，轻点恢复播报',
      'keepAwake.lowPower': '系统省电模式限制自动播放，请关闭低电量模式或轻点屏幕重试',

      'displaced.title': '已有新设备接管导航',
      'displaced.body': '请在电脑端重新打开二维码并扫码。',

      'settings.open': '导航仪设置',
      'settings.close': '关闭',
      'settings.title': '导航仪设置',
      'settings.voice': '副驾音色',
      'settings.audition': '试听',
      'settings.auditionBusy': '试听中…',
      'settings.tier': '播报档位',
      'settings.volume': '音量',
      'settings.mute': '静音',
      'settings.unmute': '取消静音',
      'settings.target': '播报端',
      'settings.liteHud': '电脑端灵动岛简易 HUD',
      'settings.liteHudDesc': '手机播报时在电脑端显示迷你胶囊',
      'settings.theme': '主题皮肤',
      'settings.tune': '外观微调',
      'settings.accent': '主强调色',
      'settings.accentSwatches': '主强调色色卡',
      'settings.routeColor': '航线颜色',
      'settings.routeSwatches': '航线颜色色卡',
      'settings.resetColor': '默认',
      'settings.aircraft': '飞机涂装图标',
      'settings.resetAll': '恢复默认外观',
      'settings.foot': '设置会实时同步到电脑端',

      'voice.pro_nav': '专业导航',
      'voice.meme_copilot': '整活副驾',
      'voice.pro_nav_en': 'Pro Nav EN',
      'tier.minimal': '简洁',
      'tier.standard': '标准',
      'tier.detailed': '详细',
      'target.phone': '手机',
      'target.pc': '电脑',
      'target.fallbackShort': '回退电脑',
      'target.actual': '当前实际播报：{target}',
      'target.fallback': '手机链路超时，已自动回退到电脑播报',

      'theme.builtin': '内置',
      'theme.custom': '外置',
      'theme.dark': '深色',
      'theme.light': '浅色',

      'aircraft.classic_jet': '经典喷气',
      'aircraft.paper_plane': '纸飞机',
      'aircraft.chibi_prop': '萌趣螺旋桨',
      'aircraft.arrow_beacon': '信标箭头',

      'toast.auditionSent': '已发送试听',
      'toast.auditionFailed': '试听失败，请重试',
      'toast.resetDone': '已恢复默认外观',

      'map.ridge': '山脊',
      'map.safe': '建议',
      'map.dest': '终点',
      'map.dep': 'DEP',
      'map.follow': '跟随',
      'map.svs': '3D进近',
      'map.overview': '全局',
      'map.panorama': '全局',
      'map.zoomIn': '放大航图',
      'map.zoomOut': '缩小航图',
      'map.above': '高',
      'map.below': '低',
      'map.sameAlt': '同高',
      'map.threat': '威胁',
      'map.waiting': '等待航图数据…',
      'svs.flare': '拉平 FLARE',
      'svs.onSlope': '下滑道正常',
      'svs.high': '偏高',
      'svs.low': '偏低',
      'svs.recSpd': '建议进近',
      'svs.recVs': '下降率',
      'svs.gear': '起落架',
      'svs.flaps': '襟翼',
      'svs.belts': '安全带',
      'svs.ap': 'AP',

      'threat.FastType1': '高速威胁',
      'threat.SlowType2': '慢速障碍',
      'threat.Birds': '鸟群',
      'threat.FastType5': '高速威胁',
      'threat.Unknown': '未知目标'
    },
    en_us: {
      'docTitle': 'APBU First Officer · Mobile Navigator',
      'app.brand': 'APBU FO',
      'app.sub': 'Digital Twin Air Navigator',
      'standby.sticker': 'RADAR',
      'badge.replay': 'REPLAY',

      'briefing.title': 'Preflight Briefing',
      'briefing.distance': 'Distance',
      'briefing.danger': 'Danger',
      'briefing.time': 'Time',
      'briefing.ridge': 'Ridge',
      'briefing.weather': 'Weather',
      'briefing.checklist': 'Takeoff checklist',
      'brief.night': 'Night',
      'brief.day': 'Day',
      'brief.ridgeNone': 'No ridge',
      'brief.dest': 'Destination: {name}',
      'brief.replay': 'Replay data · contract info may be partial',

      'rig.title': 'Pre-Flight Co-Pilot Rig',
      'rig.tag': 'HANGAR RIG',
      'rig.theme': 'Quick Theme',
      'topbar.toggleTarget': 'Switch audio output',
      'topbar.keepAwake': 'Screen keep-awake',
      'topbar.keepAwakeOn': 'Awake',
      'topbar.keepAwakeOff': 'Sleep',

      'weather.Clear': 'Clear',
      'weather.Turbulence': 'Turbulence',
      'weather.Storm': 'Storm',
      'weather.Ice': 'Ice',
      'weather.AirPockets': 'Air pockets',

      'checklist.doors': 'Doors',
      'checklist.belts': 'Belts',
      'checklist.gear': 'Gear',
      'checklist.flaps': 'Flaps',
      'checklist.ap': 'AP',

      'nav.rem': 'Remaining',
      'nav.eta': 'ETA',
      'nav.offroute': 'Off route {m} m',
      'turn.hold': 'Hold heading',
      'turn.slightLeft': 'Slight left',
      'turn.slightRight': 'Slight right',
      'turn.left': 'Turn left',
      'turn.right': 'Turn right',

      'telem.alt': 'ALT',
      'telem.spd': 'SPD',
      'telem.fuel': 'FUEL',
      'telem.hull': 'HULL',
      'telem.throttle': 'Thr {v}%',
      'telem.endurance': 'Endur {v}',
      'telem.bleeding': 'Bleeding!',
      'telem.integrity': 'Integrity OK',

      'alerts.clear': 'All clear',
      'caption.standby': 'Voice standby',

      'conn.waiting': 'Waiting',
      'conn.connected': 'Linked',
      'conn.fallback': 'PC fallback',
      'banner.reconnecting': 'Connection lost — reconnecting…',

      'status.waiting': 'Waiting for game',
      'status.lobby': 'Lobby standby',
      'status.boarding': 'Boarding',
      'status.results': 'Debriefing',
      'status.gameover': 'Flight over',
      'status.sub.waiting': 'Start the game on PC · keep the same Wi-Fi',
      'status.sub.accessDenied': 'Game is elevated — run First Officer as admin too',
      'status.sub.unsupported': 'Game build is not supported yet',
      'status.sub.attaching': 'Attaching to game telemetry…',
      'status.sub.lobby': 'PC linked · holding on the apron',
      'status.sub.boarding': 'Boarding · buckle up for takeoff',
      'status.sub.flight': 'Cockpit linked · live navigation',
      'status.sub.results': 'Flight complete · awaiting next leg',
      'status.sub.gameover': 'Flight over · waiting to restart',

      'phase.Lobby': 'Lobby',
      'phase.Boarding': 'Boarding',
      'phase.Takeoff': 'Takeoff',
      'phase.Cruise': 'Cruise',
      'phase.Approach': 'Approach',
      'phase.Landed': 'Landed',
      'phase.Results': 'Results',
      'phase.GameOver': 'Game over',

      'gate.loadingTitle': 'Connecting to First Officer…',
      'gate.loadingBody': 'Keep your phone and PC on the same Wi-Fi.',
      'gate.missingTitle': 'Missing pairing token',
      'gate.missingBody': 'Scan the QR code on the PC “Mobile Navigator” page to enter again.',
      'gate.invalidTitle': 'Pairing token invalid or expired',
      'gate.invalidBody': 'Reopen the QR page on your PC and scan it again.',
      'gate.networkTitle': 'Cannot reach First Officer on PC',
      'gate.networkBody': 'Make sure phone and PC share Wi-Fi and the app is running; retrying automatically…',
      'gate.sessionTitle': 'Pairing session expired',
      'gate.sessionBody': 'Reopen the QR page on your PC and scan it again.',
      'gate.retry': 'Retry',

      'unlock.tag': 'BOARDING PASS',
      'unlock.from': 'From',
      'unlock.to': 'Nav seat',
      'unlock.flight': 'Flight',
      'unlock.seat': 'Seat',
      'unlock.gate': 'Gate',
      'unlock.title': 'Mobile Air Navigator',
      'unlock.subtitle': 'Tap below to unlock mobile voice audio',
      'unlock.iosNote': 'On iOS, ensure the mute switch is off and media volume is up',
      'unlock.button': 'Boarding Ready · Enable Voice',
      'unlock.hint': 'Also enables screen wake lock · volume is managed by First Officer',
      'unlock.usePc': 'Use PC audio instead',
      'unlock.unlocking': 'Unlocking audio…',
      'unlock.failed': 'Unlock failed — check network and try again',
      'unlock.unsupported': 'This browser does not support Web Audio decoding',
      'audio.tapToResume': 'Audio paused — tap to resume',
      'keepAwake.lowPower': 'Low power mode blocked autoplay; disable it or tap to retry',

      'displaced.title': 'Another device took over navigation',
      'displaced.body': 'Reopen the QR code on your PC and scan again.',

      'settings.open': 'Navigator settings',
      'settings.close': 'Close',
      'settings.title': 'Navigator Settings',
      'settings.voice': 'Voice Pack',
      'settings.audition': 'Audition',
      'settings.auditionBusy': 'Playing…',
      'settings.tier': 'Guidance Detail',
      'settings.volume': 'Volume',
      'settings.mute': 'Mute',
      'settings.unmute': 'Unmute',
      'settings.target': 'Audio Output',
      'settings.liteHud': 'PC Lite Dynamic-Island HUD',
      'settings.liteHudDesc': 'Show a compact capsule on the PC while phone audio is active',
      'settings.theme': 'Theme',
      'settings.tune': 'Appearance Tuning',
      'settings.accent': 'Accent color',
      'settings.accentSwatches': 'Accent color swatches',
      'settings.routeColor': 'Route color',
      'settings.routeSwatches': 'Route color swatches',
      'settings.resetColor': 'Default',
      'settings.aircraft': 'Aircraft Icon',
      'settings.resetAll': 'Reset Appearance to Defaults',
      'settings.foot': 'Settings sync to the PC in real time',

      'voice.pro_nav': 'Pro Nav',
      'voice.meme_copilot': 'Meme Copilot',
      'voice.pro_nav_en': 'Pro Nav EN',
      'tier.minimal': 'Minimal',
      'tier.standard': 'Standard',
      'tier.detailed': 'Detailed',
      'target.phone': 'Phone',
      'target.pc': 'PC',
      'target.fallbackShort': 'PC Fallback',
      'target.actual': 'Effective output: {target}',
      'target.fallback': 'Phone link timed out — automatically falling back to PC audio',

      'theme.builtin': 'Built-in',
      'theme.custom': 'Custom',
      'theme.dark': 'Dark',
      'theme.light': 'Light',

      'aircraft.classic_jet': 'Classic Jet',
      'aircraft.paper_plane': 'Paper Plane',
      'aircraft.chibi_prop': 'Chibi Prop',
      'aircraft.arrow_beacon': 'Arrow Beacon',

      'toast.auditionSent': 'Audition sent',
      'toast.auditionFailed': 'Audition failed, try again',
      'toast.resetDone': 'Appearance reset to defaults',

      'map.ridge': 'RIDGE',
      'map.safe': 'Rec',
      'map.dest': 'DEST',
      'map.dep': 'DEP',
      'map.follow': 'Track',
      'map.svs': '3D App',
      'map.overview': 'Full',
      'map.panorama': 'Full',
      'map.zoomIn': 'Zoom in',
      'map.zoomOut': 'Zoom out',
      'map.above': 'above',
      'map.below': 'below',
      'map.sameAlt': 'level',
      'map.threat': 'Threat',
      'map.waiting': 'Waiting for map data…',
      'svs.flare': 'FLARE',
      'svs.onSlope': 'ON SLOPE',
      'svs.high': 'HIGH',
      'svs.low': 'LOW',
      'svs.recSpd': 'REF SPD',
      'svs.recVs': 'VS REF',
      'svs.gear': 'GEAR',
      'svs.flaps': 'FLAPS',
      'svs.belts': 'BELTS',
      'svs.ap': 'AP',

      'threat.FastType1': 'Fast threat',
      'threat.SlowType2': 'Slow obstacle',
      'threat.Birds': 'Birds',
      'threat.FastType5': 'Fast threat',
      'threat.Unknown': 'Unknown contact'
    }
  };

  function t(key, vars) {
    var lang = state && state.language === 'en_us' ? 'en_us' : 'zh_cn';
    var dict = I18N[lang] || I18N.zh_cn;
    var s = dict[key];
    if (s === undefined) s = I18N.zh_cn[key];
    if (s === undefined) s = key;
    if (vars) {
      s = s.replace(/\{(\w+)\}/g, function (m, k) {
        return vars[k] !== undefined ? String(vars[k]) : m;
      });
    }
    return s;
  }

  /* ======================================================================
   * 3. Theme tokens, color helpers, fallback theme packs
   * ====================================================================== */

  var TOKEN_KEYS = [
    'bg_app', 'bg_panel', 'bg_map', 'map_grid', 'border',
    'text_primary', 'text_secondary', 'accent', 'route_line', 'route_done',
    'signal_ok', 'signal_warn', 'signal_crit',
    'radius_card', 'border_width', 'shadow_card'
  ];

  var AERO_TWIN_TOKENS = {
    bg_app: '#07111F',
    bg_panel: '#0E1B2E',
    bg_map: '#081526',
    map_grid: '#17304D',
    border: '#26466B',
    text_primary: '#EAF4FF',
    text_secondary: '#8AA7C7',
    accent: '#38BDF8',
    route_line: '#22D3EE',
    route_done: '#476282',
    signal_ok: '#34D399',
    signal_warn: '#F59E0B',
    signal_crit: '#FB7185',
    radius_card: '14px',
    border_width: '1px',
    shadow_card: '0 8px 24px rgba(2, 8, 20, 0.45)'
  };

  var DEFAULT_TOKENS = AERO_TWIN_TOKENS;

  var BUCKLE_UP_TOKENS = {
    bg_app: '#FFF7E8',
    bg_panel: '#FFFFFF',
    bg_map: '#DDF2FF',
    map_grid: '#B6DFF8',
    border: '#23324A',
    text_primary: '#1E293B',
    text_secondary: '#52627A',
    accent: '#FF6B35',
    route_line: '#0EA5E9',
    route_done: '#94A3B8',
    signal_ok: '#16A34A',
    signal_warn: '#F59E0B',
    signal_crit: '#EF4444',
    radius_card: '16px',
    border_width: '2.5px',
    shadow_card: '0 4px 0 #23324A'
  };

  var OBSIDIAN_TOKENS = {
    bg_app: '#0A0E14',
    bg_panel: '#121821',
    bg_map: '#0D1B26',
    map_grid: '#1E3345',
    border: '#3B4C63',
    text_primary: '#E6EDF7',
    text_secondary: '#8FA3BA',
    accent: '#FF6B35',
    route_line: '#38BDF8',
    route_done: '#64748B',
    signal_ok: '#22C55E',
    signal_warn: '#FBBF24',
    signal_crit: '#F43F5E',
    radius_card: '14px',
    border_width: '1.5px',
    shadow_card: '0 6px 18px rgba(0,0,0,0.45)'
  };

  var NORDIC_TOKENS = {
    bg_app: '#F4F6F9',
    bg_panel: '#FFFFFF',
    bg_map: '#E8F1F8',
    map_grid: '#C5D9E8',
    border: '#2C3E50',
    text_primary: '#1B2A3A',
    text_secondary: '#5B6B7C',
    accent: '#2563EB',
    route_line: '#0F766E',
    route_done: '#94A3B8',
    signal_ok: '#15803D',
    signal_warn: '#D97706',
    signal_crit: '#DC2626',
    radius_card: '12px',
    border_width: '2px',
    shadow_card: '0 2px 0 #2C3E50'
  };

  /* Offline fallback copies in case /api/pair omits themes (server is truth).
     Order matches crates/tj-app/src/mobile/themes.rs verbatim. */
  var FALLBACK_THEMES = [
    {
      schema_version: 1, id: 'aero_twin', name_zh: '数字孪生', name_en: 'Aero Twin',
      is_dark: true, builtin: true, tokens: AERO_TWIN_TOKENS
    },
    {
      schema_version: 1, id: 'obsidian_cockpit', name_zh: '黑曜驾驶舱', name_en: 'Obsidian Cockpit',
      is_dark: true, builtin: true, tokens: OBSIDIAN_TOKENS
    },
    {
      schema_version: 1, id: 'nordic_alabaster', name_zh: '北欧雪花石', name_en: 'Nordic Alabaster',
      is_dark: false, builtin: true, tokens: NORDIC_TOKENS
    },
    {
      schema_version: 1, id: 'buckle_up_aero', name_zh: '胡闹航电', name_en: 'Buckle-Up Aero',
      is_dark: false, builtin: true, tokens: BUCKLE_UP_TOKENS
    }
  ];

  var SWATCH_COLORS = [
    { hex: '#FF6B35', name_zh: '胡闹橙', name_en: 'Aero Orange' },
    { hex: '#0EA5E9', name_zh: '晴空蓝', name_en: 'Clear Sky' },
    { hex: '#10B981', name_zh: '翡翠绿', name_en: 'Emerald' },
    { hex: '#F59E0B', name_zh: '雷达琥珀', name_en: 'Radar Amber' },
    { hex: '#EF4444', name_zh: '警戒红', name_en: 'Alert Red' },
    { hex: '#8B5CF6', name_zh: '夜航紫', name_en: 'Night Violet' },
    { hex: '#06B6D4', name_zh: '航电青', name_en: 'Avionics Cyan' },
    { hex: '#F43F5E', name_zh: '信号玫红', name_en: 'Signal Rose' }
  ];

  var HEX6 = /^#[0-9a-fA-F]{6}$/;
  var AIRCRAFT_ICONS = ['classic_jet', 'paper_plane', 'chibi_prop', 'arrow_beacon'];

  function validHex6(v) { return typeof v === 'string' && HEX6.test(v); }

  function parseColor(str) {
    if (typeof str !== 'string') return null;
    var s = str.trim();
    var m = /^#([0-9a-fA-F]+)$/.exec(s);
    if (m) {
      var h = m[1];
      var r, g, b, a = 1;
      if (h.length === 3 || h.length === 4) {
        r = parseInt(h.charAt(0) + h.charAt(0), 16);
        g = parseInt(h.charAt(1) + h.charAt(1), 16);
        b = parseInt(h.charAt(2) + h.charAt(2), 16);
        if (h.length === 4) a = parseInt(h.charAt(3) + h.charAt(3), 16) / 255;
        return { r: r, g: g, b: b, a: a };
      }
      if (h.length === 6 || h.length === 8) {
        r = parseInt(h.substr(0, 2), 16);
        g = parseInt(h.substr(2, 2), 16);
        b = parseInt(h.substr(4, 2), 16);
        if (h.length === 8) a = parseInt(h.substr(6, 2), 16) / 255;
        return { r: r, g: g, b: b, a: a };
      }
      return null;
    }
    m = /^rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)(?:\s*[,\/]\s*([0-9.]+%?))?\s*\)$/i.exec(s);
    if (m) {
      var a2 = 1;
      if (m[4] !== undefined) {
        if (m[4].charAt(m[4].length - 1) === '%') a2 = parseFloat(m[4]) / 100;
        else a2 = parseFloat(m[4]);
      }
      return {
        r: clamp(parseFloat(m[1]), 0, 255),
        g: clamp(parseFloat(m[2]), 0, 255),
        b: clamp(parseFloat(m[3]), 0, 255),
        a: clamp(isFinite(a2) ? a2 : 1, 0, 1)
      };
    }
    return null;
  }

  function alphaColor(color, alpha) {
    var c = parseColor(color);
    if (!c) return null;
    return 'rgba(' + Math.round(c.r) + ', ' + Math.round(c.g) + ', ' + Math.round(c.b) + ', ' +
      clamp(alpha * c.a, 0, 1).toFixed(3) + ')';
  }

  function blendColor(fg, bg, alpha) {
    var a = parseColor(fg), b = parseColor(bg);
    if (!a) return fg;
    if (!b) return fg;
    var r = Math.round(a.r * alpha + b.r * (1 - alpha));
    var g = Math.round(a.g * alpha + b.g * (1 - alpha));
    var bl = Math.round(a.b * alpha + b.b * (1 - alpha));
    return 'rgb(' + r + ', ' + g + ', ' + bl + ')';
  }

  function luminance(c) {
    function ch(v) {
      v = v / 255;
      return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    }
    return 0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b);
  }

  function contrastColor(color) {
    var c = parseColor(color);
    if (!c) return '#101828';
    return luminance(c) > 0.27 ? '#101828' : '#FFFFFF';
  }

  function toHex6(color, fallback) {
    var c = parseColor(color);
    if (!c) return fallback || null;
    function hx(v) { var s = Math.round(clamp(v, 0, 255)).toString(16); return s.length < 2 ? '0' + s : s; }
    return ('#' + hx(c.r) + hx(c.g) + hx(c.b)).toUpperCase();
  }

  function safeCssColor(v, fb) {
    if (typeof v === 'string' && /^(#[0-9a-fA-F]{3,8}|rgba?\([^)]*\))$/.test(v.trim())) return v.trim();
    return fb || '#888888';
  }

  function normalizeThemes(list) {
    if (!Array.isArray(list)) return [];
    var out = [];
    list.forEach(function (p) {
      if (!p || typeof p !== 'object' || typeof p.id !== 'string' || !p.id) return;
      var toks = {};
      if (p.tokens && typeof p.tokens === 'object') {
        TOKEN_KEYS.forEach(function (k) {
          if (typeof p.tokens[k] === 'string' && p.tokens[k]) toks[k] = p.tokens[k];
        });
      }
      out.push({
        schema_version: isFiniteNum(p.schema_version) ? p.schema_version : 1,
        id: p.id,
        name_zh: typeof p.name_zh === 'string' && p.name_zh ? p.name_zh : p.id,
        name_en: typeof p.name_en === 'string' && p.name_en ? p.name_en : p.id,
        is_dark: !!p.is_dark,
        builtin: !!p.builtin,
        tokens: toks
      });
    });
    return out;
  }

  /* ======================================================================
   * 4. Application state
   * ====================================================================== */

  function defaultConfig() {
    return {
      voice_pack: 'pro_nav',
      tier: 'standard',
      volume: 0.85,
      muted: false,
      audio_target: 'phone',
      lite_hud_enabled: false,
      theme_id: 'aero_twin',
      custom_accent: null,
      custom_route_color: null,
      aircraft_icon: 'classic_jet',
      language: 'zh_cn'
    };
  }

  function defaultMobile() {
    return {
      connection: 'waiting',
      audio_target: 'phone',
      effective_audio_target: 'phone',
      audio_unlocked: false
    };
  }

  var state = {
    token: null,
    clientId: null,
    session: null,
    protocolVersion: null,
    isReplay: false,
    language: 'zh_cn',
    langApplied: null,
    config: defaultConfig(),
    themes: [],
    vm: null,
    phase: null,
    mobile: defaultMobile(),
    nowPlaying: null,
    inFlight: false,
    view: 'standby',

    /* auth / audio ritual */
    authUnlocked: false,
    wasUnlocked: false,
    pcBypassUnlock: false,
    unlocking: false,
    unlockError: null,
    wakeLock: null,

    /* realtime */
    sseConnected: false,
    sseFailed: false,
    es: null,
    displaced: false,
    gate: { visible: true, kind: 'loading', detail: null },

    /* captions */
    caption: null,
    lastCaptionText: '',
    captionExtra: 0,
    lastNpKey: null,
    lastPillKey: null,

    /* theme */
    themeSig: '',
    cssColors: null,

    /* settings drawer */
    settingsOpen: false
  };

  var pending = {};        // key -> { value, until }
  var pendingTimers = {};
  var postTimers = {};
  var postQueue = {};
  var postInFlight = {};
  var postLatest = {};
  var pairingInFlight = false;
  var reconnectTimer = null;
  var reconnectAttempts = 0;
  var gateRetryTimer = null;
  var gateRetryCount = 0;
  var heartbeatTimer = null;
  var captionTimer = null;
  var toastTimer = null;

  /* Return the config with local optimistic overrides layered on top. */
  function effectiveConfig() {
    var cfg = Object.assign({}, state.config);
    var now = Date.now();
    Object.keys(pending).forEach(function (k) {
      if (pending[k].until < now) { delete pending[k]; return; }
      cfg[k] = pending[k].value;
    });
    return cfg;
  }

  function applyPending(key, value, ttl) {
    var ms = ttl || 2500;
    pending[key] = { value: value, until: Date.now() + ms };
    if (pendingTimers[key]) clearTimeout(pendingTimers[key]);
    pendingTimers[key] = setTimeout(function () {
      pendingTimers[key] = null;
      if (pending[key] && pending[key].until <= Date.now()) delete pending[key];
      renderFromState();
    }, ms + 140);
  }

  function clearPending(key) {
    delete pending[key];
    if (pendingTimers[key]) { clearTimeout(pendingTimers[key]); pendingTimers[key] = null; }
  }

  function clearAllPending() {
    Object.keys(pending).forEach(function (k) { delete pending[k]; });
    Object.keys(pendingTimers).forEach(function (k) {
      if (pendingTimers[k]) clearTimeout(pendingTimers[k]);
      pendingTimers[k] = null;
    });
  }

  /* ======================================================================
   * 5. Inline SVG artwork (aircraft + turn arrows)
   * ====================================================================== */

  function iconSvg(id, c) {
    c = c || {};
    function svgCol(v, fb) {
      return (typeof v === 'string' && /^(#[0-9a-fA-F]{3,8}|rgba?\([0-9.,\s%]+\))$/.test(v.trim())) ? v.trim() : fb;
    }
    c = {
      border: svgCol(c.border, '#23324A'),
      accent: svgCol(c.accent, '#FF6B35'),
      route: svgCol(c.route, '#0EA5E9'),
      panel: svgCol(c.panel, '#FFFFFF')
    };
    var stroke = 'stroke="' + c.border + '" stroke-width="3" stroke-linejoin="round" stroke-linecap="round"';
    var body;
    if (id === 'paper_plane') {
      body =
        '<path d="M61 32 L7 11 L20 32 L7 53 Z" fill="' + c.panel + '" ' + stroke + '/>' +
        '<path d="M20 32 L61 32" fill="none" ' + stroke + '/>' +
        '<path d="M20 32 L15 44 L45 32 Z" fill="' + c.accent + '" ' + stroke + '/>';
    } else if (id === 'chibi_prop') {
      body =
        '<path d="M17 25 L7 18 L9 32 L17 32 Z" fill="' + c.route + '" ' + stroke + '/>' +
        '<rect x="24" y="7" width="20" height="13" rx="6" fill="' + c.route + '" ' + stroke + '/>' +
        '<rect x="24" y="44" width="20" height="13" rx="6" fill="' + c.route + '" ' + stroke + '/>' +
        '<ellipse cx="33" cy="32" rx="19" ry="14" fill="' + c.accent + '" ' + stroke + '/>' +
        '<circle cx="40" cy="32" r="6.5" fill="' + c.panel + '" ' + stroke + '/>' +
        '<circle cx="42" cy="30" r="2" fill="' + c.route + '" stroke="none"/>' +
        '<rect x="52" y="13" width="5" height="38" rx="2.5" fill="' + c.panel + '" ' + stroke + '/>' +
        '<circle cx="54.5" cy="32" r="4.5" fill="' + c.panel + '" ' + stroke + '/>';
    } else if (id === 'arrow_beacon') {
      body =
        '<path d="M60 32 L12 11 Q19 22 19 32 Q19 42 12 53 Z" fill="' + c.accent + '" ' + stroke + '/>' +
        '<path d="M29 32 L47 32" fill="none" stroke="' + c.panel + '" stroke-width="4" stroke-linecap="round"/>' +
        '<circle cx="16" cy="32" r="3.2" fill="' + c.panel + '" ' + stroke + ' stroke-width="2"/>' +
        '<path d="M26 15 L33 22 M26 49 L33 42" fill="none" ' + stroke + ' stroke-width="2.5"/>';
    } else {
      /* classic_jet */
      body =
        '<path d="M36 27 L23 9 L31 9 L46 26 Z" fill="' + c.route + '" ' + stroke + '/>' +
        '<path d="M36 37 L23 55 L31 55 L46 38 Z" fill="' + c.route + '" ' + stroke + '/>' +
        '<path d="M14 28 L6 16 L13 16 L20 27 Z" fill="' + c.route + '" ' + stroke + '/>' +
        '<path d="M14 36 L6 48 L13 48 L20 37 Z" fill="' + c.route + '" ' + stroke + '/>' +
        '<path d="M9 32 C9 26 18 24 30 24 L48 24 C56 24 62 28 62 32 C62 36 56 40 48 40 L30 40 C18 40 9 38 9 32 Z" fill="' + c.panel + '" ' + stroke + '/>' +
        '<path d="M23 30 L46 30" fill="none" stroke="' + c.accent + '" stroke-width="3.5" stroke-linecap="round"/>' +
        '<path d="M50 30 L57 31 L57 33 L50 34 Z" fill="' + c.route + '" stroke="' + c.border + '" stroke-width="1.5" stroke-linejoin="round"/>';
    }
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">' + body + '</svg>';
  }

  var TURN_SVG = {
    hold: '<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"><path d="M32 56 V11"/><path d="M17 26 L32 10 L47 26"/></svg>',
    left: '<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"><path d="M45 56 V39 C45 25 35 17 21 17 H12"/><path d="M24 5 L12 17 L24 29"/></svg>',
    right: '<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"><path d="M19 56 V39 C19 25 29 17 43 17 H52"/><path d="M40 5 L52 17 L40 29"/></svg>',
    slightLeft: '<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(-24 32 32)"><path d="M32 56 V12"/><path d="M17 27 L32 11 L47 27"/></g></svg>',
    slightRight: '<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(24 32 32)"><path d="M32 56 V12"/><path d="M17 27 L32 11 L47 27"/></g></svg>'
  };

  var UI_SVG = {
    speakerOn: '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9.5 H7.8 L12.5 5.5 V18.5 L7.8 14.5 H4 Z"/><path d="M16.2 9 Q18.8 12 16.2 15"/><path d="M18.8 6.5 Q22.8 12 18.8 17.5"/></svg>',
    speakerOnSm: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9.5 H7.8 L12.5 5.5 V18.5 L7.8 14.5 H4 Z"/><path d="M16.2 9 Q18.8 12 16.2 15"/><path d="M18.8 6.5 Q22.8 12 18.8 17.5"/></svg>',
    speakerOff: '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9.5 H7.8 L12.5 5.5 V18.5 L7.8 14.5 H4 Z"/><line x1="16.2" y1="9.2" x2="21.4" y2="14.4"/><line x1="21.4" y1="9.2" x2="16.2" y2="14.4"/></svg>',
    speakerOffSm: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9.5 H7.8 L12.5 5.5 V18.5 L7.8 14.5 H4 Z"/><line x1="16.2" y1="9.2" x2="21.4" y2="14.4"/><line x1="21.4" y1="9.2" x2="16.2" y2="14.4"/></svg>',
    phone: '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="7" y="2.5" width="10" height="19" rx="2.5"/><line x1="11" y1="18" x2="13" y2="18"/></svg>',
    pc: '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="12" rx="2.2"/><line x1="8" y1="20" x2="16" y2="20"/><line x1="12" y1="16" x2="12" y2="20"/></svg>',
    fallback: '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5 L21 19.5 H3 Z"/><line x1="12" y1="9.5" x2="12" y2="14"/><circle cx="12" cy="16.8" r="0.7" fill="currentColor"/></svg>',
    sun: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><line x1="12" y1="2.8" x2="12" y2="5.2"/><line x1="12" y1="18.8" x2="12" y2="21.2"/><line x1="2.8" y1="12" x2="5.2" y2="12"/><line x1="18.8" y1="12" x2="21.2" y2="12"/><line x1="5.5" y1="5.5" x2="7.2" y2="7.2"/><line x1="16.8" y1="16.8" x2="18.5" y2="18.5"/><line x1="18.5" y1="5.5" x2="16.8" y2="7.2"/><line x1="7.2" y1="16.8" x2="5.5" y2="18.5"/></svg>',
    moon: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.2 14.5 A8.5 8.5 0 1 1 9.5 3.8 A6.6 6.6 0 0 0 20.2 14.5 Z"/></svg>',
    check: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><polyline points="5 12.5 10 17.5 19 6.5"/></svg>',
    starOn: '<svg viewBox="0 0 24 24" width="14" height="14" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><polygon points="12 2.8 14.9 8.7 21.4 9.6 16.7 14.2 17.8 20.6 12 17.5 6.2 20.6 7.3 14.2 2.6 9.6 9.1 8.7 12 2.8"/></svg>',
    starOff: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><polygon points="12 2.8 14.9 8.7 21.4 9.6 16.7 14.2 17.8 20.6 12 17.5 6.2 20.6 7.3 14.2 2.6 9.6 9.1 8.7 12 2.8"/></svg>',
    modeTrack: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 3 19 20 12 16 5 20 12 3"/></svg>',
    modePanorama: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M7 14 C10 10 14 14 17 9"/></svg>'
  };

  function svgSpan(cls, svgHtml) {
    var s = document.createElement('span');
    if (cls) s.className = cls;
    s.setAttribute('aria-hidden', 'true');
    s.innerHTML = svgHtml;
    return s;
  }

  var ALERT_SVGS = {
    Fire: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2.5 C15 6.5 18.5 9.5 18.5 14 A6.5 6.5 0 0 1 5.5 14 C5.5 11.2 7.2 8.7 8.8 7.2 C8.8 9.2 10 10.2 10.8 10.5 C10 7.6 10.8 4.8 12 2.5 Z" fill="var(--signal_crit)" fill-opacity="0.35"/></svg>',
    Breach: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9 H15 A3 3 0 1 0 12 6"/><path d="M3 13.5 H18.5 A2.5 2.5 0 1 1 16 16"/><path d="M3 18 H10.5"/></svg>',
    Engine: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3.5"/><path d="M12 3.5 V6 M12 18 V20.5 M3.5 12 H6 M18 12 H20.5 M6 6 L7.8 7.8 M16.2 16.2 L18 18 M18 6 L16.2 7.8 M7.8 16.2 L6 18"/></svg>',
    Power: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2.5 4.5 13.5 11.5 13.5 10.5 21.5 19.5 10.5 12.5 10.5 13 2.5" fill="var(--signal_warn)" fill-opacity="0.45"/></svg>',
    Ice: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="3" x2="12" y2="21"/><line x1="3" y1="12" x2="21" y2="12"/><line x1="5.6" y1="5.6" x2="18.4" y2="18.4"/><line x1="18.4" y1="5.6" x2="5.6" y2="18.4"/></svg>',
    Stall: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5 A8.5 8.5 0 1 1 4.2 15.2"/><polyline points="4 10 4.2 15.2 9.2 14.5"/></svg>',
    Gpws: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 19 L9 7.5 L13.2 14 L16 10.5 L21.5 19 Z" fill="var(--signal_warn)" fill-opacity="0.35"/><line x1="12" y1="3" x2="12" y2="6"/></svg>',
    BirdThreat: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 13 C5.5 9 9 9 11 12.5 C13 9 16.5 9 19 13"/><path d="M7.5 16.5 C9.5 13.5 12 13.5 13.5 16 C15 13.5 17.5 13.5 19.5 16.5"/></svg>',
    UnknownThreat: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M9.5 9.2 A2.6 2.6 0 1 1 12 12.6 V13.8"/><circle cx="12" cy="17" r="0.8" fill="currentColor"/></svg>',
    Door: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="3.5" width="12" height="17" rx="2"/><circle cx="14.5" cy="12" r="1" fill="currentColor"/></svg>',
    Gear: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="3.5" x2="12" y2="12"/><line x1="7.5" y1="15.5" x2="16.5" y2="15.5"/><circle cx="8" cy="17.5" r="2.5"/><circle cx="16" cy="17.5" r="2.5"/></svg>',
    Flaps: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5 L14 8 L20.5 14 L17.5 16.5 L11.5 12.5 L3 14 Z"/></svg>',
    Fuel: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4.5" y="4" width="10" height="16.5" rx="1.8"/><path d="M14.5 9 H17.5 A2 2 0 0 1 19.5 11 V16.5 A1.5 1.5 0 0 1 16.5 16.5 V13"/><line x1="7.5" y1="8.5" x2="11.5" y2="8.5"/></svg>',
    Nav: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polygon points="15.8 8.2 13.6 13.6 8.2 15.8 10.4 10.4 15.8 8.2"/></svg>',
    Weather: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 17.5 H17.5 A3.8 3.8 0 0 0 17.8 10 A5.2 5.2 0 0 0 7.8 8.8 A4.2 4.2 0 0 0 6.5 17.5 Z"/></svg>',
    CheckOk: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="var(--signal_ok)" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polyline points="8 12.5 10.8 15.3 16.2 9.2"/></svg>',
    Info: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><line x1="12" y1="11" x2="12" y2="16.2"/><circle cx="12" cy="7.6" r="0.8" fill="currentColor"/></svg>'
  };

  var ALERT_DEFAULT_SVG = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="5" fill="currentColor" fill-opacity="0.35"/></svg>';

  function alertSvg(kind) { return ALERT_SVGS[kind] || ALERT_DEFAULT_SVG; }

  var CHECK_KEYS = ['doors', 'belts', 'gear', 'flaps', 'ap'];

  var PRIORITY_RANK = { P0Critical: 0, P1High: 1, P2Normal: 2, P3Low: 3 };

  function normalizePriority(p) {
    return (p === 'P0Critical' || p === 'P1High' || p === 'P2Normal' || p === 'P3Low') ? p : 'P2Normal';
  }

  function normalizeWeather(k) {
    if (k === 'Turbulence' || k === 'Storm' || k === 'Ice' || k === 'AirPockets' || k === 'Clear') return k;
    return 'Clear';
  }

  var WEATHER_SVGS = {
    Clear: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4" fill="var(--signal_warn)" fill-opacity="0.35"/><line x1="12" y1="2.8" x2="12" y2="5.2"/><line x1="12" y1="18.8" x2="12" y2="21.2"/><line x1="2.8" y1="12" x2="5.2" y2="12"/><line x1="18.8" y1="12" x2="21.2" y2="12"/><line x1="5.5" y1="5.5" x2="7.2" y2="7.2"/><line x1="16.8" y1="16.8" x2="18.5" y2="18.5"/><line x1="18.5" y1="5.5" x2="16.8" y2="7.2"/><line x1="7.2" y1="16.8" x2="5.5" y2="18.5"/></svg>',
    Storm: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 14 H17.5 A3.5 3.5 0 0 0 17.8 7.2 A4.8 4.8 0 0 0 8.2 6.2 A3.8 3.8 0 0 0 6.5 14 Z"/><polyline points="12.5 14 10 18.2 13.4 18.2 11.2 21.8"/></svg>',
    Ice: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="2.8" x2="12" y2="21.2"/><line x1="2.8" y1="12" x2="21.2" y2="12"/><line x1="5.5" y1="5.5" x2="18.5" y2="18.5"/><line x1="18.5" y1="5.5" x2="5.5" y2="18.5"/></svg>',
    Turbulence: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8 C6 5.5 9 10.5 12 8 C15 5.5 18 10.5 21 8"/><path d="M3 13 C6 10.5 9 15.5 12 13 C15 10.5 18 15.5 21 13"/><path d="M3 18 C6 15.5 9 20.5 12 18 C15 15.5 18 20.5 21 18"/></svg>',
    AirPockets: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8" stroke-dasharray="4 3"/><circle cx="12" cy="12" r="3.5"/></svg>'
  };

  function weatherSvg(k) { return WEATHER_SVGS[normalizeWeather(k)] || WEATHER_SVGS.Clear; }

  function normalizeThreatKind(k) {
    if (typeof k === 'string') {
      if (k === 'FastType1' || k === 'SlowType2' || k === 'Birds' || k === 'FastType5') return k;
      return 'Unknown';
    }
    if (k && typeof k === 'object') return 'Unknown';
    return 'Unknown';
  }

  var BIOME_ZH = ['椰子机场', '尘土峡谷', '后悔山', '平原镇国际机场', '嘿哈国际机场', '遗忘堡', '山羊崖'];
  var BIOME_EN = ['Coconut Strip', 'Dusty Gulch', 'Mount Regret', 'Flatville Intl', 'Yeehaw Intl', 'Fort Forgotten', "Goat's Ledge"];

  function biomeName(b, lang) {
    var i = toNum(b);
    var arr = lang === 'en_us' ? BIOME_EN : BIOME_ZH;
    if (i !== null && i >= 0 && i < arr.length) return arr[Math.floor(i)];
    return lang === 'en_us' ? 'Unknown Airport' : '未知机场';
  }

  function phaseLabel(phase) {
    if (!phase) return '—';
    var key = 'phase.' + phase;
    var s = t(key);
    return s === key ? String(phase) : s;
  }

  /* ======================================================================
   * 6. Theme application
   * ====================================================================== */

  function currentIconColors() {
    var cs = getComputedStyle(document.documentElement);
    function g(name, fb) {
      var v = cs.getPropertyValue(name);
      v = v ? v.trim() : '';
      return v || fb;
    }
    return {
      border: g('--border', '#23324A'),
      accent: g('--accent', '#FF6B35'),
      route: g('--route_line', '#0EA5E9'),
      panel: g('--bg_panel', '#FFFFFF'),
      bg: g('--bg_map', '#DDF2FF'),
      mapBg: g('--bg_map', '#DDF2FF'),
      mapGrid: g('--map_grid', '#B6DFF8'),
      text: g('--text_primary', '#1E293B'),
      textSecondary: g('--text_secondary', '#52627A'),
      warn: g('--signal_warn', '#F59E0B'),
      crit: g('--signal_crit', '#EF4444'),
      ok: g('--signal_ok', '#16A34A'),
      done: g('--route_done', '#94A3B8')
    };
  }

  function currentTheme(cfg) {
    cfg = cfg || effectiveConfig();
    var list = state.themes && state.themes.length ? state.themes : normalizeThemes(FALLBACK_THEMES);
    var i;
    for (i = 0; i < list.length; i++) if (list[i].id === cfg.theme_id) return list[i];
    for (i = 0; i < list.length; i++) if (list[i].id === 'aero_twin') return list[i];
    return list[0];
  }

  function currentAircraftIcon(cfg) {
    cfg = cfg || effectiveConfig();
    return AIRCRAFT_ICONS.indexOf(cfg.aircraft_icon) >= 0 ? cfg.aircraft_icon : 'classic_jet';
  }

  function applyThemeIfNeeded(force) {
    var cfg = effectiveConfig();
    var th = currentTheme(cfg);
    if (!th) return;
    var sig = JSON.stringify([th.id, th.tokens, th.is_dark, cfg.custom_accent || '', cfg.custom_route_color || '']);
    if (!force && sig === state.themeSig) return;
    state.themeSig = sig;

    var tokens = Object.assign({}, DEFAULT_TOKENS, th.tokens || {});
    var root = document.documentElement;
    TOKEN_KEYS.forEach(function (k) {
      if (typeof tokens[k] === 'string' && tokens[k]) root.style.setProperty('--' + k, tokens[k]);
    });

    var accent = validHex6(cfg.custom_accent) ? cfg.custom_accent : (tokens.accent || DEFAULT_TOKENS.accent);
    var route = validHex6(cfg.custom_route_color) ? cfg.custom_route_color : (tokens.route_line || DEFAULT_TOKENS.route_line);
    root.style.setProperty('--accent', accent);
    root.style.setProperty('--route_line', route);

    var border = tokens.border || DEFAULT_TOKENS.border;
    var bgApp = tokens.bg_app || DEFAULT_TOKENS.bg_app;
    var bgPanel = tokens.bg_panel || DEFAULT_TOKENS.bg_panel;
    var mapGrid = tokens.map_grid || DEFAULT_TOKENS.map_grid;
    var warn = tokens.signal_warn || DEFAULT_TOKENS.signal_warn;
    var crit = tokens.signal_crit || DEFAULT_TOKENS.signal_crit;
    var ok = tokens.signal_ok || DEFAULT_TOKENS.signal_ok;

    var panelGlass = th.is_dark
      ? (alphaColor(bgPanel, 0.78) || bgPanel)
      : (alphaColor(bgPanel, 0.88) || bgPanel);
    var surfaceInset = th.is_dark
      ? (alphaColor(bgApp, 0.62) || bgApp)
      : (alphaColor(bgApp, 0.76) || bgApp);
    var bgGradient = th.is_dark
      ? ('radial-gradient(120% 80% at 50% 0%, ' + (alphaColor(route, 0.12) || 'transparent') + ' 0%, transparent 55%), linear-gradient(180deg, ' + blendColor(accent, bgApp, 0.06) + ' 0%, ' + bgApp + ' 62%, ' + blendColor('#02060D', bgApp, 0.35) + ' 100%)')
      : ('radial-gradient(110% 70% at 50% 0%, ' + (alphaColor(accent, 0.08) || 'transparent') + ' 0%, transparent 55%), linear-gradient(180deg, ' + bgApp + ' 0%, ' + blendColor(route, bgApp, 0.05) + ' 100%)');

    root.style.setProperty('--panel_glass', panelGlass);
    root.style.setProperty('--surface_inset', surfaceInset);
    root.style.setProperty('--bg_gradient', bgGradient);
    root.style.setProperty('--accent_soft', alphaColor(accent, 0.15) || 'rgba(56,189,248,0.15)');
    root.style.setProperty('--accent_tint', alphaColor(accent, 0.28) || 'rgba(56,189,248,0.28)');
    root.style.setProperty('--route_soft', alphaColor(route, 0.15) || 'rgba(34,211,238,0.15)');
    root.style.setProperty('--ok_soft', alphaColor(ok, 0.16) || 'rgba(52,211,153,0.16)');
    root.style.setProperty('--warn_soft', alphaColor(warn, 0.18) || 'rgba(245,158,11,0.18)');
    root.style.setProperty('--crit_soft', alphaColor(crit, 0.18) || 'rgba(251,113,133,0.18)');
    root.style.setProperty('--border_soft', th.is_dark ? 'rgba(138, 167, 199, 0.18)' : (alphaColor(border, 0.14) || 'rgba(35,50,74,0.14)'));
    root.style.setProperty('--glow_accent', '0 0 14px ' + (alphaColor(accent, 0.26) || 'transparent'));
    root.style.setProperty('--glow_route', '0 0 12px ' + (alphaColor(route, 0.24) || 'transparent'));
    root.style.setProperty('--glow_ok', '0 0 10px ' + (alphaColor(ok, 0.28) || 'transparent'));
    root.style.setProperty('--glow_warn', '0 0 12px ' + (alphaColor(warn, 0.26) || 'transparent'));
    root.style.setProperty('--glow_crit', '0 0 14px ' + (alphaColor(crit, 0.34) || 'transparent'));
    root.style.setProperty('--on_accent', contrastColor(accent));
    root.style.setProperty('--on_route', contrastColor(route));
    root.style.setProperty('--on_warn', contrastColor(warn));
    root.style.setProperty('--on_ok', contrastColor(ok));
    root.style.setProperty('--on_crit', contrastColor(crit));
    root.style.setProperty('--scrim', th.is_dark ? 'rgba(2, 6, 23, 0.72)' : (alphaColor(border, 0.42) || 'rgba(35,50,74,0.42)'));
    root.style.setProperty('--map_grid', mapGrid);

    root.setAttribute('data-theme', th.id);
    root.classList.toggle('theme-dark', !!th.is_dark);
    root.classList.toggle('theme-light', !th.is_dark);
    try { root.style.colorScheme = th.is_dark ? 'dark' : 'light'; } catch (e) {}

    var meta = byId('metaThemeColor');
    if (meta) meta.setAttribute('content', toHex6(bgApp, '#07111F'));

    /* Resolve computed palette for canvas + inline SVG generation. */
    state.cssColors = currentIconColors();
    mapAnim.images = {};
    mapAnim.imgKey = '';
    var box = byId('aircraftOptions');
    if (box) box.removeAttribute('data-sig');
    refreshAircraftPreviews();
  }

  function refreshAircraftPreviews() {
    var c = state.cssColors;
    if (!c) return;
    $all('[data-aircraft-preview]').forEach(function (n) {
      n.innerHTML = iconSvg(n.getAttribute('data-aircraft-preview'), c);
    });
  }

  /* ======================================================================
   * 7. Settings transport (optimistic + debounced)
   * ====================================================================== */

  function isValidSetting(key, value) {
    switch (key) {
      case 'voice_pack': return value === 'pro_nav' || value === 'meme_copilot' || value === 'pro_nav_en';
      case 'tier': return value === 'minimal' || value === 'standard' || value === 'detailed';
      case 'volume': return isFiniteNum(value) && value >= 0 && value <= 1;
      case 'muted': return typeof value === 'boolean';
      case 'audio_target': return value === 'phone' || value === 'pc';
      case 'lite_hud_enabled': return typeof value === 'boolean';
      case 'theme_id': return typeof value === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(value);
      case 'custom_accent':
      case 'custom_route_color':
        return value === null || value === '' || validHex6(value);
      case 'aircraft_icon': return AIRCRAFT_ICONS.indexOf(value) >= 0;
      default: return false;
    }
  }

  function sanitizePatch(patch) {
    var out = {};
    Object.keys(patch || {}).forEach(function (k) {
      var v = patch[k];
      if (k === 'custom_accent' || k === 'custom_route_color') {
        if (v === null || v === '') { out[k] = null; return; }
        if (validHex6(v)) out[k] = v.toUpperCase();
        return;
      }
      if (isValidSetting(k, v)) out[k] = v;
    });
    return out;
  }

  function apiPost(path, body) {
    var headers = { 'Content-Type': 'application/json' };
    if (state.session && path !== '/api/pair') headers['X-APBU-Session'] = state.session;
    return fetch(path, {
      method: 'POST',
      headers: headers,
      body: JSON.stringify(body || {}),
      cache: 'no-store'
    });
  }

  function sendSettings(patch, tag) {
    var body = sanitizePatch(patch);
    var keys = Object.keys(body);
    if (!keys.length) return Promise.resolve(false);
    if (!state.session || state.displaced) return Promise.resolve(false);
    var tKey = tag || keys.slice().sort().join(',');
    if (postInFlight[tKey]) {
      postLatest[tKey] = Object.assign(postLatest[tKey] || {}, body);
      return Promise.resolve(true);
    }
    postInFlight[tKey] = true;
    return apiPost('/api/settings', body).then(function (res) {
      if (res && res.status === 401) handleAuthLost();
      return !!(res && res.ok);
    }).catch(function () { return false; }).then(function (ok) {
      postInFlight[tKey] = false;
      var queued = postLatest[tKey];
      if (queued) {
        delete postLatest[tKey];
        sendSettings(queued, tKey);
      }
      return ok;
    });
  }

  function schedulePost(tag, patch, delay) {
    postQueue[tag] = Object.assign(postQueue[tag] || {}, patch);
    if (postTimers[tag]) clearTimeout(postTimers[tag]);
    postTimers[tag] = setTimeout(function () { flushPost(tag); }, delay);
  }

  function flushPost(tag) {
    if (postTimers[tag]) { clearTimeout(postTimers[tag]); postTimers[tag] = null; }
    var patch = postQueue[tag];
    if (!patch) return;
    delete postQueue[tag];
    sendSettings(patch, tag);
  }

  function cancelPost(tag) {
    if (postTimers[tag]) { clearTimeout(postTimers[tag]); postTimers[tag] = null; }
    delete postQueue[tag];
    delete postLatest[tag];
  }

  function afterLocalConfigChange(keys) {
    keys = keys || [];
    if (keys.indexOf('volume') >= 0 || keys.indexOf('muted') >= 0) applyGain();
    renderFromState();
  }

  function setSetting(key, value) {
    if (!isValidSetting(key, value)) return;
    if (key === 'custom_accent' || key === 'custom_route_color') {
      value = value ? String(value).toUpperCase() : null;
    }
    if (key === 'audio_target' && value === 'phone' && !state.authUnlocked) {
      state.pcBypassUnlock = false;
    }
    applyPending(key, value);
    afterLocalConfigChange([key]);
    sendSettings((function () { var p = {}; p[key] = value; return p; })(), key);
  }

  /* ======================================================================
   * 8. realtime: pairing, SSE, heartbeat, reconnect, displaced
   * ====================================================================== */

  function readTokenFromUrl() {
    try {
      var p = new URLSearchParams(window.location.search);
      var tk = p.get('t');
      return tk ? tk.trim() : null;
    } catch (e) {
      var m = /[?&]t=([^&#]+)/.exec(window.location.search);
      return m ? decodeURIComponent(m[1].replace(/\+/g, ' ')).trim() : null;
    }
  }

  function tokenStorageKey() {
    return 'apbu_token:' + (window.location.origin || '');
  }

  function saveCachedToken(tk) {
    if (!tk) return;
    try { window.localStorage.setItem(tokenStorageKey(), tk); } catch (e) {}
  }

  function loadCachedToken() {
    try {
      var tk = window.localStorage.getItem(tokenStorageKey());
      return tk ? tk.trim() : null;
    } catch (e) {
      return null;
    }
  }

  function clearCachedToken() {
    try { window.localStorage.removeItem(tokenStorageKey()); } catch (e) {}
  }

  var clientIdMem = null;
  function loadClientId() {
    var KEY = 'apbu_mobile_client_id';
    if (clientIdMem) return clientIdMem;
    try {
      var existing = window.localStorage.getItem(KEY);
      if (existing) return existing;
    } catch (e) {}
    var id = clientIdMem || randomId();
    try { window.localStorage.setItem(KEY, id); } catch (e) { clientIdMem = id; }
    return id;
  }

  function randomId() {
    try {
      if (window.crypto && window.crypto.getRandomValues) {
        var arr = new Uint8Array(16);
        window.crypto.getRandomValues(arr);
        var hex = '';
        for (var i = 0; i < arr.length; i++) hex += (arr[i] < 16 ? '0' : '') + arr[i].toString(16);
        return 'm-' + hex;
      }
    } catch (e) {}
    return 'm-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2, 12) + Math.random().toString(36).slice(2, 8);
  }

  function normalizeConfig(raw, fallbackLang) {
    var c = defaultConfig();
    c.language = (fallbackLang === 'en_us' || fallbackLang === 'zh_cn') ? fallbackLang : state.language;
    if (!raw || typeof raw !== 'object') return c;
    if (raw.voice_pack === 'pro_nav' || raw.voice_pack === 'meme_copilot' || raw.voice_pack === 'pro_nav_en') c.voice_pack = raw.voice_pack;
    if (raw.tier === 'minimal' || raw.tier === 'standard' || raw.tier === 'detailed') c.tier = raw.tier;
    if (isFiniteNum(raw.volume)) c.volume = clamp(raw.volume, 0, 1);
    if (typeof raw.muted === 'boolean') c.muted = raw.muted;
    if (raw.audio_target === 'phone' || raw.audio_target === 'pc') c.audio_target = raw.audio_target;
    if (typeof raw.lite_hud_enabled === 'boolean') c.lite_hud_enabled = raw.lite_hud_enabled;
    if (typeof raw.theme_id === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(raw.theme_id)) c.theme_id = raw.theme_id;
    c.custom_accent = validHex6(raw.custom_accent) ? raw.custom_accent : null;
    c.custom_route_color = validHex6(raw.custom_route_color) ? raw.custom_route_color : null;
    if (AIRCRAFT_ICONS.indexOf(raw.aircraft_icon) >= 0) c.aircraft_icon = raw.aircraft_icon;
    if (raw.language === 'zh_cn' || raw.language === 'en_us') c.language = raw.language;
    return c;
  }

  function applyGateContent() {
    var kind = state.gate.kind || 'loading';
    var g = byId('gate');
    if (!g) return;
    g.classList.toggle('error', kind !== 'loading');
    byId('gateTitle').textContent = t('gate.' + kind + 'Title');
    byId('gateBody').textContent = state.gate.detail || t('gate.' + kind + 'Body');
    var retry = byId('gateRetry');
    retry.textContent = t('gate.retry');
    retry.classList.toggle('hidden', kind !== 'network' && kind !== 'session');
  }

  function showGate(kind, detail) {
    state.gate.visible = true;
    state.gate.kind = kind;
    state.gate.detail = detail || null;
    applyGateContent();
    syncLayers();
    updateBanner();
  }

  function hideGate() {
    state.gate.visible = false;
    state.gate.kind = null;
    state.gate.detail = null;
    syncLayers();
    updateBanner();
  }

  function clearGateRetry() {
    if (gateRetryTimer) { clearTimeout(gateRetryTimer); gateRetryTimer = null; }
    gateRetryCount = 0;
  }

  function scheduleGateRetry() {
    if (gateRetryTimer) return;
    gateRetryCount++;
    var delay = Math.min(10000, 1500 * Math.pow(1.6, gateRetryCount - 1));
    gateRetryTimer = setTimeout(function () {
      gateRetryTimer = null;
      if (state.session || !state.token || state.displaced) return;
      pairNow({ auto: true });
    }, delay);
  }

  function retryPairManual() {
    clearGateRetry();
    if (!state.token) { showGate('missing'); return; }
    showGate('loading');
    pairNow({});
  }

  function pairNow(opts) {
    opts = opts || {};
    var isRepair = !!opts.repair;
    if (pairingInFlight) return Promise.resolve(false);
    if (!state.token) {
      showGate('missing');
      return Promise.resolve(false);
    }
    pairingInFlight = true;
    if (opts.showLoading) showGate('loading');
    var payload = { token: state.token, client_id: state.clientId };
    if (isRepair) payload.repair = true;
    return fetch('/api/pair', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
      cache: 'no-store'
    }).then(function (res) {
      if (res.status === 409) return { fail: 'displaced' };
      if (res.status === 401) return { fail: 'invalid' };
      if (!res.ok) return { fail: 'network' };
      return res.json().then(function (data) {
        if (!data || typeof data.session !== 'string' || !data.session) return { fail: 'network' };
        return { ok: true, data: data };
      });
    }).catch(function () {
      return { fail: 'network' };
    }).then(function (out) {
      pairingInFlight = false;
      if (out && out.ok) {
        onPaired(out.data, isRepair);
        return true;
      }
      if (out && out.fail === 'displaced') {
        handleDisplaced();
        return false;
      }
      handlePairFailure(out && out.fail === 'invalid' ? 'invalid' : 'network');
      return false;
    });
  }

  function handlePairFailure(kind) {
    if (kind === 'invalid') {
      clearCachedToken();
      state.token = null;
      cleanupRealtime();
      state.session = null;
      state.sseConnected = false;
      state.sseFailed = false;
      state.mobile = defaultMobile();
      state.authUnlocked = false;
      state.wasUnlocked = false;
      state.unlocking = false;
      stopAllAudio();
      audio.seen = [];
      audio.maxSeenSeq = 0;
      clearAllPending();
      state.caption = null;
      state.lastCaptionText = '';
      updateCaption();
      updateAudioResumeBanner();
      showGate('invalid');
      return;
    }
    if (!state.session) {
      showGate('network');
      scheduleGateRetry();
    }
  }

  function onPaired(data, isRepair) {
    clearGateRetry();
    if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
    reconnectAttempts = 0;

    state.session = String(data.session);
    state.protocolVersion = toNum(data.protocol_version);
    state.isReplay = !!data.is_replay;

    var lang = (data.language === 'en_us' || data.language === 'zh_cn') ? data.language : state.language;
    var rawCfg = data.config && typeof data.config === 'object' ? data.config : {};
    var cfgLang = (rawCfg.language === 'en_us' || rawCfg.language === 'zh_cn') ? rawCfg.language : lang;
    state.language = cfgLang;
    state.config = normalizeConfig(Object.assign({}, rawCfg, { language: cfgLang }), cfgLang);

    if (Array.isArray(data.themes) && data.themes.length) {
      state.themes = normalizeThemes(data.themes);
      state.themeSig = '';
    }

    state.displaced = false;
    state.sseConnected = false;
    state.sseFailed = false;
    state.vm = null;
    state.phase = null;
    state.nowPlaying = null;
    state.caption = null;
    state.lastCaptionText = '';
    state.lastNpKey = null;
    state.lastPillKey = null;
    state.captionExtra = 0;
    state.unlockError = null;
    state.unlocking = false;
    state.mobile = defaultMobile();
    state.mobile.audio_target = state.config.audio_target;
    state.mobile.effective_audio_target = state.config.audio_target;

    /* If we were already unlocked before a session repair, keep the context
       running and silently re-arm audio_unlocked on the server. */
    var keepUnlocked = !!(state.wasUnlocked && audio.ctx && audio.ctx.state === 'running');
    state.authUnlocked = keepUnlocked;
    state.pcBypassUnlock = false;
    stopAllAudio();
    if (!isRepair) {
      audio.seen = [];
      audio.maxSeenSeq = 0;
    }
    resetMapAnim();

    hideGate();
    applyLanguageIfNeeded(true);
    applyThemeIfNeeded(true);
    renderFromState();

    if (keepUnlocked) {
      sendAudioUnlock(true).then(function () {
        renderFromState();
        if (state.authUnlocked) scheduleAudio();
      });
    }

    openEvents();
    startHeartbeat();
  }

  function startHeartbeat() {
    stopHeartbeat();
    heartbeatTimer = setInterval(heartbeatTick, 1500);
    heartbeatTick();
  }

  function stopHeartbeat() {
    if (heartbeatTimer) { clearInterval(heartbeatTimer); heartbeatTimer = null; }
  }

  function heartbeatTick() {
    if (!state.session || state.displaced || state.gate.visible) return;
    apiPost('/api/heartbeat', {
      audio_unlocked: !!(state.authUnlocked && !audio.needsResumePrompt && audio.ctx && audio.ctx.state === 'running')
    }).then(function (res) {
      if (res && res.status === 401) handleAuthLost();
    }).catch(function () { /* transient network error; watchdog decides fallback */ });
  }

  function cleanupRealtime() {
    closeEvents();
    stopHeartbeat();
    if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
    clearGateRetry();
  }

  function closeEvents() {
    var es = state.es;
    state.es = null;
    if (es) {
      try { es.onopen = null; es.onerror = null; es.close(); } catch (e) {}
    }
  }

  function openEvents() {
    closeEvents();
    if (!state.session || state.displaced || state.gate.visible) return;
    var url = '/api/events?s=' + encodeURIComponent(state.session);
    if (audio.maxSeenSeq > 0) url += '&after=' + encodeURIComponent(String(audio.maxSeenSeq));
    var es;
    try {
      es = new EventSource(url);
    } catch (e) {
      state.sseFailed = true;
      updateBanner();
      scheduleReconnect();
      return;
    }
    state.es = es;
    es.onopen = function () {
      if (state.es !== es) return;
      state.sseConnected = true;
      state.sseFailed = false;
      reconnectAttempts = 0;
      updateBanner();
    };
    es.addEventListener('state', function (e) {
      if (state.es !== es) return;
      var d = safeJson(e.data);
      if (d) handleState(d);
    });
    es.addEventListener('audio', function (e) {
      if (state.es !== es) return;
      var d = safeJson(e.data);
      if (d) handleAudioEvent(d);
    });
    es.addEventListener('clear', function () {
      if (state.es !== es) return;
      stopAllAudio();
    });
    es.addEventListener('themes', function (e) {
      if (state.es !== es) return;
      var d = safeJson(e.data);
      if (d) handleThemesEvent(d);
    });
    es.addEventListener('displaced', function () {
      if (state.es !== es) return;
      handleDisplaced();
    });
    es.onerror = function () {
      if (state.es !== es) return;
      state.sseConnected = false;
      state.sseFailed = true;
      closeEvents();
      updateBanner();
      scheduleReconnect();
    };
  }

  function scheduleReconnect(delayOverride, forceRepair) {
    if (state.displaced || !state.token) return;
    if (state.gate.visible && !state.session) return;
    if (reconnectTimer) {
      if (delayOverride === undefined || delayOverride === null) return;
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    var attempt = ++reconnectAttempts;
    var base = (delayOverride !== undefined && delayOverride !== null)
      ? delayOverride
      : Math.min(15000, 800 * Math.pow(1.8, Math.max(0, attempt - 1)));
    var delay = Math.max(0, base) + ((delayOverride !== undefined && delayOverride !== null) ? 0 : Math.floor(Math.random() * 350));
    reconnectTimer = setTimeout(function () {
      reconnectTimer = null;
      if (state.displaced || !state.token) return;
      if (state.gate.visible && !state.session) return;
      var tryRepair = !!(forceRepair || attempt >= 2) && !!state.session;
      if (tryRepair) {
        pairNow({ repair: true }).then(function (ok) {
          if (ok || state.gate.visible || state.displaced) return;
          openEvents();
        });
      } else {
        openEvents();
      }
    }, delay);
  }

  function handleAuthLost() {
    if (state.displaced || state.gate.visible || !state.session) return;
    state.sseFailed = true;
    state.sseConnected = false;
    closeEvents();
    updateBanner();
    scheduleReconnect(0, true);
  }

  function handleDisplaced() {
    if (state.displaced) return;
    state.displaced = true;
    state.session = null;
    state.sseConnected = false;
    state.sseFailed = false;
    state.authUnlocked = false;
    state.wasUnlocked = false;
    cleanupRealtime();
    KeepAwakeManager.release();
    clearAllPending();
    stopAllAudio();
    audio.seen = [];
    audio.maxSeenSeq = 0;
    audio.needsResumePrompt = false;
    updateAudioResumeBanner();
    state.caption = null;
    updateCaption();
    if (state.settingsOpen) closeSettings();
    syncLayers();
    updateBanner();
  }

  function updateBanner() {
    var show = !state.gate.visible && !state.displaced && !!state.session && !state.sseConnected && !!state.sseFailed;
    var b = byId('statusBanner');
    if (!b) return;
    b.classList.toggle('hidden', !show);
    if (show) byId('statusBannerText').textContent = t('banner.reconnecting');
  }

  /* ======================================================================
   * 9. Web Audio unlock, wake lock, WAV queue + caption
   * ====================================================================== */

  var audio = {
    ctx: null,
    ctxBound: null,
    gain: null,
    current: null,
    pending: new Map(),
    seen: [],
    maxSeenSeq: 0,
    counter: 0,
    lastGain: null,
    needsResumePrompt: false,
    deferTimer: null
  };

  function updateAudioResumeBanner() {
    var b = byId('audioResumeBanner');
    if (!b) return;
    var show = !!audio.needsResumePrompt && state.authUnlocked && !state.gate.visible && !state.displaced && !!state.session;
    b.classList.toggle('hidden', !show);
  }

  function ensureAudioContext() {
    if (audio.ctx && audio.ctx.state === 'closed') {
      audio.ctx = null;
      audio.ctxBound = null;
      audio.gain = null;
      audio.lastGain = null;
    }
    if (audio.ctx) return audio.ctx;
    var AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return null;
    try {
      var ctx = new AC();
      audio.ctx = ctx;
      audio.gain = ctx.createGain();
      var gVal = targetGainValue();
      audio.gain.gain.value = gVal;
      audio.lastGain = gVal;
      audio.gain.connect(ctx.destination);
      if (audio.ctxBound !== ctx && typeof ctx.addEventListener === 'function') {
        audio.ctxBound = ctx;
        ctx.addEventListener('statechange', function () {
          if (audio.ctx !== ctx) return;
          if (ctx.state === 'running') {
            audio.needsResumePrompt = false;
            updateAudioResumeBanner();
            if (state.authUnlocked) {
              heartbeatTick();
              scheduleAudio();
            }
          } else if (state.authUnlocked && !state.displaced) {
            if (!document.hidden && ctx.state !== 'closed' && typeof ctx.resume === 'function') {
              try {
                var rp = ctx.resume();
                if (rp && typeof rp.then === 'function') {
                  rp.then(function () {
                    if (audio.ctx === ctx && ctx.state === 'running') {
                      audio.needsResumePrompt = false;
                      updateAudioResumeBanner();
                      scheduleAudio();
                    } else {
                      audio.needsResumePrompt = true;
                      updateAudioResumeBanner();
                    }
                  }).catch(function () {
                    audio.needsResumePrompt = true;
                    updateAudioResumeBanner();
                  });
                  return;
                }
              } catch (e) {}
            }
            audio.needsResumePrompt = true;
            updateAudioResumeBanner();
          }
        });
      }
    } catch (e) {
      audio.ctx = null;
      audio.ctxBound = null;
      audio.gain = null;
    }
    return audio.ctx;
  }

  function targetGainValue() {
    var cfg = effectiveConfig();
    var v = Number(cfg.volume);
    if (!isFinite(v)) v = 0.85;
    v = clamp(v, 0, 1);
    return cfg.muted ? 0 : Math.pow(v, 1.8);
  }

  function applyGain() {
    if (!audio.gain || !audio.ctx) return;
    var target = targetGainValue();
    if (audio.lastGain !== null && Math.abs(audio.lastGain - target) < 0.0005) return;
    audio.lastGain = target;
    try {
      if (audio.ctx.currentTime > 0 && typeof audio.gain.gain.setTargetAtTime === 'function') {
        audio.gain.gain.setTargetAtTime(target, audio.ctx.currentTime, 0.015);
      } else {
        audio.gain.gain.value = target;
      }
    } catch (e) {
      try { audio.gain.gain.value = target; } catch (e2) {}
    }
  }

  function playUnlockBlip() {
    if (!audio.ctx) return;
    /* Silent 1-sample buffer played inside the user gesture; unlocks iOS Safari. */
    var buf = audio.ctx.createBuffer(1, 1, 22050);
    var src = audio.ctx.createBufferSource();
    src.buffer = buf;
    src.connect(audio.gain || audio.ctx.destination);
    src.start(0);
  }

  /* ======================================================================
   * 9b. LAN HTTP Keep-Awake Manager (NoSleep silent looping MP4 + Wake Lock)
   * ====================================================================== */

  var KeepAwakeManager = (function () {
    var video = null;
    var sentinel = null;
    var lastRetryAt = 0;
    var lastLowPowerToastAt = 0;
    var gestureBound = false;
    var pausedByDisplaced = false;
    var initialized = false;

    function getVideo() {
      if (!video) video = byId('keepAwakeVideo');
      return video;
    }

    function isVideoPlaying() {
      var v = getVideo();
      return !!(v && !v.paused && !v.ended);
    }

    function isActive() {
      return isVideoPlaying() || !!sentinel;
    }

    function updateBadge() {
      var btn = byId('keepAwakeBtn');
      var txt = byId('keepAwakeText');
      if (!btn) return;
      var active = isActive();
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-pressed', active ? 'true' : 'false');
      if (txt) txt.textContent = active ? t('topbar.keepAwakeOn') : t('topbar.keepAwakeOff');
    }

    function notifyLowPowerBlocked() {
      var now = Date.now();
      if (now - lastLowPowerToastAt < 12000) return;
      lastLowPowerToastAt = now;
      toast(t('keepAwake.lowPower'));
    }

    function requestScreenWakeLock() {
      if (pausedByDisplaced || sentinel) return Promise.resolve(!!sentinel);
      try {
        if (!('wakeLock' in navigator) || !navigator.wakeLock || typeof navigator.wakeLock.request !== 'function') {
          return Promise.resolve(false);
        }
        return navigator.wakeLock.request('screen').then(function (s) {
          if (pausedByDisplaced) {
            try { s.release().catch(function () {}); } catch (e) {}
            return false;
          }
          sentinel = s;
          state.wakeLock = s;
          try {
            s.addEventListener('release', function () {
              if (sentinel === s) {
                sentinel = null;
                state.wakeLock = null;
                updateBadge();
              }
            });
          } catch (e) {}
          updateBadge();
          return true;
        }).catch(function () {
          updateBadge();
          return false;
        });
      } catch (e) {
        updateBadge();
        return Promise.resolve(false);
      }
    }

    function tryPlayVideo(force) {
      if (pausedByDisplaced) return Promise.resolve(false);
      var v = getVideo();
      if (!v || typeof v.play !== 'function') return Promise.resolve(false);
      if (!v.paused && !v.ended) {
        updateBadge();
        return Promise.resolve(true);
      }
      var now = Date.now();
      if (!force && now - lastRetryAt < 900) return Promise.resolve(false);
      lastRetryAt = now;
      v.muted = true;
      v.loop = true;
      v.playsInline = true;
      try {
        var p = v.play();
        if (p && typeof p.then === 'function') {
          return p.then(function () {
            updateBadge();
            return true;
          }).catch(function (err) {
            updateBadge();
            if (err && (err.name === 'NotAllowedError' || err.name === 'AbortError')) {
              notifyLowPowerBlocked();
              rearmGestureRetry();
            }
            return false;
          });
        }
      } catch (err) {
        updateBadge();
        if (err && (err.name === 'NotAllowedError' || err.name === 'AbortError')) {
          notifyLowPowerBlocked();
          rearmGestureRetry();
        }
        return Promise.resolve(false);
      }
      updateBadge();
      return Promise.resolve(isVideoPlaying());
    }

    function activate(opts) {
      if (state.displaced) return Promise.resolve(false);
      pausedByDisplaced = false;
      var force = !!(opts && opts.force);
      /* Synchronously invoke video.play() and wakeLock.request() inside gesture */
      var vp = tryPlayVideo(force);
      var wp = requestScreenWakeLock();
      updateBadge();
      return Promise.all([vp, wp]).then(function () {
        updateBadge();
        return isActive();
      });
    }

    function release() {
      pausedByDisplaced = true;
      if (sentinel) {
        var s = sentinel;
        sentinel = null;
        state.wakeLock = null;
        try {
          var rp = s.release();
          if (rp && typeof rp.catch === 'function') rp.catch(function () {});
        } catch (e) {}
      }
      var v = getVideo();
      if (v && typeof v.pause === 'function') {
        try { v.pause(); } catch (e) {}
      }
      updateBadge();
    }

    function onGestureRetry() {
      gestureBound = false;
      document.removeEventListener('pointerdown', onGestureRetry, true);
      document.removeEventListener('touchstart', onGestureRetry, true);
      if (pausedByDisplaced || state.displaced) return;
      if (!isActive()) {
        activate({ force: false }).then(function (ok) {
          if (!ok && !pausedByDisplaced && !state.displaced) rearmGestureRetry();
        });
      }
    }

    function rearmGestureRetry() {
      if (gestureBound || pausedByDisplaced || state.displaced) return;
      gestureBound = true;
      document.addEventListener('pointerdown', onGestureRetry, { passive: true, capture: true });
      document.addEventListener('touchstart', onGestureRetry, { passive: true, capture: true });
    }

    function bindVideoEvents() {
      var v = getVideo();
      if (!v || initialized) return;
      initialized = true;
      v.addEventListener('play', updateBadge);
      v.addEventListener('playing', updateBadge);
      v.addEventListener('ended', function () {
        updateBadge();
        if (!document.hidden && !pausedByDisplaced) tryPlayVideo(false);
      });
      v.addEventListener('pause', function () {
        updateBadge();
        if (!document.hidden && !pausedByDisplaced) {
          setTimeout(function () {
            if (!document.hidden && !pausedByDisplaced && !isVideoPlaying()) tryPlayVideo(false);
          }, 260);
        }
      });
      v.addEventListener('error', updateBadge);
      document.addEventListener('visibilitychange', function () {
        if (!document.hidden && !pausedByDisplaced && !state.displaced) {
          if (!isVideoPlaying()) {
            tryPlayVideo(false).then(function (ok) {
              if (!ok) rearmGestureRetry();
            });
          }
          if (!sentinel && (state.wasUnlocked || state.pcBypassUnlock)) requestScreenWakeLock();
        }
        updateBadge();
      });
      window.addEventListener('pageshow', function () {
        if (!document.hidden && !pausedByDisplaced && !state.displaced) {
          if (!isVideoPlaying()) {
            tryPlayVideo(false).then(function (ok) {
              if (!ok) rearmGestureRetry();
            });
          }
          if (!sentinel && (state.wasUnlocked || state.pcBypassUnlock)) requestScreenWakeLock();
        }
        updateBadge();
      });
    }

    function init() {
      bindVideoEvents();
      rearmGestureRetry();
      updateBadge();
    }

    return {
      init: init,
      activate: activate,
      release: release,
      isActive: isActive,
      updateBadge: updateBadge
    };
  })();

  function requestWakeLock() {
    return KeepAwakeManager.activate({ force: false });
  }

  function unlockAudio() {
    if (state.unlocking || state.authUnlocked) return;
    state.unlocking = true;
    state.unlockError = null;
    updateUnlockOverlay();

    /* Resume + silent blip + keep-awake must happen synchronously inside gesture. */
    var ctx = ensureAudioContext();
    var lockP = KeepAwakeManager.activate({ force: true });
    if (!ctx) {
      state.unlocking = false;
      state.unlockError = t('unlock.unsupported');
      renderFromState();
      return;
    }

    var resumeP = Promise.resolve();
    if (ctx.state !== 'running' && typeof ctx.resume === 'function') {
      try { resumeP = ctx.resume() || Promise.resolve(); } catch (e) { resumeP = Promise.resolve(); }
    }
    try { playUnlockBlip(); } catch (e) {}
    Promise.all([
      Promise.resolve(resumeP).catch(function () {}),
      Promise.resolve(lockP).catch(function () {})
    ]).then(function () {
      if (audio.ctx && audio.ctx.state === 'running') {
        audio.needsResumePrompt = false;
        updateAudioResumeBanner();
      }
      if (state.authUnlocked) {
        heartbeatTick();
        scheduleAudio();
      }
    }).catch(function () {});

    apiPost('/api/audio_unlock', {}).then(function (res) {
      if (res && res.ok) {
        state.authUnlocked = true;
        state.wasUnlocked = true;
        state.unlocking = false;
        state.unlockError = null;
        renderFromState();
        scheduleAudio();
        return;
      }
      if (res && res.status === 401) {
        state.unlocking = false;
        handleAuthLost();
        return;
      }
      throw new Error('unlock http ' + (res ? res.status : 0));
    }).catch(function () {
      state.unlocking = false;
      state.unlockError = t('unlock.failed');
      renderFromState();
    });
  }

  function sendAudioUnlock(silent) {
    return apiPost('/api/audio_unlock', {}).then(function (res) {
      if (res && res.ok) {
        state.authUnlocked = true;
        state.wasUnlocked = true;
        state.unlockError = null;
        return true;
      }
      if (res && res.status === 401) { handleAuthLost(); return false; }
      throw new Error('unlock http ' + (res ? res.status : 0));
    }).catch(function () {
      state.authUnlocked = false;
      state.wasUnlocked = false;
      if (!silent) state.unlockError = t('unlock.failed');
      return false;
    });
  }

  function decodeAudio(ctx, buf) {
    return new Promise(function (resolve, reject) {
      var settled = false;
      function ok(b) { if (!settled) { settled = true; resolve(b); } }
      function fail(e) { if (!settled) { settled = true; reject(e || new Error('decode failed')); } }
      try {
        var p = ctx.decodeAudioData(buf, ok, fail);
        if (p && typeof p.then === 'function') p.then(ok, fail);
      } catch (e) {
        fail(e);
      }
    });
  }

  function stopCurrentAudio() {
    var cur = audio.current;
    if (!cur) return;
    audio.current = null;
    try { cur.source.onended = null; } catch (e) {}
    try { cur.source.stop(0); } catch (e) {}
    try { cur.source.disconnect(); } catch (e) {}
  }

  function stopAllAudio() {
    if (audio.deferTimer) { clearTimeout(audio.deferTimer); audio.deferTimer = null; }
    stopCurrentAudio();
    audio.pending.clear();
  }

  function resumeAudio() {
    if (!audio.ctx) {
      if (!state.authUnlocked) return;
      ensureAudioContext();
      if (!audio.ctx) return;
    }
    if (audio.ctx.state === 'closed') {
      ensureAudioContext();
      if (!audio.ctx) return;
    }
    if (audio.ctx.state !== 'running') {
      try {
        var rp = audio.ctx.resume();
        if (rp && typeof rp.then === 'function') {
          rp.then(function () {
            if (audio.ctx && audio.ctx.state === 'running') {
              audio.needsResumePrompt = false;
              updateAudioResumeBanner();
              heartbeatTick();
              scheduleAudio();
            } else {
              audio.needsResumePrompt = true;
              updateAudioResumeBanner();
            }
          }).catch(function () {
            audio.needsResumePrompt = true;
            updateAudioResumeBanner();
          });
        }
      } catch (e) {
        audio.needsResumePrompt = true;
        updateAudioResumeBanner();
      }
    } else {
      audio.needsResumePrompt = false;
      updateAudioResumeBanner();
      scheduleAudio();
    }
  }

  function fetchAndDecode(item) {
    fetch(item.url, { cache: 'no-store' }).then(function (res) {
      if (!res.ok) throw new Error('audio http ' + res.status);
      return res.arrayBuffer();
    }).then(function (buf) {
      var ctx = audio.ctx || ensureAudioContext();
      if (!ctx) throw new Error('no audio context');
      return decodeAudio(ctx, buf);
    }).then(function (buffer) {
      if (audio.pending.get(item.key) !== item) return;
      item.buffer = buffer;
      item.status = 'ready';
      scheduleAudio();
    }).catch(function () {
      if (audio.pending.get(item.key) === item) {
        audio.pending.delete(item.key);
        scheduleAudio();
      }
    });
  }

  function scheduleAudio() {
    if (!state.authUnlocked) return;
    if (!audio.ctx || audio.ctx.state === 'closed') ensureAudioContext();
    if (!audio.ctx || !audio.gain) return;
    if (audio.current) return;
    if (audio.ctx.state !== 'running') {
      try {
        var rp = audio.ctx.resume();
        if (rp && typeof rp.then === 'function') {
          rp.then(function () {
            if (audio.ctx && audio.ctx.state === 'running') {
              audio.needsResumePrompt = false;
              updateAudioResumeBanner();
              heartbeatTick();
              scheduleAudio();
            } else {
              audio.needsResumePrompt = true;
              updateAudioResumeBanner();
            }
          }).catch(function () {
            audio.needsResumePrompt = true;
            updateAudioResumeBanner();
          });
        }
      } catch (e) {
        audio.needsResumePrompt = true;
        updateAudioResumeBanner();
      }
      return;
    }
    var best = null;
    audio.pending.forEach(function (it) {
      if (it.status !== 'ready') return;
      if (!best || it.rank < best.rank ||
        (it.rank === best.rank && (it.arrivedAt < best.arrivedAt ||
          (it.arrivedAt === best.arrivedAt && it.order < best.order)))) {
        best = it;
      }
    });
    if (!best) return;

    /* Avoid priority inversion: defer lower-priority ready clip while a higher-priority
       clip is still fetching/decoding (capped at 1.5s so a stalled fetch cannot deadlock). */
    var now = performance.now();
    var minWaitLeft = Infinity;
    audio.pending.forEach(function (it) {
      if (it.status === 'loading' && it.rank < best.rank) {
        var left = 1500 - (now - it.arrivedAt);
        if (left > 0 && left < minWaitLeft) minWaitLeft = left;
      }
    });
    if (minWaitLeft !== Infinity) {
      if (audio.deferTimer) clearTimeout(audio.deferTimer);
      audio.deferTimer = setTimeout(function () {
        audio.deferTimer = null;
        scheduleAudio();
      }, Math.ceil(minWaitLeft) + 20);
      return;
    }
    if (audio.deferTimer) { clearTimeout(audio.deferTimer); audio.deferTimer = null; }

    audio.pending.delete(best.key);
    startAudioItem(best);
  }

  function startAudioItem(item) {
    var ctx = audio.ctx;
    var src;
    try {
      src = ctx.createBufferSource();
      src.buffer = item.buffer;
      src.connect(audio.gain);
    } catch (e) {
      scheduleAudio();
      return;
    }
    var cur = { source: src, item: item, seq: item.seq, priority: item.priority, rank: item.rank };
    audio.current = cur;
    src.onended = function () {
      if (audio.current === cur) {
        audio.current = null;
        scheduleAudio();
      }
    };
    try {
      src.start(0);
    } catch (e) {
      if (audio.current === cur) audio.current = null;
      scheduleAudio();
    }
  }

  function handleAudioEvent(evt) {
    if (!evt || typeof evt !== 'object') return;
    var priority = normalizePriority(evt.priority);
    var dur = Math.max(500, toNum(evt.duration_ms) || 1800);
    if (evt.caption) setCaption(evt.caption, priority, performance.now() + dur);
    if ((!state.authUnlocked && !state.unlocking) || !audio.ctx) return;
    if (typeof evt.url !== 'string' || !evt.url) return;
    var seq = evt.seq;
    if (seq !== undefined && seq !== null) {
      if (isFiniteNum(seq) && seq > audio.maxSeenSeq) audio.maxSeenSeq = seq;
      if (audio.seen.indexOf(seq) >= 0) return;
      if (audio.current && audio.current.seq === seq) return;
    }
    var key = (seq !== undefined && seq !== null) ? 's' + seq : 'o' + (++audio.counter);
    if (audio.pending.has(key)) return;
    if (seq !== undefined && seq !== null) {
      audio.seen.push(seq);
      if (audio.seen.length > 96) audio.seen.shift();
    }
    var item = {
      key: key,
      seq: (seq !== undefined && seq !== null) ? seq : null,
      priority: priority,
      rank: PRIORITY_RANK[priority],
      caption: evt.caption || '',
      durationMs: dur,
      interrupt: !!evt.interrupt,
      url: evt.url,
      status: 'loading',
      buffer: null,
      arrivedAt: performance.now(),
      order: ++audio.counter
    };

    if (item.interrupt && (!audio.current || item.rank <= audio.current.rank)) {
      stopCurrentAudio();
      var drop = [];
      audio.pending.forEach(function (p, k) {
        if (p.rank >= item.rank) drop.push(k);
      });
      drop.forEach(function (k) { audio.pending.delete(k); });
    }

    if (audio.pending.size >= 8) {
      var worstKey = null, worstRank = -1, worstOrder = -1;
      audio.pending.forEach(function (p, k) {
        if (p.rank > worstRank || (p.rank === worstRank && p.order > worstOrder)) {
          worstRank = p.rank; worstOrder = p.order; worstKey = k;
        }
      });
      if (worstKey !== null && item.rank < worstRank) audio.pending.delete(worstKey);
      else if (item.rank >= worstRank) return;
    }

    audio.pending.set(key, item);
    fetchAndDecode(item);
    scheduleAudio();
  }

  function setCaption(text, priority, until) {
    if (!text) return;
    state.caption = {
      text: String(text),
      priority: normalizePriority(priority),
      until: until
    };
    state.lastCaptionText = state.caption.text;
    if (captionTimer) clearTimeout(captionTimer);
    var delay = Math.max(60, until - performance.now()) + 40;
    captionTimer = setTimeout(function () {
      captionTimer = null;
      updateCaption();
    }, delay);
    updateCaption();
  }

  function updateCaption() {
    var now = performance.now();
    var active = !!(state.caption && state.caption.text && state.caption.until > now);
    var text = active ? state.caption.text : (state.lastCaptionText || '');
    var priority = active ? state.caption.priority : '';
    var extra = (active && state.captionExtra > 0) ? '+' + state.captionExtra : '';
    $all('.caption-pill').forEach(function (pill) {
      var tEl = pill.querySelector('[data-cap-text]');
      var eEl = pill.querySelector('[data-cap-extra]');
      if (tEl) tEl.textContent = text || t('caption.standby');
      if (eEl) eEl.textContent = extra;
      pill.classList.toggle('idle', !active || !text);
      if (active && priority) pill.setAttribute('data-priority', priority);
      else pill.removeAttribute('data-priority');
    });
  }

  /* ======================================================================
   * 10. SSE state / themes events
   * ====================================================================== */

  function handleState(data) {
    if (!data || typeof data !== 'object') return;
    if (data.vm && typeof data.vm === 'object') state.vm = data.vm;
    else if (data.vm === null) state.vm = null;

    if (data.config && typeof data.config === 'object') {
      var lang = (data.config.language === 'en_us' || data.config.language === 'zh_cn')
        ? data.config.language : state.language;
      state.config = normalizeConfig(data.config, lang);
      state.language = state.config.language;
      /* Immediately clear optimistic pending overrides once echoed by server. */
      Object.keys(pending).forEach(function (k) {
        if (!(k in state.config)) return;
        var sv = state.config[k];
        var pv = pending[k].value;
        var match = (k === 'volume' && isFiniteNum(sv) && isFiniteNum(pv))
          ? Math.abs(sv - pv) < 0.005
          : sv === pv;
        if (match) clearPending(k);
      });
    }

    if (data.mobile && typeof data.mobile === 'object') {
      var m = data.mobile;
      state.mobile = {
        connection: (m.connection === 'connected' || m.connection === 'fallback') ? m.connection : 'waiting',
        audio_target: m.audio_target === 'pc' ? 'pc' : 'phone',
        effective_audio_target: m.effective_audio_target === 'pc' ? 'pc' : 'phone',
        audio_unlocked: !!m.audio_unlocked
      };
      if (m.audio_unlocked === true && audio.ctx) {
        state.authUnlocked = true;
        state.wasUnlocked = true;
      }
    }

    state.nowPlaying = (data.now_playing && typeof data.now_playing === 'object') ? data.now_playing : null;

    var now = performance.now();
    var np = state.nowPlaying;
    if (np && np.caption) {
      var npKey = 'np:' + (np.seq !== undefined ? np.seq : '') + ':' + (np.clip_id || '');
      if (npKey !== state.lastNpKey) {
        state.lastNpKey = npKey;
        var dur = Math.max(500, toNum(np.duration_ms) || 1800);
        setCaption(np.caption, np.priority, now + dur);
      }
    } else if (!np) {
      state.lastNpKey = null;
    }

    var vm = state.vm;
    var pill = vm && vm.caption_pill && typeof vm.caption_pill === 'object' ? vm.caption_pill : null;
    state.captionExtra = 0;
    if (pill) {
      var remaining = (toNum(pill.expires_at_ms) || 0) - (toNum(vm.updated_at_ms) || 0);
      if (remaining > 0) state.captionExtra = Math.max(0, Math.floor(toNum(pill.extra_active_count) || 0));
      var pillKey = 'pill:' + (pill.clip_id || '') + ':' + (pill.shown_at_ms !== undefined ? pill.shown_at_ms : '');
      if (pillKey !== state.lastPillKey && remaining > 0) {
        state.lastPillKey = pillKey;
        var curActive = !!(state.caption && state.caption.until > now);
        if (!np && !curActive && pill.text) {
          setCaption(pill.text, pill.priority, now + remaining);
        }
      }
    } else {
      state.lastPillKey = null;
    }

    renderFromState();
  }

  function handleThemesEvent(list) {
    if (!Array.isArray(list)) return;
    var themes = normalizeThemes(list);
    if (themes.length) {
      state.themes = themes;
      state.themeSig = '';
      renderFromState();
    }
  }

  /* ======================================================================
   * 11. Rendering: layers, language, standby, flight HUD
   * ====================================================================== */

  function syncLayers() {
    var gate = byId('gate');
    var shell = byId('shell');
    if (gate) gate.classList.toggle('hidden', !state.gate.visible);
    var shellVisible = !state.gate.visible && !!state.session && !state.displaced;
    if (shell) shell.classList.toggle('hidden', !shellVisible);
    var showUnlock = shellVisible && !state.authUnlocked && !state.pcBypassUnlock;
    var unlock = byId('unlockOverlay');
    if (unlock) unlock.classList.toggle('hidden', !showUnlock);
    var disp = byId('displacedOverlay');
    if (disp) disp.classList.toggle('hidden', !state.displaced);
    if (showUnlock) updateUnlockOverlay();
    updateAudioResumeBanner();
    if (!shellVisible || state.view !== 'flight') stopMapLoop();
  }

  function updateUnlockOverlay() {
    var btn = byId('unlockBtn');
    var label = byId('unlockBtnLabel');
    var err = byId('unlockError');
    if (!btn || !label || !err) return;
    btn.disabled = !!state.unlocking;
    label.textContent = state.unlocking ? t('unlock.unlocking') : t('unlock.button');
    if (state.unlockError) {
      err.textContent = state.unlockError;
      err.classList.remove('hidden');
    } else {
      err.textContent = '';
      err.classList.add('hidden');
    }
  }

  function applyLanguageIfNeeded(force) {
    if (!force && state.langApplied === state.language) return;
    state.langApplied = state.language;
    var isEn = state.language === 'en_us';
    document.documentElement.lang = isEn ? 'en' : 'zh-CN';
    document.title = t('docTitle');
    $all('[data-i18n]').forEach(function (n) {
      n.textContent = t(n.getAttribute('data-i18n'));
    });
    $all('[data-i18n-aria]').forEach(function (n) {
      n.setAttribute('aria-label', t(n.getAttribute('data-i18n-aria')));
    });
    if (state.gate.visible) applyGateContent();
    KeepAwakeManager.updateBadge();
    syncMapControls();
    updateUnlockOverlay();
    updateCaption();
  }

  function computeView() {
    var vm = state.vm;
    var phase = vm && typeof vm.phase === 'string' ? vm.phase : null;
    var prevInFlight = state.inFlight;
    state.phase = phase;
    state.inFlight = phase === 'Takeoff' || phase === 'Cruise' || phase === 'Approach' || phase === 'Landed';
    state.view = state.inFlight ? 'flight' : 'standby';

    var map = vm && vm.map && typeof vm.map === 'object' ? vm.map : null;
    var destX = map ? toNum(map.dest_x) : null;
    var nav = vm && vm.nav && typeof vm.nav === 'object' ? vm.nav : null;
    var remKm = nav ? toNum(nav.rem_km) : null;
    var tel = vm && vm.telemetry && typeof vm.telemetry === 'object' ? vm.telemetry : null;
    var altM = tel ? toNum(tel.alt_m) : null;

    /* Detect new flight / route reset to clear manual map-view override */
    if (!state.inFlight || phase === 'Lobby' || phase === 'Boarding' || phase === 'Results' || phase === 'GameOver') {
      if (prevInFlight || mapAnim.userOverride) {
        mapAnim.userOverride = false;
        mapAnim.mode = 'track';
        mapAnim.trackScaleInit = false;
        mapAnim.lastDestX = null;
      }
      return;
    }

    if (destX !== null && mapAnim.lastDestX !== null && Math.abs(destX - mapAnim.lastDestX) > 250) {
      mapAnim.userOverride = false;
      mapAnim.mode = 'track';
      mapAnim.trackScaleInit = false;
    }
    if (destX !== null) mapAnim.lastDestX = destX;

    /* Smart auto-switch to 3D Synthetic Vision Approach when approaching runway */
    var isAirborne = phase === 'Cruise' || phase === 'Approach' || (phase === 'Takeoff' && altM !== null && altM > 100);
    var shouldAutoSvs = (phase === 'Approach') || (isAirborne && remKm !== null && remKm <= 4.5);
    if (shouldAutoSvs && !mapAnim.userOverride && mapAnim.mode !== 'svs') {
      mapAnim.mode = 'svs';
      syncMapControls();
    }
  }

  function updateViewVisibility() {
    var flight = state.view === 'flight';
    var sv = byId('standbyView');
    var fv = byId('flightView');
    if (sv) sv.classList.toggle('hidden', flight);
    if (fv) fv.classList.toggle('hidden', !flight);
    var canRun = flight && !!state.session && !state.gate.visible && !state.displaced;
    if (canRun) startMapLoop();
    else stopMapLoop();
  }

  function updateTopbar() {
    var conn = state.mobile.connection;
    var chip = byId('connChip');
    var key = conn === 'connected' ? 'conn.connected' : (conn === 'fallback' ? 'conn.fallback' : 'conn.waiting');
    if (chip) {
      chip.className = 'conn-chip conn-' + (conn === 'connected' ? 'connected' : (conn === 'fallback' ? 'fallback' : 'waiting'));
      byId('connChipText').textContent = t(key);
    }

    var cfg = effectiveConfig();
    var targetBtn = byId('topTargetBtn');
    var targetIco = byId('topTargetIcon');
    var targetTxt = byId('topTargetText');
    if (targetBtn && targetIco && targetTxt) {
      var isFallback = conn === 'fallback';
      var isPc = cfg.audio_target === 'pc';
      var modeKey = isFallback ? 'fallback' : (isPc ? 'pc' : 'phone');
      targetBtn.className = 'target-capsule' + (isFallback ? ' is-fallback' : (isPc ? ' is-pc' : ''));
      targetTxt.textContent = isFallback ? t('target.fallbackShort') : (isPc ? t('target.pc') : t('target.phone'));
      if (targetIco.getAttribute('data-mode') !== modeKey) {
        targetIco.setAttribute('data-mode', modeKey);
        targetIco.innerHTML = isFallback ? UI_SVG.fallback : (isPc ? UI_SVG.pc : UI_SVG.phone);
      }
    }

    var muteBtn = byId('topMuteBtn');
    var muteIco = byId('topMuteIcon');
    if (muteBtn && muteIco) {
      var muted = !!cfg.muted;
      muteBtn.classList.toggle('is-muted', muted);
      muteBtn.setAttribute('aria-pressed', muted ? 'true' : 'false');
      muteBtn.setAttribute('aria-label', muted ? t('settings.unmute') : t('settings.mute'));
      var mKey = muted ? 'off' : 'on';
      if (muteIco.getAttribute('data-mute') !== mKey) {
        muteIco.setAttribute('data-mute', mKey);
        muteIco.innerHTML = muted ? UI_SVG.speakerOff : UI_SVG.speakerOn;
      }
    }
  }

  function renderFromState() {
    computeView();
    applyLanguageIfNeeded(false);
    applyThemeIfNeeded(false);
    applyGain();
    updateViewVisibility();
    syncLayers();
    updateBanner();
    updateTopbar();
    updateCaption();
    if (state.session && !state.gate.visible && !state.displaced) {
      if (state.view === 'standby') renderStandby();
      else renderFlightHud();
    }
    syncSettingsUI(false);
  }

  /* ---------- Standby ---------- */

  function attachKind(attach) {
    if (typeof attach === 'string') return { key: attach, data: null };
    if (attach && typeof attach === 'object') {
      var keys = Object.keys(attach);
      if (keys.length) return { key: keys[0], data: attach[keys[0]] };
    }
    return { key: 'Unknown', data: null };
  }

  function computeStatus(vm) {
    var phase = vm && typeof vm.phase === 'string' ? vm.phase : null;
    var attach = attachKind(vm ? vm.attach_status : null);
    var attached = attach.key === 'Ready' || attach.key === 'Replay' || attach.key === 'Ready';
    var replay = !!(vm && vm.replay) || attach.key === 'Replay' || state.isReplay;
    if (!attached) {
      var sub = t('status.sub.waiting');
      if (attach.key === 'AccessDenied') sub = t('status.sub.accessDenied');
      else if (attach.key === 'UnsupportedVersion') sub = t('status.sub.unsupported');
      else if (attach.key === 'Attaching') sub = t('status.sub.attaching');
      return { key: 'waiting', title: t('status.waiting'), sub: sub, cls: 'is-waiting', replay: replay };
    }
    if (phase === 'Boarding') {
      return { key: 'boarding', title: t('status.boarding'), sub: t('status.sub.boarding'), cls: 'is-boarding', replay: replay };
    }
    if (phase === 'Results' || phase === 'GameOver') {
      var lk = phase === 'Results' ? 'results' : 'gameover';
      return { key: lk, title: t('status.' + lk), sub: t('status.sub.' + lk), cls: 'is-lobby', replay: replay };
    }
    if (phase === 'Lobby' || !phase) {
      return { key: 'lobby', title: t('status.lobby'), sub: t('status.sub.lobby'), cls: 'is-lobby', replay: replay };
    }
    return { key: 'flight', title: phaseLabel(phase), sub: t('status.sub.flight'), cls: 'is-board', replay: replay };
  }

  function renderStandby() {
    var vm = state.vm;
    var st = computeStatus(vm);
    var titleEl = byId('statusTitle');
    var subEl = byId('statusSub');
    var cap = byId('statusCapsule');
    if (titleEl) titleEl.textContent = st.title;
    if (subEl) subEl.textContent = st.sub;
    if (cap) cap.className = 'status-capsule ' + st.cls;
    var badge = byId('replayBadge');
    if (badge) badge.classList.toggle('hidden', !st.replay);

    var radioStrip = byId('radioStrip');
    var radioState = byId('radioState');
    if (radioStrip && radioState) {
      var rCls = 'radio-strip';
      var rTxt = 'STBY';
      if (st.key === 'boarding') { rCls += ' is-boarding'; rTxt = 'CLRD'; }
      else if (st.key === 'lobby') { rCls += ' is-ready'; rTxt = 'RDY'; }
      else if (st.key === 'flight') { rCls += ' is-flight'; rTxt = 'AIR'; }
      else if (st.key === 'results' || st.key === 'gameover') { rCls += ' is-ready'; rTxt = 'POST'; }
      radioStrip.className = rCls;
      radioState.textContent = rTxt;
    }

    var map = vm && vm.map && typeof vm.map === 'object' ? vm.map : null;
    var showBrief = !!(map || (vm && vm.phase === 'Boarding'));
    var card = byId('briefingCard');
    var rig = byId('preflightRig');
    if (card) card.classList.toggle('hidden', !showBrief);
    if (rig) rig.classList.toggle('hidden', showBrief);
    if (showBrief) renderBriefing(vm, map);
    else renderPreflightRig();
  }

  function renderPreflightRig() {
    var rig = byId('preflightRig');
    if (!rig) return;
    var cfg = effectiveConfig();

    /* Voice pack big buttons */
    var vBox = byId('rigVoiceOptions');
    if (vBox) {
      var vOpts = voiceOptionsList();
      var selVoice = selectedVoicePack(cfg);
      vBox.classList.toggle('is-single', vOpts.length === 1);
      var vSig = state.language + '|' + vOpts.map(function (o) { return o.id + ':' + o.label; }).join(',');
      if (vBox.getAttribute('data-sig') !== vSig) {
        vBox.setAttribute('data-sig', vSig);
        clearNode(vBox);
        vOpts.forEach(function (o) {
          var b = el('button', 'rig-big-btn');
          b.type = 'button';
          b.setAttribute('data-value', o.id);
          b.appendChild(svgSpan('btn-svg', UI_SVG.speakerOnSm));
          b.appendChild(el('span', '', o.label));
          b.addEventListener('click', function () { setSetting('voice_pack', o.id); });
          vBox.appendChild(b);
        });
      }
      $all('.rig-big-btn', vBox).forEach(function (b) {
        var active = b.getAttribute('data-value') === selVoice;
        b.classList.toggle('is-active', active);
        b.setAttribute('aria-pressed', active ? 'true' : 'false');
      });
    }

    /* Audio target big buttons */
    var tBox = byId('rigTargetOptions');
    if (tBox) {
      var tOpts = [
        { id: 'phone', label: t('target.phone'), icon: UI_SVG.phone },
        { id: 'pc', label: t('target.pc'), icon: UI_SVG.pc }
      ];
      var tSig = state.language + '|targets';
      if (tBox.getAttribute('data-sig') !== tSig) {
        tBox.setAttribute('data-sig', tSig);
        clearNode(tBox);
        tOpts.forEach(function (o) {
          var b = el('button', 'rig-big-btn');
          b.type = 'button';
          b.setAttribute('data-value', o.id);
          b.appendChild(svgSpan('btn-svg', o.icon));
          b.appendChild(el('span', '', o.label));
          b.addEventListener('click', function () { setSetting('audio_target', o.id); });
          tBox.appendChild(b);
        });
      }
      $all('.rig-big-btn', tBox).forEach(function (b) {
        var active = b.getAttribute('data-value') === cfg.audio_target;
        b.classList.toggle('is-active', active);
        b.classList.toggle('route', active);
        b.setAttribute('aria-pressed', active ? 'true' : 'false');
      });
    }

    /* Quick theme switcher */
    var thBox = byId('rigThemeGrid');
    if (thBox) {
      var thSig = state.language + '|' + JSON.stringify(state.themes) + '|' + cfg.theme_id;
      if (thBox.getAttribute('data-sig') !== thSig) {
        thBox.setAttribute('data-sig', thSig);
        clearNode(thBox);
        var list = state.themes && state.themes.length ? state.themes : normalizeThemes(FALLBACK_THEMES);
        list.forEach(function (th) {
          var tk = Object.assign({}, DEFAULT_TOKENS, th.tokens || {});
          var b = el('button', 'rig-theme-btn' + (th.id === cfg.theme_id ? ' is-active' : ''));
          b.type = 'button';
          b.setAttribute('data-theme-id', th.id);
          var dot = el('span', 'rig-theme-dot');
          dot.style.backgroundColor = safeCssColor(tk.bg_app);
          dot.style.borderColor = safeCssColor(tk.border);
          dot.style.setProperty('--dot-accent', safeCssColor(tk.accent));
          b.appendChild(dot);
          b.appendChild(el('span', 'rig-theme-name', state.language === 'en_us' ? th.name_en : th.name_zh));
          b.addEventListener('click', function () { setSetting('theme_id', th.id); });
          thBox.appendChild(b);
        });
      }
    }
  }

  function renderBriefing(vm, map) {
    var lang = state.language;
    var phase = vm && typeof vm.phase === 'string' ? vm.phase : null;
    var hasContract = !!(map && map.has_contract === true);

    var nav = vm && vm.nav && typeof vm.nav === 'object' ? vm.nav : {};
    var distKm = map ? toNum(map.distance_km) : null;
    if (distKm === null || distKm <= 0) distKm = toNum(nav.rem_km);
    var ridgeAlt = map ? toNum(map.ridge_alt) : null;
    var ridgeX = map ? toNum(map.ridge_x) : null;
    var cells = map && Array.isArray(map.weather_cells) ? map.weather_cells : [];
    var counts = {};
    var order = [];
    cells.forEach(function (c) {
      if (!c || typeof c !== 'object') return;
      var k = normalizeWeather(c.kind);
      if (!counts[k]) { counts[k] = 0; order.push(k); }
      counts[k]++;
    });
    var dangerVal = hasContract ? clamp(Math.round(toNum(map.danger) || 0), 0, 5) : -1;
    var isNight = map ? !!map.is_night : null;
    var isRep = !!(state.isReplay || (vm && vm.replay));
    var biomeVal = hasContract ? toNum(map.biome) : null;

    var card = byId('briefingCard');
    var bSig = [
      lang, phase || '', distKm !== null ? distKm.toFixed(2) : '',
      hasContract ? '1' : '0', dangerVal, isNight === null ? '' : (isNight ? '1' : '0'),
      ridgeAlt !== null ? Math.round(ridgeAlt) : '', ridgeX !== null ? Math.round(ridgeX) : '',
      order.map(function (k) { return k + ':' + counts[k]; }).join(','),
      biomeVal !== null ? biomeVal : '', isRep ? '1' : '0'
    ].join('|');

    if (!card || card.getAttribute('data-sig') !== bSig) {
      if (card) card.setAttribute('data-sig', bSig);
      byId('briefPhase').textContent = phase ? phaseLabel(phase) : '—';
      byId('briefDistance').textContent = distKm !== null ? formatKm(distKm) : '—';

      /* Danger stars (never fabricate 0/5 when has_contract === false) */
      var dangerEl = byId('briefDanger');
      clearNode(dangerEl);
      if (hasContract) {
        var i;
        for (i = 0; i < 5; i++) {
          dangerEl.appendChild(svgSpan('star-svg ' + (i < dangerVal ? 'star-on' : 'star-off'), i < dangerVal ? UI_SVG.starOn : UI_SVG.starOff));
        }
        dangerEl.appendChild(el('small', '', dangerVal + '/5'));
      } else {
        dangerEl.textContent = '—';
      }

      /* Day / night */
      var dn = byId('briefDayNight');
      var dnTile = dn.parentElement;
      clearNode(dn);
      if (map) {
        dn.appendChild(svgSpan('btn-svg', isNight ? UI_SVG.moon : UI_SVG.sun));
        dn.appendChild(el('span', '', isNight ? t('brief.night') : t('brief.day')));
        dnTile.classList.toggle('night', !!isNight);
      } else {
        dn.textContent = '—';
        dnTile.classList.remove('night');
      }

      /* Ridge */
      var ridgeEl = byId('briefRidge');
      if (ridgeAlt !== null) {
        var rec = Math.ceil((ridgeAlt + 150) / 100) * 100;
        ridgeEl.textContent = fmtInt(ridgeAlt) + ' m';
        ridgeEl.title = t('map.safe') + ' ≥ ' + fmtInt(rec) + ' m';
      } else if (ridgeX !== null) {
        ridgeEl.textContent = formatKm(Math.abs(ridgeX) / 1000);
        ridgeEl.title = '';
      } else {
        ridgeEl.textContent = t('brief.ridgeNone');
        ridgeEl.title = '';
      }

      /* Weather preview aggregated by kind */
      var wEl = byId('briefWeather');
      clearNode(wEl);
      if (!order.length) {
        var chip0 = el('span', 'w-chip w-clear');
        chip0.appendChild(svgSpan('w-ico', weatherSvg('Clear')));
        chip0.appendChild(el('span', '', t('weather.Clear')));
        wEl.appendChild(chip0);
      } else {
        order.forEach(function (k) {
          var chip = el('span', 'w-chip w-' + k.toLowerCase());
          chip.appendChild(svgSpan('w-ico', weatherSvg(k)));
          chip.appendChild(el('span', '', t('weather.' + k) + ' ×' + counts[k]));
          wEl.appendChild(chip);
        });
      }

      var foot = [];
      if (hasContract) foot.push(t('brief.dest', { name: biomeName(map.biome, lang) }));
      else if (map) foot.push(t('brief.dest', { name: '—' }));
      if (isRep) foot.push(t('brief.replay'));
      byId('briefDest').textContent = foot.join(' · ');
    }

    renderChecklist(byId('briefChecklist'), vm ? vm.checklist : null);
  }

  function normalizeCheckStatus(v) {
    return (v === 'Ok' || v === 'Warning' || v === 'Critical') ? v : 'NotApplicable';
  }

  function renderChecklist(container, checklist) {
    if (!container) return;
    var statuses = CHECK_KEYS.map(function (k) {
      var raw = checklist && typeof checklist === 'object' ? checklist[k] : null;
      return normalizeCheckStatus(raw);
    });
    var sig = state.language + '|' + statuses.join(',');
    if (container.getAttribute('data-sig') === sig) return;
    container.setAttribute('data-sig', sig);
    clearNode(container);
    CHECK_KEYS.forEach(function (k, idx) {
      var status = statuses[idx];
      var cls = status === 'Ok' ? 'chk-ok' : (status === 'Warning' ? 'chk-warning' : (status === 'Critical' ? 'chk-critical' : 'chk-na'));
      var item = el('span', 'chk-item ' + cls);
      item.setAttribute('data-check', k);
      item.appendChild(el('i', 'chk-dot'));
      item.appendChild(el('span', 'chk-label', t('checklist.' + k)));
      container.appendChild(item);
    });
  }

  /* ---------- Flight HUD ---------- */

  function computeTurn(nav) {
    var dir = nav && nav.turn_direction;
    var sev = nav && typeof nav.turn_severity === 'string' ? nav.turn_severity : 'OnCourse';
    var hasDir = dir === 'Left' || dir === 'Right';
    if (!hasDir) return { icon: 'hold', labelKey: 'turn.hold', sev: 'OnCourse' };
    if (sev === 'Moderate' || sev === 'Severe') {
      return {
        icon: dir === 'Left' ? 'left' : 'right',
        labelKey: dir === 'Left' ? 'turn.left' : 'turn.right',
        sev: sev
      };
    }
    return {
      icon: dir === 'Left' ? 'slightLeft' : 'slightRight',
      labelKey: dir === 'Left' ? 'turn.slightLeft' : 'turn.slightRight',
      sev: 'Slight'
    };
  }

  function renderFlightHud() {
    var vm = state.vm;
    if (!vm) return;
    var nav = vm.nav && typeof vm.nav === 'object' ? vm.nav : {};
    var map = vm.map && typeof vm.map === 'object' ? vm.map : null;
    var tel = vm.telemetry && typeof vm.telemetry === 'object' ? vm.telemetry : null;

    /* --- Guidance card --- */
    var turn = computeTurn(nav);
    var turnBox = byId('turnBox');
    var turnIcon = byId('turnIcon');
    var cls = 'turn-box turn-' + turn.icon.toLowerCase() + (turn.sev === 'Moderate' || turn.sev === 'Severe' ? ' sev-' + turn.sev.toLowerCase() : '');
    if (turnBox.className !== cls) turnBox.className = cls;
    if (turnIcon.getAttribute('data-turn') !== turn.icon) {
      turnIcon.setAttribute('data-turn', turn.icon);
      turnIcon.innerHTML = TURN_SVG[turn.icon] || TURN_SVG.hold;
    }
    byId('turnLabel').textContent = t(turn.labelKey);

    var remKm = toNum(nav.rem_km);
    if (remKm === null && map) remKm = toNum(map.distance_km);
    byId('remValue').textContent = remKm !== null ? fmtKmNum(remKm) : '—';
    byId('etaValue').textContent = formatEta(toNum(nav.eta_sec));

    var phase = typeof vm.phase === 'string' ? vm.phase : '';
    byId('phaseChip').textContent = phase ? phaseLabel(phase) : '—';

    var off = toNum(nav.off_route_m);
    var offChip = byId('offRouteChip');
    if (off !== null && off > 20) {
      offChip.textContent = t('nav.offroute', { m: Math.round(off) });
      offChip.classList.remove('hidden');
    } else {
      offChip.classList.add('hidden');
    }

    var wChip = byId('navWeatherChip');
    clearNode(wChip);
    if (nav.weather && nav.weather !== 'Clear') {
      var wk = normalizeWeather(nav.weather);
      wChip.appendChild(svgSpan('w-ico', weatherSvg(wk)));
      wChip.appendChild(el('span', '', t('weather.' + wk)));
      wChip.classList.remove('hidden');
    } else {
      wChip.classList.add('hidden');
    }

    /* --- Telemetry cluster --- */
    var altEl = byId('telemAlt');
    var altSub = byId('telemAltSub');
    var spdEl = byId('telemSpd');
    var spdSub = byId('telemSpdSub');
    var fuelEl = byId('telemFuel');
    var fuelBar = byId('telemFuelBar');
    var fuelSub = byId('telemFuelSub');
    var hullEl = byId('telemHull');
    var hullBar = byId('telemHullBar');
    var hullSub = byId('telemHullSub');
    var tileFuel = byId('tileFuel');
    var tileHull = byId('tileHull');

    if (!tel) {
      altEl.textContent = '—'; altSub.textContent = '—';
      spdEl.textContent = '—'; spdSub.textContent = '—';
      fuelEl.textContent = '—'; fuelBar.style.width = '0%'; fuelSub.textContent = '—';
      hullEl.textContent = '—'; hullBar.style.width = '0%'; hullSub.textContent = '—';
      tileFuel.className = 'telem-tile telem-bar-tile';
      tileHull.className = 'telem-tile telem-bar-tile';
    } else {
      var altM = toNum(tel.alt_m);
      var vs = toNum(tel.vs_mps);
      altEl.textContent = altM !== null ? fmtInt(altM) : '—';
      altSub.textContent = vs !== null ? ('VS ' + (vs >= 0 ? '+' : '') + vs.toFixed(1) + ' m/s') : '—';

      var spd = toNum(tel.speed_mps);
      spdEl.textContent = spd !== null ? String(Math.max(0, Math.round(spd * 3.6))) : '—';
      var thr = toNum(tel.throttle_pct);
      spdSub.textContent = thr !== null ? t('telem.throttle', { v: Math.round(thr) }) : '—';

      var fuelPct = clamp(Math.round(toNum(tel.fuel_pct) || 0), 0, 100);
      fuelEl.textContent = String(fuelPct);
      fuelBar.style.width = fuelPct + '%';
      var endSec = toNum(tel.endurance_sec);
      fuelSub.textContent = endSec !== null ? t('telem.endurance', { v: formatDuration(endSec) }) : '—';
      tileFuel.className = 'telem-tile telem-bar-tile' + (fuelPct < 10 ? ' critical' : (fuelPct < 25 ? ' low' : ''));

      var hullPct = clamp(Math.round(toNum(tel.hull_pct) || 0), 0, 100);
      hullEl.textContent = String(hullPct);
      hullBar.style.width = hullPct + '%';
      var dropping = !!tel.hull_dropping;
      hullSub.textContent = dropping ? t('telem.bleeding') : t('telem.integrity');
      tileHull.className = 'telem-tile telem-bar-tile' +
        (dropping ? ' hull-drop' : (hullPct < 25 ? ' crit' : (hullPct < 50 ? ' warn' : '')));
    }

    /* --- Active alerts (string-signature diff cached) --- */
    var row = byId('alertsRow');
    var alerts = Array.isArray(vm.active_alerts) ? vm.active_alerts.filter(function (a) { return a && typeof a === 'object'; }) : [];
    var aSig = state.language + '|' + alerts.length + '|' + alerts.slice(0, 5).map(function (a) {
      return normalizePriority(a.severity) + ':' + (a.icon || '') + ':' + (a.label || a.key || '');
    }).join(',');
    if (row.getAttribute('data-sig') !== aSig) {
      row.setAttribute('data-sig', aSig);
      clearNode(row);
      if (!alerts.length) {
        row.appendChild(el('span', 'alert-ok', t('alerts.clear')));
      } else {
        alerts.slice(0, 5).forEach(function (a) {
          var sev = normalizePriority(a.severity);
          var lamp = el('span', 'alert-lamp sev-' + sev);
          lamp.appendChild(svgSpan('al-icon', alertSvg(a.icon)));
          lamp.appendChild(el('span', 'al-text', a.label || String(a.key || '')));
          row.appendChild(lamp);
        });
        if (alerts.length > 5) row.appendChild(el('span', 'alert-lamp sev-P3Low', '+' + (alerts.length - 5)));
      }
    }

    renderChecklist(byId('clusterChecklist'), vm.checklist);
    updateCaption();
  }

  /* ======================================================================
   * 12. Settings drawer UI
   * ====================================================================== */

  function voiceOptionsList() {
    if (state.language === 'en_us') return [{ id: 'pro_nav_en', label: t('voice.pro_nav_en') }];
    return [
      { id: 'pro_nav', label: t('voice.pro_nav') },
      { id: 'meme_copilot', label: t('voice.meme_copilot') }
    ];
  }

  function selectedVoicePack(cfg) {
    var list = voiceOptionsList();
    for (var i = 0; i < list.length; i++) if (list[i].id === cfg.voice_pack) return list[i].id;
    return list[0].id;
  }

  function buildSegmented(box, options, activeId, onPick, activeClass) {
    var sig = state.language + '|' + options.map(function (o) { return o.id + ':' + o.label; }).join(',');
    if (box.getAttribute('data-sig') !== sig) {
      box.setAttribute('data-sig', sig);
      clearNode(box);
      options.forEach(function (o) {
        var b = el('button', 'seg-btn', o.label);
        b.type = 'button';
        b.setAttribute('data-value', o.id);
        b.addEventListener('click', function () { onPick(o.id); });
        box.appendChild(b);
      });
    }
    $all('.seg-btn', box).forEach(function (b) {
      var active = b.getAttribute('data-value') === activeId;
      b.classList.toggle('is-active', active);
      if (active && activeClass) b.classList.add(activeClass);
      else b.classList.remove('route');
      b.setAttribute('aria-pressed', active ? 'true' : 'false');
    });
  }

  function renderThemeGrid(cfg) {
    var grid = byId('themeGrid');
    if (!grid) return;
    var sig = state.language + '|' + JSON.stringify(state.themes) + '|' + cfg.theme_id;
    if (grid.getAttribute('data-sig') === sig) return;
    grid.setAttribute('data-sig', sig);
    clearNode(grid);
    var list = state.themes && state.themes.length ? state.themes : normalizeThemes(FALLBACK_THEMES);
    list.forEach(function (th) {
      var tk = Object.assign({}, DEFAULT_TOKENS, th.tokens || {});
      var card = el('button', 'theme-card' + (th.id === cfg.theme_id ? ' is-active' : ''));
      card.type = 'button';
      card.setAttribute('data-theme-id', th.id);
      var sw = el('span', 'theme-swatch');
      sw.style.backgroundColor = safeCssColor(tk.bg_app);
      sw.style.borderColor = safeCssColor(tk.border);
      var swP = el('i', 'sw-panel');
      swP.style.backgroundColor = safeCssColor(tk.bg_panel);
      swP.style.borderColor = safeCssColor(tk.border);
      var swA = el('i', 'sw-accent');
      swA.style.backgroundColor = safeCssColor(tk.accent);
      var swR = el('i', 'sw-route');
      swR.style.backgroundColor = safeCssColor(tk.route_line);
      sw.appendChild(swP); sw.appendChild(swA); sw.appendChild(swR);
      card.appendChild(sw);
      card.appendChild(el('span', 'theme-name', state.language === 'en_us' ? th.name_en : th.name_zh));
      var meta = el('span', 'theme-meta');
      meta.appendChild(el('span', '', th.builtin ? t('theme.builtin') : t('theme.custom')));
      meta.appendChild(el('span', '', th.is_dark ? t('theme.dark') : t('theme.light')));
      card.appendChild(meta);
      var chk = svgSpan('theme-check', UI_SVG.check);
      card.appendChild(chk);
      card.addEventListener('click', function () { setSetting('theme_id', th.id); });
      grid.appendChild(card);
    });
  }

  function renderSwatches(container, activeHex, onPick) {
    if (!container) return;
    var normActive = typeof activeHex === 'string' ? activeHex.toUpperCase() : '';
    var sig = state.language + '|swatches';
    if (container.getAttribute('data-sig') !== sig) {
      container.setAttribute('data-sig', sig);
      clearNode(container);
      SWATCH_COLORS.forEach(function (sw) {
        var b = el('button', 'swatch-dot');
        b.type = 'button';
        b.style.backgroundColor = sw.hex;
        b.setAttribute('data-hex', sw.hex);
        var nm = state.language === 'en_us' ? sw.name_en : sw.name_zh;
        b.setAttribute('title', nm + ' ' + sw.hex);
        b.setAttribute('aria-label', nm + ' ' + sw.hex);
        b.addEventListener('click', function () { onPick(sw.hex); });
        container.appendChild(b);
      });
    }
    $all('.swatch-dot', container).forEach(function (b) {
      var active = b.getAttribute('data-hex') === normActive;
      b.classList.toggle('is-active', active);
      b.setAttribute('aria-pressed', active ? 'true' : 'false');
    });
  }

  function renderAircraftOptions(cfg) {
    var box = byId('aircraftOptions');
    if (!box) return;
    var c = state.cssColors || currentIconColors();
    var activeId = currentAircraftIcon(cfg);
    var sig = state.language + '|' + activeId + '|' + [c.border, c.accent, c.route, c.panel].join(',');
    if (box.getAttribute('data-sig') === sig) return;
    box.setAttribute('data-sig', sig);
    clearNode(box);
    AIRCRAFT_ICONS.forEach(function (id) {
      var b = el('button', 'aircraft-opt' + (id === activeId ? ' is-active' : ''));
      b.type = 'button';
      b.setAttribute('data-aircraft', id);
      b.setAttribute('aria-pressed', id === activeId ? 'true' : 'false');
      var p = el('span', 'ac-preview');
      p.setAttribute('data-aircraft-preview', id);
      p.innerHTML = iconSvg(id, c);
      b.appendChild(p);
      b.appendChild(el('span', 'ac-name', t('aircraft.' + id)));
      b.addEventListener('click', function () { setSetting('aircraft_icon', id); });
      box.appendChild(b);
    });
  }

  function syncSettingsUI(force) {
    if (!force && !state.settingsOpen) return;
    var cfg = effectiveConfig();

    /* Voice pack */
    var vOpts = voiceOptionsList();
    var selVoice = selectedVoicePack(cfg);
    buildSegmented(byId('voiceOptions'), vOpts, selVoice, function (id) { setSetting('voice_pack', id); });

    /* Guidance tier */
    var tierOpts = [
      { id: 'minimal', label: t('tier.minimal') },
      { id: 'standard', label: t('tier.standard') },
      { id: 'detailed', label: t('tier.detailed') }
    ];
    buildSegmented(byId('tierOptions'), tierOpts, cfg.tier, function (id) { setSetting('tier', id); });

    /* Audio target */
    var targetOpts = [
      { id: 'phone', label: t('target.phone') },
      { id: 'pc', label: t('target.pc') }
    ];
    buildSegmented(byId('targetOptions'), targetOpts, cfg.audio_target, function (id) { setSetting('audio_target', id); }, 'route');

    var targetHint = byId('targetHint');
    if (state.mobile.connection === 'fallback') {
      targetHint.textContent = t('target.fallback');
      targetHint.style.color = 'var(--warn_text)';
    } else {
      var eff = state.mobile.effective_audio_target === 'pc' ? 'pc' : 'phone';
      targetHint.textContent = t('target.actual', { target: eff === 'pc' ? t('target.pc') : t('target.phone') });
      targetHint.style.color = '';
    }

    /* Volume + mute */
    var volPct = Math.round(clamp(isFiniteNum(cfg.volume) ? cfg.volume : 0.85, 0, 1) * 100);
    var slider = byId('volumeSlider');
    if (force || document.activeElement !== slider) slider.value = String(volPct);
    slider.style.setProperty('--fill', volPct + '%');
    byId('volumeLabel').textContent = volPct + '%';

    var muted = !!cfg.muted;
    var muteBtn = byId('muteBtn');
    muteBtn.classList.toggle('is-on', muted);
    muteBtn.setAttribute('aria-pressed', muted ? 'true' : 'false');
    var muteIcoEl = byId('muteIcon');
    var muteKey = muted ? 'off' : 'on';
    if (muteIcoEl && muteIcoEl.getAttribute('data-mute') !== muteKey) {
      muteIcoEl.setAttribute('data-mute', muteKey);
      muteIcoEl.innerHTML = muted ? UI_SVG.speakerOffSm : UI_SVG.speakerOnSm;
    }
    byId('muteLabel').textContent = muted ? t('settings.unmute') : t('settings.mute');

    /* Lite HUD toggle */
    var liteBtn = byId('liteHudToggle');
    liteBtn.setAttribute('aria-checked', cfg.lite_hud_enabled ? 'true' : 'false');

    /* Themes */
    renderThemeGrid(cfg);

    /* Custom colors */
    var theme = currentTheme(cfg);
    var tk = Object.assign({}, DEFAULT_TOKENS, theme.tokens || {});
    var accentDef = toHex6(tk.accent, '#38BDF8');
    var routeDef = toHex6(tk.route_line, '#22D3EE');
    var accentVal = validHex6(cfg.custom_accent) ? cfg.custom_accent.toUpperCase() : accentDef;
    var routeVal = validHex6(cfg.custom_route_color) ? cfg.custom_route_color.toUpperCase() : routeDef;
    var ap = byId('accentPicker');
    var rp = byId('routePicker');
    if (force || document.activeElement !== ap) ap.value = accentVal;
    if (force || document.activeElement !== rp) rp.value = routeVal;
    byId('accentValue').textContent = accentVal;
    byId('routeValue').textContent = routeVal;
    byId('accentReset').disabled = !cfg.custom_accent;
    byId('routeReset').disabled = !cfg.custom_route_color;

    renderSwatches(byId('accentSwatches'), accentVal, function (hex) {
      cancelPost('custom_accent');
      setSetting('custom_accent', hex);
    });
    renderSwatches(byId('routeSwatches'), routeVal, function (hex) {
      cancelPost('custom_route_color');
      setSetting('custom_route_color', hex);
    });

    /* Aircraft icon options */
    renderAircraftOptions(cfg);
  }

  function openSettings() {
    if (state.gate.visible || state.displaced || !state.session) return;
    state.settingsOpen = true;
    var sheet = byId('settingsSheet');
    var scrim = byId('sheetScrim');
    scrim.classList.remove('hidden');
    scrim.classList.add('open');
    sheet.classList.add('open');
    sheet.setAttribute('aria-hidden', 'false');
    syncSettingsUI(true);
    var closeBtn = byId('settingsClose');
    if (closeBtn && closeBtn.focus) {
      try { closeBtn.focus({ preventScroll: true }); } catch (e) {}
    }
  }

  function closeSettings() {
    if (!state.settingsOpen) return;
    state.settingsOpen = false;
    flushPost('volume');
    flushPost('custom_accent');
    flushPost('custom_route_color');
    var sheet = byId('settingsSheet');
    var scrim = byId('sheetScrim');
    sheet.classList.remove('open');
    sheet.setAttribute('aria-hidden', 'true');
    scrim.classList.remove('open');
    setTimeout(function () {
      if (!state.settingsOpen) scrim.classList.add('hidden');
    }, 260);
  }

  function toast(msg) {
    var node = byId('toast');
    if (!node) return;
    node.textContent = msg;
    node.classList.remove('hidden');
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(function () {
      toastTimer = null;
      node.classList.add('hidden');
    }, 2200);
  }

  /* ======================================================================
   * 13. 2D moving map canvas renderer
   * ====================================================================== */

  var FONT_STACK = 'system-ui, -apple-system, "PingFang SC", "Microsoft YaHei", sans-serif';

  var mapAnim = {
    raf: null,
    throttleTimer: null,
    lastT: 0,
    cw: 0,
    ch: 0,
    resizeObserver: null,
    view: null,
    ac: { x: 0, y: 0, heading: 0, pitch: 0, roll: 0, init: false },
    images: {},
    imgKey: '',
    mode: 'track',       // 'track' (2.5D Track-Up) | 'svs' (3D Synthetic Vision) | 'overview' (Vertical Full Route)
    userOverride: false, // remembers manual view pick during current flight
    lastDestX: null,
    zoomIdx: 1,          // 0: 2.5 km, 1: 5.0 km (default), 2: 12.0 km
    rotRad: 0,
    rotInit: false,
    trackScale: 0,
    trackScaleInit: false,
    svsLat: 0,
    svsLatInit: false,
    svsGrads: null,
    svsGradKey: ''
  };

  function initMapResizeObserver() {
    var wrap = byId('mapWrap');
    if (!wrap || mapAnim.resizeObserver) return;
    if (wrap.clientWidth > 0 && wrap.clientHeight > 0) {
      mapAnim.cw = wrap.clientWidth;
      mapAnim.ch = wrap.clientHeight;
    }
    if (typeof ResizeObserver === 'function') {
      try {
        mapAnim.resizeObserver = new ResizeObserver(function (entries) {
          for (var i = 0; i < entries.length; i++) {
            var cr = entries[i].contentRect;
            if (cr && cr.width > 0 && cr.height > 0) {
              mapAnim.cw = Math.round(cr.width);
              mapAnim.ch = Math.round(cr.height);
              mapAnim.svsGradKey = '';
            }
          }
        });
        mapAnim.resizeObserver.observe(wrap);
      } catch (e) {}
    }
    window.addEventListener('resize', function () {
      var w = byId('mapWrap');
      if (w && w.clientWidth > 0 && w.clientHeight > 0) {
        mapAnim.cw = w.clientWidth;
        mapAnim.ch = w.clientHeight;
        mapAnim.svsGradKey = '';
      }
    });
  }

  /* Tightened near-range tactical navigation scales (meters ahead from ownship) */
  var MAP_ZOOM_RANGES = [2500, 5000, 12000];
  var MAP_ZOOM_FACTORS = MAP_ZOOM_RANGES;

  function readTelemetryExt(tel) {
    var src = tel && typeof tel === 'object' ? tel : {};
    return {
      pitchDeg: toNum(src.pitch_deg),
      rollDeg: toNum(src.roll_deg),
      apHeading: toNum(src.ap_heading),
      apAltitude: toNum(src.ap_altitude),
      iceL: Math.max(0, toNum(src.ice_l) || 0),
      iceR: Math.max(0, toNum(src.ice_r) || 0)
    };
  }

  function syncMapControls() {
    var ziBtn = byId('mapZoomInBtn');
    var zoBtn = byId('mapZoomOutBtn');
    var zoomStack = byId('mapZoomStack');
    var isTrack = mapAnim.mode === 'track';
    $all('[data-map-view]').forEach(function (btn) {
      var active = btn.getAttribute('data-map-view') === mapAnim.mode;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-selected', active ? 'true' : 'false');
    });
    if (zoomStack) zoomStack.classList.toggle('is-hidden', !isTrack);
    if (ziBtn) ziBtn.disabled = isTrack && mapAnim.zoomIdx <= 0;
    if (zoBtn) zoBtn.disabled = isTrack && mapAnim.zoomIdx >= MAP_ZOOM_RANGES.length - 1;
  }

  function resetMapAnim() {
    mapAnim.view = null;
    mapAnim.ac.init = false;
    mapAnim.ac.pitch = 0;
    mapAnim.ac.roll = 0;
    mapAnim.rotInit = false;
    mapAnim.rotRad = 0;
    mapAnim.trackScaleInit = false;
    mapAnim.svsLat = 0;
    mapAnim.svsLatInit = false;
    mapAnim.svsGrads = null;
    mapAnim.svsGradKey = '';
    mapAnim.lastT = 0;
    mapAnim.images = {};
    mapAnim.imgKey = '';
  }

  function startMapLoop() {
    if (mapAnim.raf !== null || mapAnim.throttleTimer !== null) return;
    mapAnim.lastT = 0;
    mapAnim.raf = requestAnimationFrame(mapFrame);
  }

  function stopMapLoop() {
    if (mapAnim.raf !== null) {
      cancelAnimationFrame(mapAnim.raf);
      mapAnim.raf = null;
    }
    if (mapAnim.throttleTimer !== null) {
      clearTimeout(mapAnim.throttleTimer);
      mapAnim.throttleTimer = null;
    }
  }

  function mapFrame(ts) {
    mapAnim.raf = null;
    if (state.view !== 'flight' || state.gate.visible || state.displaced || !state.session || document.hidden) return;
    var dt = mapAnim.lastT ? clamp((ts - mapAnim.lastT) / 1000, 0.001, 0.25) : 0.016;
    mapAnim.lastT = ts;
    try {
      drawMap(ts / 1000, Math.min(dt, 0.06));
    } catch (e) { /* keep the animation alive even if a frame threw */ }
    /* Throttle canvas loop while Settings drawer is open to save battery/heat */
    if (state.settingsOpen) {
      mapAnim.throttleTimer = setTimeout(function () {
        mapAnim.throttleTimer = null;
        if (state.view === 'flight' && !state.gate.visible && !state.displaced && state.session && !document.hidden) {
          mapAnim.raf = requestAnimationFrame(mapFrame);
        }
      }, 250);
    } else {
      mapAnim.raf = requestAnimationFrame(mapFrame);
    }
  }

  function drawPill(ctx, x, y, w, h, r, fill, stroke, lw) {
    var rr = Math.max(0, Math.min(r, h / 2, w / 2));
    ctx.beginPath();
    ctx.moveTo(x + rr, y);
    ctx.lineTo(x + w - rr, y);
    ctx.arcTo(x + w, y, x + w, y + rr, rr);
    ctx.lineTo(x + w, y + h - rr);
    ctx.arcTo(x + w, y + h, x + w - rr, y + h, rr);
    ctx.lineTo(x + rr, y + h);
    ctx.arcTo(x, y + h, x, y + h - rr, rr);
    ctx.lineTo(x, y + rr);
    ctx.arcTo(x, y, x + rr, y, rr);
    ctx.closePath();
    if (fill) { ctx.fillStyle = fill; ctx.fill(); }
    if (stroke) { ctx.strokeStyle = stroke; ctx.lineWidth = lw || 1.5; ctx.stroke(); }
  }

  function nearestOnPolyline(pts, px, py) {
    var best = { seg: 0, x: pts[0].x, y: pts[0].y, dist: Infinity };
    for (var i = 0; i < pts.length - 1; i++) {
      var a = pts[i], b = pts[i + 1];
      var dx = b.x - a.x, dy = b.y - a.y;
      var len2 = dx * dx + dy * dy;
      var tt = len2 > 0 ? clamp(((px - a.x) * dx + (py - a.y) * dy) / len2, 0, 1) : 0;
      var qx = a.x + dx * tt, qy = a.y + dy * tt;
      var d = (px - qx) * (px - qx) + (py - qy) * (py - qy);
      if (d < best.dist) best = { seg: i, x: qx, y: qy, dist: d };
    }
    return best;
  }

  function drawMapEmpty(ctx, cw, ch, c, t8n) {
    ctx.fillStyle = c.mapBg;
    ctx.fillRect(0, 0, cw, ch);
    ctx.strokeStyle = alphaColor(c.mapGrid, 0.8) || c.mapGrid;
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (var x = 0; x <= cw; x += 46) { ctx.moveTo(x + 0.5, 0); ctx.lineTo(x + 0.5, ch); }
    for (var y = 0; y <= ch; y += 46) { ctx.moveTo(0, y + 0.5); ctx.lineTo(cw, y + 0.5); }
    ctx.stroke();
    var label = t('map.waiting');
    ctx.font = '800 12px ' + FONT_STACK;
    var tw = ctx.measureText(label).width;
    var lw = tw + 24;
    var lx = (cw - lw) / 2, ly = (ch - 26) / 2;
    drawPill(ctx, lx, ly, lw, 26, 13, alphaColor(c.panel, 0.94), c.border, 2);
    ctx.fillStyle = c.textSecondary;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(label, cw / 2, ly + 13.5);
  }

  function drawWeatherVectorGlyph(ctx, kind, r, col) {
    var s = Math.max(8, r * 0.34);
    ctx.save();
    ctx.strokeStyle = col;
    ctx.fillStyle = col;
    ctx.lineWidth = 2.4;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    if (kind === 'Storm') {
      ctx.beginPath();
      ctx.moveTo(s * 0.25, -s * 0.95);
      ctx.lineTo(-s * 0.45, s * 0.05);
      ctx.lineTo(s * 0.12, s * 0.05);
      ctx.lineTo(-s * 0.28, s * 0.95);
      ctx.stroke();
    } else if (kind === 'Ice') {
      for (var k = 0; k < 3; k++) {
        var ang = k * Math.PI / 3;
        var dx = Math.cos(ang) * s * 0.85;
        var dy = Math.sin(ang) * s * 0.85;
        ctx.beginPath();
        ctx.moveTo(-dx, -dy);
        ctx.lineTo(dx, dy);
        ctx.stroke();
      }
    } else if (kind === 'Turbulence') {
      for (var row = -1; row <= 1; row++) {
        var yy = row * s * 0.55;
        ctx.beginPath();
        ctx.moveTo(-s * 0.9, yy);
        ctx.quadraticCurveTo(-s * 0.45, yy - s * 0.35, 0, yy);
        ctx.quadraticCurveTo(s * 0.45, yy + s * 0.35, s * 0.9, yy);
        ctx.stroke();
      }
    } else if (kind === 'AirPockets') {
      ctx.setLineDash([4, 3]);
      ctx.beginPath();
      ctx.arc(0, 0, s * 0.85, 0, Math.PI * 2);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.beginPath();
      ctx.arc(0, 0, s * 0.34, 0, Math.PI * 2);
      ctx.stroke();
    } else {
      ctx.beginPath();
      ctx.arc(0, 0, s * 0.52, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.restore();
  }

  var NIGHT_PALETTE = {
    bg: '#050C17',
    grid: '#142B47',
    panel: '#0B182A',
    border: '#38BDF8',
    text: '#EAF4FF',
    textSecondary: '#8AA7C7',
    done: '#3E5573'
  };

  /* Deterministic subtle starfield for night flights & SVS sky (zero flicker). */
  var NIGHT_STARS = (function () {
    var out = [];
    var seed = 4219;
    function rnd() {
      seed = (seed * 1664525 + 1013904223) >>> 0;
      return seed / 4294967296;
    }
    for (var i = 0; i < 48; i++) {
      out.push({ x: rnd(), y: rnd(), r: 0.7 + rnd() * 1.4, a: 0.22 + rnd() * 0.58 });
    }
    return out;
  })();

  function drawWeatherCell(ctx, cell, toSX, toSY, scale, cw, ch, c) {
    var wx = toNum(cell.x), wy = toNum(cell.y);
    if (wx === null || wy === null) return;
    var x = toSX(wx, wy), y = toSY(wx, wy);
    var rWorld = Math.max(0, toNum(cell.radius) || 0);
    var r = clamp(rWorld * scale * 0.92, 22, Math.min(cw, ch) * 0.28);
    if (x + r * 1.5 < 0 || x - r * 1.5 > cw || y + r * 1.8 < 0 || y - r * 1.5 > ch) return;

    var kind = normalizeWeather(cell.kind);
    ctx.save();
    ctx.translate(x, y);

    if (kind === 'Storm') {
      /* Layered concentric Doppler storm cell (cyan outer -> amber -> magenta/red core) */
      var gStorm = ctx.createRadialGradient(0, 0, r * 0.08, 0, 0, r);
      gStorm.addColorStop(0, 'rgba(244, 63, 94, 0.78)');
      gStorm.addColorStop(0.32, 'rgba(217, 70, 239, 0.58)');
      gStorm.addColorStop(0.64, 'rgba(245, 158, 11, 0.34)');
      gStorm.addColorStop(1, 'rgba(56, 189, 248, 0.06)');
      ctx.beginPath();
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.fillStyle = gStorm;
      ctx.fill();
      ctx.strokeStyle = 'rgba(244, 63, 94, 0.65)';
      ctx.lineWidth = 1.4;
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(0, 0, r * 0.62, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(232, 121, 249, 0.55)';
      ctx.setLineDash([5, 4]);
      ctx.stroke();
      ctx.setLineDash([]);
      drawWeatherVectorGlyph(ctx, kind, r * 0.85, '#FFF1F2');
    } else if (kind === 'Ice') {
      /* Icy cyan radar echo with clipped diagonal hatch lines & rings */
      var gIce = ctx.createRadialGradient(0, 0, r * 0.05, 0, 0, r);
      gIce.addColorStop(0, 'rgba(125, 211, 252, 0.48)');
      gIce.addColorStop(0.7, 'rgba(56, 189, 248, 0.26)');
      gIce.addColorStop(1, 'rgba(56, 189, 248, 0.04)');
      ctx.save();
      ctx.beginPath();
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.fillStyle = gIce;
      ctx.fill();
      ctx.clip();
      ctx.strokeStyle = 'rgba(186, 230, 253, 0.32)';
      ctx.lineWidth = 1.1;
      for (var hx = -r * 1.4; hx <= r * 1.4; hx += 8) {
        ctx.beginPath();
        ctx.moveTo(hx - r, r);
        ctx.lineTo(hx + r, -r);
        ctx.stroke();
      }
      ctx.restore();
      ctx.beginPath();
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(125, 211, 252, 0.72)';
      ctx.lineWidth = 1.4;
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(0, 0, r * 0.58, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(186, 230, 253, 0.48)';
      ctx.stroke();
      drawWeatherVectorGlyph(ctx, kind, r * 0.82, '#E0F2FE');
    } else if (kind === 'Turbulence') {
      /* Amber layered wave radar echo */
      var gTurb = ctx.createRadialGradient(0, 0, r * 0.1, 0, 0, r);
      gTurb.addColorStop(0, 'rgba(245, 158, 11, 0.44)');
      gTurb.addColorStop(0.68, 'rgba(245, 158, 11, 0.2)');
      gTurb.addColorStop(1, 'rgba(245, 158, 11, 0.03)');
      ctx.beginPath();
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.fillStyle = gTurb;
      ctx.fill();
      ctx.strokeStyle = 'rgba(251, 191, 36, 0.65)';
      ctx.lineWidth = 1.3;
      ctx.setLineDash([7, 4]);
      ctx.stroke();
      ctx.setLineDash([]);
      drawWeatherVectorGlyph(ctx, kind, r * 0.9, '#FEF3C7');
    } else if (kind === 'AirPockets') {
      /* Dashed vortex downdraft echo */
      var gAir = ctx.createRadialGradient(0, 0, r * 0.06, 0, 0, r);
      gAir.addColorStop(0, 'rgba(251, 113, 133, 0.34)');
      gAir.addColorStop(0.6, 'rgba(245, 158, 11, 0.22)');
      gAir.addColorStop(1, 'rgba(245, 158, 11, 0.02)');
      ctx.beginPath();
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.fillStyle = gAir;
      ctx.fill();
      ctx.strokeStyle = 'rgba(251, 146, 60, 0.72)';
      ctx.lineWidth = 1.4;
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.arc(0, 0, r, 0, Math.PI * 2);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(0, 0, r * 0.62, 0.3, Math.PI * 1.65);
      ctx.stroke();
      ctx.setLineDash([]);
      drawWeatherVectorGlyph(ctx, kind, r * 0.85, '#FFEDD5');
    } else {
      ctx.beginPath();
      ctx.arc(0, 0, r * 0.8, 0, Math.PI * 2);
      ctx.fillStyle = 'rgba(56, 189, 248, 0.09)';
      ctx.fill();
      ctx.strokeStyle = 'rgba(125, 211, 252, 0.3)';
      ctx.lineWidth = 1;
      ctx.stroke();
    }

    /* Compact upright radar tag */
    var label = t('weather.' + kind);
    ctx.font = '700 9.5px ' + FONT_STACK;
    var tw = ctx.measureText(label).width;
    var ly = r * 0.66 + 4;
    drawPill(ctx, -tw / 2 - 6, ly, tw + 12, 16, 8, alphaColor(c.panel, 0.88) || c.panel, alphaColor(c.border, 0.9), 1);
    ctx.fillStyle = c.text;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(label, 0, ly + 8.5);
    ctx.restore();
  }

  function drawRouteChevrons(ctx, pts, tSec, toSX, toSY, c) {
    var segs = [];
    var total = 0;
    for (var i = 0; i < pts.length - 1; i++) {
      var ax = toSX(pts[i].x, pts[i].y), ay = toSY(pts[i].x, pts[i].y);
      var bx = toSX(pts[i + 1].x, pts[i + 1].y), by = toSY(pts[i + 1].x, pts[i + 1].y);
      var len = Math.hypot(bx - ax, by - ay);
      if (len > 0.5) {
        segs.push({ ax: ax, ay: ay, bx: bx, by: by, dx: (bx - ax) / len, dy: (by - ay) / len, len: len, start: total });
        total += len;
      }
    }
    if (total < 26) return;
    var spacing = 36;
    var offset = (tSec * 34) % spacing;
    ctx.save();
    ctx.strokeStyle = alphaColor('#EAF4FF', 0.88) || c.panel;
    ctx.lineWidth = 1.8;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    for (var d = offset; d < total; d += spacing) {
      for (var s = 0; s < segs.length; s++) {
        var sg = segs[s];
        if (d >= sg.start && d <= sg.start + sg.len) {
          var f = (d - sg.start) / sg.len;
          var px = sg.ax + (sg.bx - sg.ax) * f;
          var py = sg.ay + (sg.by - sg.ay) * f;
          var nx = -sg.dy, ny = sg.dx;
          ctx.beginPath();
          ctx.moveTo(px - sg.dx * 4.5 + nx * 4.5, py - sg.dy * 4.5 + ny * 4.5);
          ctx.lineTo(px + sg.dx * 2.5, py + sg.dy * 2.5);
          ctx.lineTo(px - sg.dx * 4.5 - nx * 4.5, py - sg.dy * 4.5 - ny * 4.5);
          ctx.stroke();
          break;
        }
      }
    }
    ctx.restore();
  }

  function drawUpcomingTurnBadge(ctx, upcomingPts, ac, toSX, toSY, cw, ch, c) {
    if (!upcomingPts || upcomingPts.length < 3) return;
    var distAcc = 0;
    var bendsChecked = 0;
    for (var i = 0; i < upcomingPts.length - 2; i++) {
      var a = upcomingPts[i], b = upcomingPts[i + 1], d = upcomingPts[i + 2];
      distAcc += Math.hypot(b.x - a.x, b.y - a.y);
      var ux = b.x - a.x, uy = b.y - a.y;
      var vx = d.x - b.x, vy = d.y - b.y;
      var lu = Math.hypot(ux, uy), lv = Math.hypot(vx, vy);
      if (lu < 30 || lv < 30) continue;
      var cross = (ux * vy - uy * vx) / (lu * lv);
      var dot = clamp((ux * vx + uy * vy) / (lu * lv), -1, 1);
      var angDeg = Math.acos(dot) * 180 / Math.PI;
      if (angDeg >= 14) {
        bendsChecked++;
        var isRight = cross > 0;
        var sx = toSX(b.x, b.y), sy = toSY(b.x, b.y);
        if (sx < -40 || sx > cw + 40 || sy < -40 || sy > ch + 40) {
          if (bendsChecked >= 3) return;
          continue;
        }
        var distLabel = formatDist(distAcc);
        ctx.save();
        ctx.font = '700 10px ' + FONT_STACK;
        var tw = ctx.measureText(distLabel).width;
        var lw = tw + 28, lh = 20;
        var lx = clamp(sx + 10, 8, Math.max(8, cw - lw - 8));
        var ly = clamp(sy - lh / 2, 38, Math.max(38, ch - 84));
        drawPill(ctx, lx, ly, lw, lh, 10, alphaColor(c.panel, 0.9) || c.panel, c.route, 1.2);
        /* Crisp inline canvas turn arrow glyph (zero OS emoji) */
        ctx.strokeStyle = c.route;
        ctx.lineWidth = 1.9;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        var ax0 = lx + 10, ay0 = ly + 13.5;
        var dir = isRight ? 1 : -1;
        ctx.beginPath();
        ctx.moveTo(ax0 - dir * 1.5, ay0);
        ctx.lineTo(ax0 - dir * 1.5, ay0 - 4.5);
        ctx.lineTo(ax0 + dir * 4.5, ay0 - 4.5);
        ctx.stroke();
        ctx.beginPath();
        ctx.moveTo(ax0 + dir * 2, ay0 - 7.5);
        ctx.lineTo(ax0 + dir * 4.8, ay0 - 4.5);
        ctx.lineTo(ax0 + dir * 2, ay0 - 1.5);
        ctx.stroke();
        ctx.fillStyle = c.text;
        ctx.textAlign = 'left';
        ctx.textBaseline = 'middle';
        ctx.fillText(distLabel, lx + 20, ly + lh / 2 + 0.5);
        ctx.restore();
        return;
      }
    }
  }

  function drawDepartureMarker(ctx, x, y, cw, ch, c, label) {
    if (x < -40 || x > cw + 40 || y < -40 || y > ch + 40) return;
    ctx.save();
    ctx.beginPath();
    ctx.arc(x, y, 11, 0, Math.PI * 2);
    ctx.fillStyle = alphaColor(c.panel, 0.94) || c.panel;
    ctx.fill();
    ctx.lineWidth = 2.5;
    ctx.strokeStyle = c.border;
    ctx.stroke();

    ctx.beginPath();
    ctx.arc(x, y, 4.5, 0, Math.PI * 2);
    ctx.fillStyle = c.ok;
    ctx.fill();

    ctx.font = '900 9.5px ' + FONT_STACK;
    var tw = ctx.measureText(label).width;
    var lw = tw + 12, lh = 16;
    var lx = clamp(x - lw / 2, 6, Math.max(6, cw - lw - 6));
    var ly = y + 14;
    if (ly + lh > ch - 30) ly = y - 14 - lh;
    drawPill(ctx, lx, ly, lw, lh, 8, alphaColor(c.panel, 0.92) || c.panel, c.border, 1.5);
    ctx.fillStyle = c.text;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(label, lx + lw / 2, ly + lh / 2 + 0.5);
    ctx.restore();
  }

  function drawRunway(ctx, x, y, rotRad, scale, cw, ch, c, label, airport) {
    /* Strictly aligned along true world +X (0 deg) — NO -0.35 skew! */
    ctx.save();
    ctx.translate(x, y);
    ctx.rotate(rotRad);

    var rwyLen = clamp(68, 52, 86);
    var rwyHalf = rwyLen / 2;
    var rwyW = 24;
    var beamLen = clamp(2500 * scale, 64, 240);

    /* Extended approach centerline beam along -X */
    ctx.save();
    ctx.strokeStyle = alphaColor(c.route, 0.55) || c.route;
    ctx.lineWidth = 2;
    ctx.setLineDash([8, 6]);
    ctx.beginPath();
    ctx.moveTo(-rwyHalf - 4, 0);
    ctx.lineTo(-rwyHalf - beamLen, 0);
    ctx.stroke();
    ctx.setLineDash([]);
    /* Soft localizer fan cone */
    ctx.fillStyle = alphaColor(c.route, 0.1) || 'transparent';
    ctx.beginPath();
    ctx.moveTo(-rwyHalf, 0);
    ctx.lineTo(-rwyHalf - beamLen, -beamLen * 0.085);
    ctx.lineTo(-rwyHalf - beamLen, beamLen * 0.085);
    ctx.closePath();
    ctx.fill();
    ctx.restore();

    /* Runway glow & asphalt slab */
    ctx.fillStyle = alphaColor(c.accent, 0.16) || 'transparent';
    ctx.fillRect(-rwyHalf - 4, -rwyW / 2 - 4, rwyLen + 8, rwyW + 8);
    ctx.fillStyle = '#0D1726';
    ctx.strokeStyle = c.route;
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.rect(-rwyHalf, -rwyW / 2, rwyLen, rwyW);
    ctx.fill();
    ctx.stroke();

    /* Threshold piano-key bars at both ends */
    ctx.fillStyle = '#EAF4FF';
    for (var pk = -3; pk <= 3; pk++) {
      if (pk === 0) continue;
      var py = pk * 2.8 - 0.8;
      ctx.fillRect(-rwyHalf + 2.5, py, 5.5, 1.5);
      ctx.fillRect(rwyHalf - 8, py, 5.5, 1.5);
    }

    /* Dashed centerline */
    ctx.strokeStyle = '#EAF4FF';
    ctx.lineWidth = 1.4;
    ctx.setLineDash([5, 4]);
    ctx.beginPath();
    ctx.moveTo(-rwyHalf + 11, 0);
    ctx.lineTo(rwyHalf - 11, 0);
    ctx.stroke();
    ctx.setLineDash([]);

    /* Glowing touchdown zone reticle near approach end (-X) */
    ctx.strokeStyle = c.ok;
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.arc(-rwyHalf + 15, 0, 5.5, 0, Math.PI * 2);
    ctx.stroke();

    /* Runway number (09 along +X) */
    ctx.save();
    ctx.translate(rwyHalf - 17, 0);
    ctx.rotate(Math.PI / 2);
    ctx.fillStyle = 'rgba(234, 244, 255, 0.92)';
    ctx.font = '800 7.5px ' + FONT_STACK;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText('09', 0, 0);
    ctx.restore();
    ctx.restore();

    /* Label pill (upright canvas coordinates) */
    var text = airport ? (label + ' · ' + airport) : label;
    ctx.font = '700 10.5px ' + FONT_STACK;
    var tw = ctx.measureText(text).width;
    var lw = tw + 18, lh = 20;
    var lx = clamp(x - lw / 2, 6, Math.max(6, cw - lw - 6));
    var ly = y + 20;
    if (ly + lh > ch - 68) ly = y - 20 - lh;
    if (ly < 36) ly = y + 20;
    drawPill(ctx, lx, ly, lw, lh, 10, alphaColor(c.panel, 0.92) || c.panel, c.route, 1.3);
    ctx.fillStyle = c.text;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'middle';
    ctx.fillText(text, lx + 9, ly + lh / 2 + 0.5);
  }

  function drawThreat(ctx, threat, acx, acy, headingDeg, rotRad, scale, cw, ch, c) {
    var rel = toNum(threat.rel_bearing_deg) || 0;
    var ang = headingDeg * Math.PI / 180 + rotRad + rel * Math.PI / 180;
    var distM = Math.max(0, toNum(threat.dist_m) || 0);
    var maxR = Math.max(80, Math.max(cw, ch) * 0.44);
    var distPx = clamp(distM * scale, 42, maxR);
    var tx = acx + Math.cos(ang) * distPx;
    var ty = acy + Math.sin(ang) * distPx;
    var margin = 38;
    tx = clamp(tx, margin, Math.max(margin, cw - margin));
    ty = clamp(ty, Math.max(margin, 54), Math.max(margin, ch - margin));

    var kind = normalizeThreatKind(threat.kind);
    var fast = kind === 'FastType1' || kind === 'FastType5';
    var col = kind === 'Birds' ? c.warn : (fast ? c.crit : c.warn);
    var pulse = (Math.sin(performance.now() / 260) + 1) / 2;

    ctx.save();
    /* dashed bearing line */
    ctx.strokeStyle = alphaColor(col, 0.55) || col;
    ctx.lineWidth = 2;
    ctx.setLineDash([4, 6]);
    ctx.beginPath();
    ctx.moveTo(acx, acy);
    ctx.lineTo(tx, ty);
    ctx.stroke();
    ctx.setLineDash([]);

    /* radar pulse rings */
    for (var i = 0; i < 2; i++) {
      var ph = (pulse + i * 0.5) % 1;
      ctx.beginPath();
      ctx.arc(tx, ty, 12 + ph * 20, 0, Math.PI * 2);
      ctx.strokeStyle = alphaColor(col, 0.55 * (1 - ph)) || col;
      ctx.lineWidth = 2.5;
      ctx.stroke();
    }
    /* core */
    ctx.beginPath();
    ctx.arc(tx, ty, 10, 0, Math.PI * 2);
    ctx.fillStyle = col;
    ctx.fill();
    ctx.strokeStyle = c.border;
    ctx.lineWidth = 2.5;
    ctx.stroke();
    ctx.fillStyle = contrastColor(col);
    ctx.font = '900 14px ' + FONT_STACK;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText('!', tx, ty + 0.5);

    /* label */
    var delta = toNum(threat.delta_alt_m) || 0;
    var deltaTxt;
    if (delta > 15) deltaTxt = t('map.above') + ' ' + Math.round(Math.abs(delta)) + ' m';
    else if (delta < -15) deltaTxt = t('map.below') + ' ' + Math.round(Math.abs(delta)) + ' m';
    else deltaTxt = t('map.sameAlt');
    var label = t('map.threat') + ' ' + t('threat.' + kind) + ' · ' + formatDist(distM) + ' · ' + deltaTxt;
    ctx.font = '800 11px ' + FONT_STACK;
    var tw = ctx.measureText(label).width;
    var lw = tw + 18, lh = 22;
    var lx = clamp(tx - lw / 2, 6, Math.max(6, cw - lw - 6));
    /* Put the label on the far side of the threat marker, away from aircraft. */
    var ly;
    if (ty >= acy) {
      ly = ty + 26;
      if (ly + lh > ch - 6) ly = ty - 24 - lh;
    } else {
      ly = ty - 24 - lh;
      if (ly < 6) ly = ty + 26;
    }
    drawPill(ctx, lx, ly, lw, lh, 11, alphaColor(c.panel, 0.96) || c.panel, col, 2.2);
    ctx.fillStyle = c.text;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'middle';
    ctx.fillText(label, lx + 9, ly + lh / 2 + 0.5);
    ctx.restore();
  }

  function drawScaleBar(ctx, cw, ch, scale, c, bottomOffset) {
    var targetM = 84 / scale;
    var nice = [100, 200, 500, 1000, 2000, 5000, 10000, 20000, 50000, 100000, 200000, 500000];
    var m = nice[nice.length - 1];
    for (var i = 0; i < nice.length; i++) {
      if (nice[i] >= targetM * 0.55) { m = nice[i]; break; }
    }
    var px = clamp(m * scale, 26, 120);
    var x = 12, y = ch - 14 - (bottomOffset || 0);
    ctx.save();
    ctx.lineCap = 'round';
    ctx.strokeStyle = alphaColor(c.panel, 0.84) || c.panel;
    ctx.lineWidth = 4.5;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + px, y);
    ctx.stroke();
    ctx.strokeStyle = c.route;
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.moveTo(x, y - 3.5); ctx.lineTo(x, y + 3.5);
    ctx.moveTo(x + px, y - 3.5); ctx.lineTo(x + px, y + 3.5);
    ctx.moveTo(x, y); ctx.lineTo(x + px, y);
    ctx.stroke();
    var label = formatDist(m);
    ctx.font = '700 9.5px ' + FONT_STACK;
    var tw = ctx.measureText(label).width;
    drawPill(ctx, x - 3, y - 22, tw + 12, 16, 8, alphaColor(c.panel, 0.86) || c.panel, alphaColor(c.border, 0.9), 1);
    ctx.fillStyle = c.text;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'middle';
    ctx.fillText(label, x + 3, y - 13.5);
    ctx.restore();
  }

  function drawHeadingTape(ctx, cw, headingDeg, c, apHeadingDeg) {
    var tapeH = 30;
    var hdg = ((headingDeg % 360) + 360) % 360;
    var pxPerDeg = clamp(cw / 150, 2.2, 3.8);
    var cardinals = { 0: 'N', 90: 'E', 180: 'S', 270: 'W' };

    ctx.save();
    /* Frosted translucent strip across top */
    ctx.fillStyle = alphaColor(c.panel, 0.82) || c.panel;
    ctx.fillRect(0, 0, cw, tapeH);
    ctx.strokeStyle = alphaColor(c.border, 0.8) || c.border;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, tapeH - 0.5);
    ctx.lineTo(cw, tapeH - 0.5);
    ctx.stroke();

    ctx.beginPath();
    ctx.rect(6, 0, Math.max(10, cw - 12), tapeH);
    ctx.clip();

    var centerX = cw / 2;
    var halfSpan = Math.ceil((cw / 2) / pxPerDeg / 10) * 10 + 10;
    var baseDeg = Math.round(hdg / 10) * 10;
    ctx.font = '700 10px ' + FONT_STACK;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';

    for (var d = baseDeg - halfSpan; d <= baseDeg + halfSpan; d += 10) {
      var diff = d - hdg;
      var x = centerX + diff * pxPerDeg;
      if (x < 4 || x > cw - 4) continue;
      var deg360 = ((d % 360) + 360) % 360;
      var isMajor = deg360 % 30 === 0;
      ctx.strokeStyle = alphaColor(c.textSecondary, isMajor ? 0.88 : 0.4) || c.textSecondary;
      ctx.lineWidth = isMajor ? 1.5 : 1;
      ctx.beginPath();
      ctx.moveTo(x, tapeH - 1);
      ctx.lineTo(x, tapeH - (isMajor ? 8 : 4.5));
      ctx.stroke();
      if (isMajor && Math.abs(x - centerX) > 26) {
        var lbl = cardinals[deg360] || (deg360 < 100 ? '0' + deg360 : String(deg360));
        ctx.fillStyle = cardinals[deg360] ? c.accent : c.textSecondary;
        ctx.fillText(lbl, x, 6);
      }
    }

    /* Cyan AP Heading Bug marker when telemetry.ap_heading is present */
    if (isFiniteNum(apHeadingDeg)) {
      var apDiff = ((apHeadingDeg - hdg + 540) % 360) - 180;
      var rawBugX = centerX + apDiff * pxPerDeg;
      var bugX = clamp(rawBugX, 14, cw - 14);
      var bugCol = '#22D3EE';
      ctx.fillStyle = 'rgba(34, 211, 238, 0.22)';
      ctx.strokeStyle = bugCol;
      ctx.lineWidth = 1.6;
      ctx.beginPath();
      ctx.moveTo(bugX - 7, tapeH - 1);
      ctx.lineTo(bugX - 7, tapeH - 9);
      ctx.lineTo(bugX - 3, tapeH - 9);
      ctx.lineTo(bugX, tapeH - 5);
      ctx.lineTo(bugX + 3, tapeH - 9);
      ctx.lineTo(bugX + 7, tapeH - 9);
      ctx.lineTo(bugX + 7, tapeH - 1);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    }
    ctx.restore();

    /* Current heading readout box */
    var r = Math.round(hdg) % 360;
    var rTxt = (r < 10 ? '00' : (r < 100 ? '0' : '')) + r + '°';
    drawPill(ctx, centerX - 24, 3, 48, 20, 6, c.accent, alphaColor('#EAF4FF', 0.45), 1);
    ctx.fillStyle = contrastColor(c.accent);
    ctx.font = '800 11px ' + FONT_STACK;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(rTxt, centerX, 13.5);

    ctx.beginPath();
    ctx.moveTo(centerX - 4.5, tapeH - 1.5);
    ctx.lineTo(centerX + 4.5, tapeH - 1.5);
    ctx.lineTo(centerX, tapeH + 5);
    ctx.closePath();
    ctx.fillStyle = c.accent;
    ctx.fill();

    /* Small AP HDG readout chip at left edge of heading tape */
    if (isFiniteNum(apHeadingDeg)) {
      var apR = ((Math.round(apHeadingDeg) % 360) + 360) % 360;
      var apTxt = 'AP ' + (apR < 10 ? '00' : (apR < 100 ? '0' : '')) + apR + '°';
      ctx.font = '700 9px ' + FONT_STACK;
      var apw = ctx.measureText(apTxt).width + 10;
      drawPill(ctx, 8, 6, apw, 17, 5, 'rgba(34, 211, 238, 0.16)', '#22D3EE', 1);
      ctx.fillStyle = '#22D3EE';
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillText(apTxt, 13, 14.5);
    }
  }

  /* Embedded live vertical profile strip overlaid at bottom of Track-Up map (~52px) */
  function drawVerticalProfileStrip(ctx, cw, ch, vm, map, tel, ext, ac, destX, c) {
    var stripH = 54;
    var padX = 12;
    var px0 = padX;
    var px1 = cw - padX;
    var pw = Math.max(80, px1 - px0);
    var py0 = ch - stripH;
    var innerTop = py0 + 10;
    var innerBot = ch - 10;
    var innerH = Math.max(20, innerBot - innerTop);

    var nav = vm.nav && typeof vm.nav === 'object' ? vm.nav : {};
    var remKm = toNum(nav.rem_km);
    var totalDistM = remKm !== null ? Math.max(remKm * 1000, 1500) : Math.max(destX - ac.x, 1500);
    var curAlt = tel ? (toNum(tel.alt_m) || 0) : 0;
    var vsMps = tel ? (toNum(tel.vs_mps) || 0) : 0;
    var spdMps = tel ? Math.max(0, toNum(tel.speed_mps) || 0) : 0;
    var ridgeX = toNum(map.ridge_x);
    var ridgeAlt = toNum(map.ridge_alt);
    var apAlt = ext.apAltitude;

    var maxAlt = Math.max(curAlt, 600);
    if (ridgeAlt !== null) maxAlt = Math.max(maxAlt, ridgeAlt + 280);
    if (apAlt !== null) maxAlt = Math.max(maxAlt, apAlt + 120);
    maxAlt *= 1.12;

    function toPX(dFromAc) { return px0 + clamp(dFromAc / totalDistM, 0, 1) * pw; }
    function toPY(altM) { return innerBot - clamp(altM / maxAlt, 0, 1) * innerH; }

    ctx.save();
    /* Frosted dark translucent panel */
    ctx.fillStyle = alphaColor(c.panel, 0.84) || c.panel;
    ctx.fillRect(0, py0, cw, stripH);
    ctx.strokeStyle = alphaColor(c.border, 0.85) || c.border;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, py0 + 0.5);
    ctx.lineTo(cw, py0 + 0.5);
    ctx.stroke();

    /* Subtle mid horizontal reference */
    ctx.strokeStyle = alphaColor(c.mapGrid, 0.45) || c.mapGrid;
    ctx.setLineDash([3, 4]);
    ctx.beginPath();
    ctx.moveTo(px0, toPY(maxAlt * 0.5));
    ctx.lineTo(px1, toPY(maxAlt * 0.5));
    ctx.stroke();
    ctx.setLineDash([]);

    /* Destination 4 deg glideslope line */
    var gsTan = Math.tan(4 * Math.PI / 180);
    var gsStartDist = Math.min(totalDistM, maxAlt / gsTan);
    ctx.strokeStyle = alphaColor(c.ok, 0.65) || c.ok;
    ctx.lineWidth = 1.4;
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(toPX(totalDistM - gsStartDist), toPY(gsStartDist * gsTan));
    ctx.lineTo(toPX(totalDistM), toPY(0));
    ctx.stroke();
    ctx.setLineDash([]);

    /* Forward ridge terrain silhouette + clearance safety line (ridge_alt + 150 m) */
    if (ridgeX !== null && ridgeAlt !== null) {
      var dRidge = ridgeX - ac.x;
      if (dRidge > -400 && dRidge <= totalDistM * 1.05) {
        var rx = toPX(dRidge);
        var ry = toPY(ridgeAlt);
        var halfW = clamp(pw * 0.085, 16, 36);
        var clearOk = curAlt >= ridgeAlt + 150;
        var critLow = curAlt < ridgeAlt;
        var rCol = critLow ? c.crit : (clearOk ? c.textSecondary : c.warn);

        ctx.beginPath();
        ctx.moveTo(Math.max(px0, rx - halfW), innerBot);
        ctx.quadraticCurveTo(rx - halfW * 0.35, ry, rx, ry);
        ctx.quadraticCurveTo(rx + halfW * 0.35, ry, Math.min(px1, rx + halfW), innerBot);
        ctx.closePath();
        ctx.fillStyle = alphaColor(critLow ? c.crit : (clearOk ? c.mapGrid : c.warn), critLow ? 0.38 : 0.28) || 'transparent';
        ctx.fill();
        ctx.strokeStyle = rCol;
        ctx.lineWidth = 1.5;
        ctx.stroke();

        /* Clearance safety line (+150 m) */
        var sy = toPY(ridgeAlt + 150);
        ctx.strokeStyle = alphaColor(critLow ? c.crit : c.warn, 0.8) || c.warn;
        ctx.lineWidth = 1.1;
        ctx.setLineDash([3, 3]);
        ctx.beginPath();
        ctx.moveTo(Math.max(px0, rx - halfW), sy);
        ctx.lineTo(Math.min(px1, rx + halfW), sy);
        ctx.stroke();
        ctx.setLineDash([]);
      }
    }

    /* AP target altitude dashed cyan line */
    if (apAlt !== null && apAlt > 0) {
      var apY = toPY(apAlt);
      ctx.strokeStyle = 'rgba(34, 211, 238, 0.85)';
      ctx.lineWidth = 1.2;
      ctx.setLineDash([5, 4]);
      ctx.beginPath();
      ctx.moveTo(px0, apY);
      ctx.lineTo(px1, apY);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = '#22D3EE';
      ctx.font = '700 8.5px ' + FONT_STACK;
      ctx.textAlign = 'right';
      ctx.textBaseline = 'bottom';
      ctx.fillText('AP ' + fmtInt(apAlt) + 'm', px1 - 2, Math.max(innerTop + 7, apY - 1));
    }

    /* Baseline terrain line + DEST marker */
    ctx.strokeStyle = alphaColor(c.border, 0.9) || c.border;
    ctx.lineWidth = 1.2;
    ctx.beginPath();
    ctx.moveTo(px0, innerBot);
    ctx.lineTo(px1, innerBot);
    ctx.stroke();
    ctx.fillStyle = c.ok;
    ctx.fillRect(px1 - 10, innerBot - 2.5, 10, 3);

    /* 20-second projected altitude trend line from vs_mps */
    var acX = toPX(0);
    var acY = toPY(curAlt);
    var projDist = Math.max(spdMps * 20, totalDistM * 0.14);
    var projAlt = Math.max(0, curAlt + vsMps * 20);
    ctx.strokeStyle = c.accent;
    ctx.lineWidth = 1.5;
    ctx.setLineDash([4, 3]);
    ctx.beginPath();
    ctx.moveTo(acX, acY);
    ctx.lineTo(toPX(projDist), toPY(projAlt));
    ctx.stroke();
    ctx.setLineDash([]);

    /* Ownship dot */
    ctx.beginPath();
    ctx.arc(acX + 2, acY, 5.5, 0, Math.PI * 2);
    ctx.fillStyle = alphaColor(c.accent, 0.28) || 'transparent';
    ctx.fill();
    ctx.beginPath();
    ctx.arc(acX + 2, acY, 3, 0, Math.PI * 2);
    ctx.fillStyle = c.accent;
    ctx.fill();

    /* Corner labels */
    ctx.fillStyle = c.textSecondary;
    ctx.font = '700 8.5px ' + FONT_STACK;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'top';
    ctx.fillText(fmtInt(curAlt) + 'm', px0 + 8, py0 + 2);
    ctx.textAlign = 'right';
    ctx.fillText(remKm !== null ? remKm.toFixed(1) + ' km' : 'DEST', px1, innerBot - 10);
    ctx.restore();
  }

  /* Range rings centered on ownship in Track-Up mode */
  function drawRangeRings(ctx, axs, ays, scale, rangeM, cw, ch, c) {
    var rings = rangeM <= 3000 ? [1000, 2000] : (rangeM <= 6000 ? [1000, 2000, 4000] : [2000, 4000, 8000]);
    ctx.save();
    for (var i = 0; i < rings.length; i++) {
      var rPx = rings[i] * scale;
      if (rPx < 24 || rPx > Math.max(cw, ch) * 1.15) continue;
      ctx.beginPath();
      ctx.arc(axs, ays, rPx, 0, Math.PI * 2);
      ctx.strokeStyle = alphaColor(c.route, i === rings.length - 1 ? 0.22 : 0.16) || c.mapGrid;
      ctx.lineWidth = 1;
      ctx.setLineDash([4, 6]);
      ctx.stroke();
      ctx.setLineDash([]);
      var ly = ays - rPx;
      if (ly > 36 && ly < ch - 60) {
        var lbl = (rings[i] / 1000) + ' km';
        ctx.font = '700 8.5px ' + FONT_STACK;
        ctx.fillStyle = alphaColor(c.textSecondary, 0.78) || c.textSecondary;
        ctx.textAlign = 'center';
        ctx.textBaseline = 'bottom';
        ctx.fillText(lbl, axs, ly - 2);
      }
    }
    ctx.restore();
  }

  /* Ownship digital-twin vector marker with smooth roll tilt, asymmetric wing perspective, contrails, and wing-ice glow */
  function drawOwnship(ctx, axs, ays, screenAngle, rollDeg, iceL, iceR, tSec, c, isTrack) {
    var rollClamped = clamp(isFiniteNum(rollDeg) ? rollDeg : 0, -28, 28);
    var rollRad = rollClamped * Math.PI / 180;
    var wingScale = Math.max(0.76, Math.cos(rollRad * 0.9));
    var bankSin = Math.sin(rollRad);

    ctx.save();
    ctx.translate(axs, ays);
    ctx.rotate(screenAngle);

    /* Dual-engine contrail / wake ribbons trailing aft (-X local) */
    var trailLen = isTrack ? 68 : 34;
    for (var s = -1; s <= 1; s += 2) {
      var ey = s * 7.5 * wingScale;
      var exShift = -s * bankSin * 2.5;
      var grad = ctx.createLinearGradient(-6 + exShift, ey, -trailLen, ey);
      grad.addColorStop(0, alphaColor(c.route, 0.42) || 'transparent');
      grad.addColorStop(1, 'rgba(34, 211, 238, 0)');
      ctx.strokeStyle = grad;
      ctx.lineWidth = 2.6;
      ctx.beginPath();
      ctx.moveTo(-6 + exShift, ey);
      ctx.lineTo(-trailLen, ey + Math.sin(tSec * 5 + s) * 1.2);
      ctx.stroke();
    }

    /* Ownship beacon pulse ring */
    var ringR = 23 + 3 * Math.sin(tSec * 3.8);
    ctx.beginPath();
    ctx.arc(0, 0, ringR, 0, Math.PI * 2);
    ctx.strokeStyle = alphaColor(c.accent, 0.36) || c.accent;
    ctx.lineWidth = 1.4;
    ctx.stroke();

    /* Subtle bank perspective: asymmetric wing sweep/shift from sin(rollRad) + foreshortening */
    ctx.save();
    ctx.transform(1, 0, -bankSin * 0.24, wingScale, 0, bankSin * 1.8);

    /* Wing icing edge glow: left wing (-Y local), right wing (+Y local) */
    if (iceL > 0.05) {
      var il = clamp(iceL, 0.15, 1);
      ctx.strokeStyle = 'rgba(125, 211, 252, ' + (0.45 + il * 0.5).toFixed(2) + ')';
      ctx.lineWidth = 3.5 + il * 3;
      ctx.beginPath();
      ctx.moveTo(8, -2);
      ctx.lineTo(-10, -24);
      ctx.stroke();
    }
    if (iceR > 0.05) {
      var ir = clamp(iceR, 0.15, 1);
      ctx.strokeStyle = 'rgba(125, 211, 252, ' + (0.45 + ir * 0.5).toFixed(2) + ')';
      ctx.lineWidth = 3.5 + ir * 3;
      ctx.beginPath();
      ctx.moveTo(8, 2);
      ctx.lineTo(-10, 24);
      ctx.stroke();
    }

    var iconId = currentAircraftIcon();
    var img = getAircraftImage(iconId, c);
    if (img && img.complete && img.naturalWidth > 0) {
      ctx.drawImage(img, -25, -25, 50, 50);
    } else {
      ctx.beginPath();
      ctx.moveTo(22, 0);
      ctx.lineTo(-16, -15);
      ctx.lineTo(-7, 0);
      ctx.lineTo(-16, 15);
      ctx.closePath();
      ctx.fillStyle = c.accent;
      ctx.fill();
      ctx.strokeStyle = '#EAF4FF';
      ctx.lineWidth = 1.6;
      ctx.stroke();
    }
    ctx.restore();
    ctx.restore();
  }

  /* Shared P0/P1 critical alert banner overlay (used by both SVS and 2.5D map) */
  function drawCriticalAlertBanner(ctx, cw, yCenter, vm, maxW, centerX, leftX) {
    var alerts = Array.isArray(vm.active_alerts) ? vm.active_alerts : [];
    var critAlert = null;
    for (var ai = 0; ai < alerts.length; ai++) {
      var a = alerts[ai];
      if (a && (a.severity === 'P0Critical' || a.severity === 'P1High')) { critAlert = a; break; }
    }
    if (!critAlert) return;
    var isP0 = critAlert.severity === 'P0Critical';
    var aCol = isP0 ? '#FB7185' : '#F59E0B';
    var aBg = isP0 ? '#3F0E19' : '#3B2504';
    var aTxt = String(critAlert.label || critAlert.key || '');
    ctx.save();
    ctx.font = '800 10.5px ' + FONT_STACK;
    var limitW = Math.max(64, maxW || (cw - 120));
    var aw = clamp(ctx.measureText(aTxt).width + 20, 64, limitW);
    var lx = centerX !== undefined
      ? clamp(centerX - aw / 2, 8, Math.max(8, cw - aw - 8))
      : clamp(leftX !== undefined ? leftX : 8, 8, Math.max(8, cw - aw - 8));
    var ly = yCenter - 11;
    drawPill(ctx, lx, ly, aw, 22, 11, alphaColor(aBg, 0.92), aCol, 1.4);
    ctx.beginPath();
    ctx.rect(lx + 8, ly, Math.max(10, aw - 16), 22);
    ctx.clip();
    ctx.fillStyle = isP0 ? '#FECDD3' : '#FDE68A';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(aTxt, lx + aw / 2, yCenter + 0.5);
    ctx.restore();
  }

  /* ======================================================================
   * 13b. First-Person 3D Synthetic Vision Approach Instrument (3D进近)
   * Pure Canvas 2D real-time 3D perspective (60fps, zero WebGL risk).
   * Dynamically scales instrumentation by config.tier (minimal/standard/detailed).
   * ====================================================================== */

  function drawSvsApproach(ctx, cw, ch, tSec, dt, vm, map, nav, tel, ext, ac, destX, route, hasWaypoints, c, isNight) {
    var cfg = effectiveConfig();
    var tier = cfg.tier || 'standard';
    var isDetailed = tier === 'detailed';
    var isStandardPlus = tier === 'standard' || isDetailed;

    var curAlt = tel ? Math.max(0, toNum(tel.alt_m) || 0) : 0;
    var spdMps = tel ? Math.max(0, toNum(tel.speed_mps) || 0) : 0;
    var spdKmh = spdMps * 3.6;
    var vsMps = tel ? (toNum(tel.vs_mps) || 0) : 0;
    var remKm = toNum(nav.rem_km);
    var distToRwyM = remKm !== null ? Math.max(0, remKm * 1000) : Math.max(0, destX - ac.x);
    var isRollout = distToRwyM <= 60 || vm.phase === 'Landed';
    var pitchDeg = clamp(mapAnim.ac.pitch || 0, -28, 28);
    var rollDeg = clamp(mapAnim.ac.roll || 0, -45, 45);
    var rollRad = -rollDeg * Math.PI / 180; // tilt horizon opposite aircraft bank

    var cx = cw / 2;
    var cy = ch * 0.50;
    var fov = Math.max(cw * 0.72, 260);
    var pitchPxPerDeg = clamp(ch / 56, 3.6, 7.2);
    var horizonY = pitchDeg * pitchPxPerDeg;
    var cosB = Math.cos(rollRad), sinB = Math.sin(rollRad);

    /* Helper: project camera-space (x=right, y=up, z=forward) to screen (sx, sy) */
    function project3D(x, y, z) {
      if (z < 12) return null;
      var rx = x * fov / z;
      var ry = -y * fov / z + horizonY;
      return {
        x: cx + rx * cosB - ry * sinB,
        y: cy + rx * sinB + ry * cosB,
        s: fov / z
      };
    }

    /* Clip a 3D line segment to z >= 12 so the runway never vanishes during rollout */
    function projectSeg3D(x0, y0, z0, x1, y1, z1) {
      var zMin = 12;
      if (z0 < zMin && z1 < zMin) return null;
      if (z0 < zMin) {
        var f0 = (zMin - z0) / (z1 - z0);
        x0 = x0 + (x1 - x0) * f0; y0 = y0 + (y1 - y0) * f0; z0 = zMin;
      } else if (z1 < zMin) {
        var f1 = (zMin - z1) / (z0 - z1);
        x1 = x1 + (x0 - x1) * f1; y1 = y1 + (y0 - y1) * f1; z1 = zMin;
      }
      var p0 = project3D(x0, y0, z0);
      var p1 = project3D(x1, y1, z1);
      return (p0 && p1) ? [p0, p1] : null;
    }

    /* --- 1. Attitude sky & perspective ground backdrop (cached gradients) --- */
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(rollRad);
    var diag = Math.hypot(cw, ch) * 1.25;

    var gradKey = cw + '|' + ch + '|' + (isNight ? '1' : '0');
    if (mapAnim.svsGradKey !== gradKey || !mapAnim.svsGrads) {
      mapAnim.svsGradKey = gradKey;
      var sg = ctx.createLinearGradient(0, -diag * 0.55, 0, 0);
      if (isNight) {
        sg.addColorStop(0, '#020611');
        sg.addColorStop(0.7, '#061124');
        sg.addColorStop(1, '#0F2A47');
      } else {
        sg.addColorStop(0, '#040D1C');
        sg.addColorStop(0.62, '#0A223D');
        sg.addColorStop(1, '#164E75');
      }
      var gg = ctx.createLinearGradient(0, 0, 0, diag * 0.65);
      gg.addColorStop(0, '#091A2B');
      gg.addColorStop(0.35, '#071422');
      gg.addColorStop(1, '#040A14');
      mapAnim.svsGrads = { sky: sg, gnd: gg };
    }

    ctx.save();
    ctx.translate(0, horizonY);
    ctx.fillStyle = mapAnim.svsGrads.sky;
    ctx.fillRect(-diag, -diag, diag * 2, diag);
    ctx.fillStyle = mapAnim.svsGrads.gnd;
    ctx.fillRect(-diag, 0, diag * 2, diag);
    ctx.restore();

    /* Subtle night stars in sky hemisphere */
    for (var si = 0; si < NIGHT_STARS.length; si++) {
      var st = NIGHT_STARS[si];
      var sxStar = (st.x - 0.5) * cw * 1.3;
      var syStar = horizonY - st.y * ch * 0.65 - 12;
      ctx.fillStyle = 'rgba(226, 232, 240, ' + (st.a * (isNight ? 0.95 : 0.45)).toFixed(2) + ')';
      ctx.beginPath();
      ctx.arc(sxStar, syStar, st.r, 0, Math.PI * 2);
      ctx.fill();
    }

    /* Horizon glow line */
    ctx.strokeStyle = 'rgba(56, 189, 248, 0.72)';
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.moveTo(-diag, horizonY);
    ctx.lineTo(diag, horizonY);
    ctx.stroke();

    /* --- 2. Detailed Pitch Ladder (±10°, ±20°, ±5° ticks) --- */
    if (isDetailed) {
      ctx.strokeStyle = 'rgba(234, 244, 255, 0.55)';
      ctx.fillStyle = 'rgba(234, 244, 255, 0.78)';
      ctx.font = '700 9px ' + FONT_STACK;
      ctx.textBaseline = 'middle';
      var ladders = [-20, -10, -5, 5, 10, 20];
      for (var li = 0; li < ladders.length; li++) {
        var deg = ladders[li];
        var ly = horizonY - deg * pitchPxPerDeg;
        if (Math.abs(ly) > ch * 0.44) continue;
        var isMajor = Math.abs(deg) % 10 === 0;
        var hw = isMajor ? 46 : 22;
        var gap = 14;
        ctx.lineWidth = isMajor ? 1.4 : 1;
        ctx.setLineDash(deg < 0 ? [5, 3] : []);
        ctx.beginPath();
        ctx.moveTo(-hw, ly);
        ctx.lineTo(-gap, ly);
        ctx.moveTo(gap, ly);
        ctx.lineTo(hw, ly);
        ctx.stroke();
        ctx.setLineDash([]);
        if (isMajor) {
          var tick = deg > 0 ? 5 : -5;
          ctx.beginPath();
          ctx.moveTo(-hw, ly); ctx.lineTo(-hw, ly + tick);
          ctx.moveTo(hw, ly); ctx.lineTo(hw, ly + tick);
          ctx.stroke();
          var dTxt = (deg > 0 ? '+' : '') + deg;
          ctx.textAlign = 'right';
          ctx.fillText(dTxt, -hw - 4, ly);
          ctx.textAlign = 'left';
          ctx.fillText(dTxt, hw + 4, ly);
        }
      }
    }
    ctx.restore();

    /* --- 3. Moving 3D Perspective Ground Grid --- */
    var camH = Math.max(curAlt, 18);
    var gridSpacing = 450;
    var scrollZ = (tSec * Math.max(spdMps, 25)) % gridSpacing;
    ctx.save();
    ctx.strokeStyle = 'rgba(34, 211, 238, 0.2)';
    ctx.lineWidth = 1;
    /* Longitudinal ground rails */
    for (var gx = -5; gx <= 5; gx++) {
      var pNear = project3D(gx * 320, -camH, 120);
      var pFar = project3D(gx * 320, -camH, 5200);
      if (pNear && pFar) {
        ctx.beginPath();
        ctx.moveTo(pNear.x, pNear.y);
        ctx.lineTo(pFar.x, pFar.y);
        ctx.stroke();
      }
    }
    /* Cross-range ground lines rushing toward viewer */
    for (var gz = gridSpacing - scrollZ; gz < 5200; gz += gridSpacing) {
      if (gz < 80) continue;
      var pL = project3D(-1800, -camH, gz);
      var pR = project3D(1800, -camH, gz);
      if (pL && pR) {
        ctx.strokeStyle = 'rgba(34, 211, 238, ' + clamp(0.32 * (1 - gz / 5200), 0.05, 0.3).toFixed(2) + ')';
        ctx.beginPath();
        ctx.moveTo(pL.x, pL.y);
        ctx.lineTo(pR.x, pR.y);
        ctx.stroke();
      }
    }
    ctx.restore();

    /* --- 4. True signed cross-track deviation from waypoints + ideal 4 deg glideslope --- */
    var rawXtk = -ac.y;
    if (hasWaypoints && route && route.length >= 2) {
      var nearSeg = nearestOnPolyline(route, ac.x, ac.y);
      var sA = route[nearSeg.seg], sB = route[nearSeg.seg + 1];
      var sdx = sB.x - sA.x, sdy = sB.y - sA.y;
      var sLen = Math.hypot(sdx, sdy);
      if (sLen > 1) {
        var tx = sdx / sLen, ty = sdy / sLen;
        /* In world coords, +Y is right of +X, so cross(T, D) > 0 => aircraft right of track => runway offset LEFT (< 0) */
        rawXtk = -(tx * (ac.y - nearSeg.y) - ty * (ac.x - nearSeg.x));
      }
    }
    var rwyLatTarget = clamp(rawXtk, -1400, 1400);
    if (!mapAnim.svsLatInit) {
      mapAnim.svsLat = rwyLatTarget;
      mapAnim.svsLatInit = true;
    } else {
      mapAnim.svsLat += (rwyLatTarget - mapAnim.svsLat) * (1 - Math.exp(-dt * 4.5));
    }
    var rwyLat = mapAnim.svsLat;
    var gsTan = Math.tan(4 * Math.PI / 180);
    var actualSlopeDeg = Math.atan2(curAlt, Math.max(distToRwyM, 20)) * 180 / Math.PI;
    var slopeDeltaDeg = actualSlopeDeg - 4.0;

    /* --- 5. 3D Perspective Runway + Centerline + Touchdown Markers (down to z=0) --- */
    var rwyZ0 = clamp(distToRwyM, 0, 4800);
    var rwyZ1 = rwyZ0 + 950;
    var rwyHW = 62;
    var zClip0 = Math.max(rwyZ0, 12);
    var q0L = project3D(rwyLat - rwyHW, -camH, zClip0);
    var q0R = project3D(rwyLat + rwyHW, -camH, zClip0);
    var q1R = project3D(rwyLat + rwyHW, -camH, rwyZ1);
    var q1L = project3D(rwyLat - rwyHW, -camH, rwyZ1);
    if (q0L && q0R && q1R && q1L) {
      ctx.save();
      ctx.beginPath();
      ctx.moveTo(q0L.x, q0L.y);
      ctx.lineTo(q0R.x, q0R.y);
      ctx.lineTo(q1R.x, q1R.y);
      ctx.lineTo(q1L.x, q1L.y);
      ctx.closePath();
      ctx.fillStyle = 'rgba(15, 23, 42, 0.92)';
      ctx.fill();
      ctx.strokeStyle = '#38BDF8';
      ctx.lineWidth = 1.6;
      ctx.stroke();

      /* Edge lights */
      for (var elIdx = 0; elIdx <= 6; elIdx++) {
        var f = elIdx / 6;
        var ez = rwyZ0 + (rwyZ1 - rwyZ0) * f;
        if (ez < 12) continue;
        var eL = project3D(rwyLat - rwyHW - 5, -camH, ez);
        var eR = project3D(rwyLat + rwyHW + 5, -camH, ez);
        if (eL && eR) {
          var lCol = elIdx === 0 ? '#34D399' : '#EAF4FF';
          var lr = clamp(1.2 + 2.6 * eL.s, 1.3, 4);
          ctx.fillStyle = lCol;
          ctx.beginPath(); ctx.arc(eL.x, eL.y, lr, 0, Math.PI * 2); ctx.fill();
          ctx.beginPath(); ctx.arc(eR.x, eR.y, lr, 0, Math.PI * 2); ctx.fill();
        }
      }

      /* Centerline dashes */
      ctx.strokeStyle = '#EAF4FF';
      ctx.lineWidth = 1.5;
      for (var cl = 0; cl < 5; cl++) {
        var cz0 = rwyZ0 + 60 + cl * 170;
        var cz1 = cz0 + 85;
        var cSeg = projectSeg3D(rwyLat, -camH, cz0, rwyLat, -camH, cz1);
        if (cSeg) {
          ctx.beginPath(); ctx.moveTo(cSeg[0].x, cSeg[0].y); ctx.lineTo(cSeg[1].x, cSeg[1].y); ctx.stroke();
        }
      }

      /* Touchdown bars */
      if (rwyZ0 + 95 >= 12) {
        var tdL = project3D(rwyLat - rwyHW * 0.48, -camH, rwyZ0 + 95);
        var tdR = project3D(rwyLat + rwyHW * 0.48, -camH, rwyZ0 + 95);
        if (tdL && tdR) {
          ctx.strokeStyle = '#34D399';
          ctx.lineWidth = 2.6;
          ctx.beginPath(); ctx.moveTo(tdL.x, tdL.y); ctx.lineTo(tdR.x, tdR.y); ctx.stroke();
        }
      }
      ctx.restore();
    }

    /* --- 6. 4 Live PAPI Slope Lights (hidden during landing rollout) --- */
    if (isStandardPlus && !isRollout) {
      var whites = slopeDeltaDeg > 0.8 ? 4 : (slopeDeltaDeg > 0.3 ? 3 : (slopeDeltaDeg >= -0.3 ? 2 : (slopeDeltaDeg >= -0.8 ? 1 : 0)));
      var pBaseX = rwyLat - rwyHW - 38;
      var pZ = rwyZ0 + 18;
      var pBarL = project3D(pBaseX - 58, -camH + 2, pZ);
      var pBarR = project3D(pBaseX + 10, -camH + 2, pZ);
      if (pBarL && pBarR) {
        ctx.save();
        /* Draw 4 lights neatly spaced left-to-right (outermost to inner) */
        for (var pi = 0; pi < 4; pi++) {
          var isW = pi < whites;
          var pf = pi / 3;
          var plx = pBarL.x + (pBarR.x - pBarL.x) * pf;
          var ply = pBarL.y + (pBarR.y - pBarL.y) * pf;
          var pCol = isW ? '#F8FAFC' : '#FB7185';
          var pRad = clamp(3.6, 3.0, 5.2);
          ctx.beginPath();
          ctx.arc(plx, ply, pRad + 3, 0, Math.PI * 2);
          ctx.fillStyle = isW ? 'rgba(248, 250, 252, 0.25)' : 'rgba(251, 113, 133, 0.3)';
          ctx.fill();
          ctx.beginPath();
          ctx.arc(plx, ply, pRad, 0, Math.PI * 2);
          ctx.fillStyle = pCol;
          ctx.fill();
        }
        ctx.restore();
      }
    }

    /* --- 7. 5 Highway-in-the-Sky 3D Approach Tunnel Gates (hidden during rollout) --- */
    if (!isRollout) {
      var gateCount = 5;
      var gateW = 140;
      var gateH = 74;
      var prevCorners = null;
      var onTrack = Math.abs(slopeDeltaDeg) <= 1.2 && Math.abs(rwyLat) <= 180;
      var gateColor = onTrack ? '#22D3EE' : (Math.abs(slopeDeltaDeg) <= 2.4 ? '#F59E0B' : '#FB7185');
      for (var gi = gateCount; gi >= 1; gi--) {
        var gFrac = gi / (gateCount + 0.5);
        var gzDepth = clamp(rwyZ0 * gFrac, 60, 4400);
        if (gzDepth >= rwyZ0 + 95) continue;
        /* Unified vertical scale matching runway touchdown zone (y = -camH at z = rwyZ0 + 95) */
        var gIdealAlt = (rwyZ0 - gzDepth + 95) * gsTan;
        var gY = gIdealAlt - camH;
        var gX = rwyLat * (gzDepth / Math.max(rwyZ0, 1));
        var gTL = project3D(gX - gateW / 2, gY + gateH / 2, gzDepth);
        var gTR = project3D(gX + gateW / 2, gY + gateH / 2, gzDepth);
        var gBR = project3D(gX + gateW / 2, gY - gateH / 2, gzDepth);
        var gBL = project3D(gX - gateW / 2, gY - gateH / 2, gzDepth);
        if (!gTL || !gTR || !gBR || !gBL) continue;
        var alpha = clamp(0.88 - gi * 0.11 + 0.08 * Math.sin(tSec * 4 - gi), 0.25, 0.92);
        ctx.save();
        ctx.strokeStyle = alphaColor(gateColor, alpha) || gateColor;
        ctx.lineWidth = gi === 1 ? 2.2 : 1.4;
        ctx.fillStyle = alphaColor(gateColor, alpha * 0.09) || 'transparent';
        ctx.beginPath();
        ctx.moveTo(gTL.x, gTL.y);
        ctx.lineTo(gTR.x, gTR.y);
        ctx.lineTo(gBR.x, gBR.y);
        ctx.lineTo(gBL.x, gBL.y);
        ctx.closePath();
        ctx.fill();
        ctx.stroke();

        /* Connect tunnel guide rails between adjacent gates */
        if (prevCorners) {
          ctx.strokeStyle = alphaColor(gateColor, alpha * 0.35) || gateColor;
          ctx.lineWidth = 1;
          for (var ci = 0; ci < 4; ci++) {
            ctx.beginPath();
            ctx.moveTo(prevCorners[ci].x, prevCorners[ci].y);
            ctx.lineTo([gTL, gTR, gBR, gBL][ci].x, [gTL, gTR, gBR, gBL][ci].y);
            ctx.stroke();
          }
        }
        prevCorners = [gTL, gTR, gBR, gBL];
        ctx.restore();
      }
    }

    /* --- 8. Center Aircraft Waterline Reticle (-o-) --- */
    ctx.save();
    ctx.strokeStyle = '#34D399';
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(cx - 28, cy);
    ctx.lineTo(cx - 9, cy);
    ctx.arc(cx, cy, 5.5, Math.PI, 0, true);
    ctx.moveTo(cx + 9, cy);
    ctx.lineTo(cx + 28, cy);
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(cx, cy - 5.5);
    ctx.lineTo(cx, cy - 11);
    ctx.stroke();
    ctx.restore();

    /* --- 9. Standard & Detailed Left Airspeed Tape (shifted down to clear top overlays) --- */
    if (isStandardPlus) {
      var tapeW = 48;
      var tapeTop = 74;
      var tapeBot = ch - 46;
      var tapeH = Math.max(70, tapeBot - tapeTop);
      var tapeMid = tapeTop + tapeH / 2;
      var pxPerKmh = 1.15;

      ctx.save();
      ctx.fillStyle = alphaColor(c.panel, 0.72) || c.panel;
      ctx.fillRect(0, tapeTop, tapeW, tapeH);
      ctx.strokeStyle = alphaColor(c.border, 0.8) || c.border;
      ctx.lineWidth = 1;
      ctx.strokeRect(0.5, tapeTop + 0.5, tapeW - 1, tapeH - 1);

      ctx.save();
      ctx.beginPath();
      ctx.rect(0, tapeTop + 1, tapeW - 1, tapeH - 2);
      ctx.clip();

      /* Red stall danger zone (< 120 km/h) */
      var stallTopY = tapeMid - (120 - spdKmh) * pxPerKmh;
      if (stallTopY < tapeBot) {
        ctx.fillStyle = 'rgba(251, 113, 133, 0.42)';
        ctx.fillRect(tapeW - 7, Math.max(tapeTop, stallTopY), 6, tapeBot - Math.max(tapeTop, stallTopY));
      }

      /* Recommended approach speed marker in detailed mode (170 km/h) */
      if (isDetailed) {
        var refSpd = 170;
        var refY = tapeMid - (refSpd - spdKmh) * pxPerKmh;
        if (refY >= tapeTop && refY <= tapeBot) {
          ctx.fillStyle = '#34D399';
          ctx.beginPath();
          ctx.moveTo(tapeW - 1, refY);
          ctx.lineTo(tapeW - 9, refY - 4);
          ctx.lineTo(tapeW - 9, refY + 4);
          ctx.closePath();
          ctx.fill();
        }
      }

      ctx.font = '700 9px ' + FONT_STACK;
      ctx.textAlign = 'right';
      ctx.textBaseline = 'middle';
      var baseS = Math.floor(spdKmh / 20) * 20;
      for (var sv = baseS - 100; sv <= baseS + 100; sv += 20) {
        if (sv < 0) continue;
        var sy = tapeMid - (sv - spdKmh) * pxPerKmh;
        if (sy < tapeTop + 4 || sy > tapeBot - 4) continue;
        ctx.strokeStyle = alphaColor(c.textSecondary, 0.7) || c.textSecondary;
        ctx.beginPath();
        ctx.moveTo(tapeW - 1, sy);
        ctx.lineTo(tapeW - 7, sy);
        ctx.stroke();
        ctx.fillStyle = sv <= 120 ? '#FB7185' : c.textSecondary;
        ctx.fillText(String(sv), tapeW - 9, sy);
      }
      ctx.restore();

      /* Digital SPD readout box */
      drawPill(ctx, 2, tapeMid - 11, tapeW + 4, 22, 5, '#07111F', spdKmh <= 120 ? '#FB7185' : c.accent, 1.4);
      ctx.fillStyle = spdKmh <= 120 ? '#FB7185' : '#EAF4FF';
      ctx.font = '800 11px ' + FONT_STACK;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(String(Math.round(spdKmh)), (tapeW + 4) / 2 + 1, tapeMid + 0.5);
      ctx.fillStyle = c.textSecondary;
      ctx.font = '700 8px ' + FONT_STACK;
      ctx.fillText('km/h', tapeW / 2, tapeTop - 6);
      ctx.restore();

      /* --- 10. Right Vertical Scrolling Altitude Tape + VS Pointer + AP Bug --- */
      var altX = cw - tapeW;
      var pxPerM = 0.24;
      ctx.save();
      ctx.fillStyle = alphaColor(c.panel, 0.72) || c.panel;
      ctx.fillRect(altX, tapeTop, tapeW, tapeH);
      ctx.strokeStyle = alphaColor(c.border, 0.8) || c.border;
      ctx.lineWidth = 1;
      ctx.strokeRect(altX + 0.5, tapeTop + 0.5, tapeW - 1, tapeH - 1);

      ctx.save();
      ctx.beginPath();
      ctx.rect(altX + 1, tapeTop + 1, tapeW - 2, tapeH - 2);
      ctx.clip();

      ctx.font = '700 8.5px ' + FONT_STACK;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      var baseA = Math.floor(curAlt / 100) * 100;
      for (var av = baseA - 400; av <= baseA + 400; av += 100) {
        if (av < 0) continue;
        var ay = tapeMid - (av - curAlt) * pxPerM;
        if (ay < tapeTop + 4 || ay > tapeBot - 4) continue;
        ctx.strokeStyle = alphaColor(c.textSecondary, 0.7) || c.textSecondary;
        ctx.beginPath();
        ctx.moveTo(altX + 1, ay);
        ctx.lineTo(altX + 6, ay);
        ctx.stroke();
        ctx.fillStyle = c.textSecondary;
        ctx.fillText(String(av), altX + 8, ay);
      }

      /* AP target altitude bug in detailed mode */
      if (isDetailed && ext.apAltitude !== null) {
        var bugAY = clamp(tapeMid - (ext.apAltitude - curAlt) * pxPerM, tapeTop + 5, tapeBot - 5);
        ctx.fillStyle = '#22D3EE';
        ctx.beginPath();
        ctx.moveTo(altX, bugAY);
        ctx.lineTo(altX + 8, bugAY - 4);
        ctx.lineTo(altX + 8, bugAY + 4);
        ctx.closePath();
        ctx.fill();
      }
      ctx.restore();

      /* Digital ALT readout box */
      drawPill(ctx, altX - 4, tapeMid - 11, tapeW + 3, 22, 5, '#07111F', c.route, 1.4);
      ctx.fillStyle = '#EAF4FF';
      ctx.font = '800 10.5px ' + FONT_STACK;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(fmtInt(curAlt), altX + tapeW / 2 - 2, tapeMid + 0.5);

      /* VS pointer pill below altitude tape */
      var vsTxt = 'VS ' + (vsMps >= 0 ? '+' : '') + vsMps.toFixed(1);
      ctx.font = '700 8.5px ' + FONT_STACK;
      ctx.fillStyle = vsMps < -10 ? '#FB7185' : (vsMps < -6 ? '#F59E0B' : '#34D399');
      ctx.textAlign = 'right';
      ctx.fillText(vsTxt, cw - 4, tapeBot + 10);
      ctx.fillStyle = c.textSecondary;
      ctx.font = '700 8px ' + FONT_STACK;
      ctx.textAlign = 'center';
      ctx.fillText('m', altX + tapeW / 2, tapeTop - 6);
      ctx.restore();
    }

    /* --- 11. Low-Altitude (< 150 m) Dynamic FLARE Guidance in Detailed mode --- */
    if (isDetailed && curAlt > 0 && curAlt < 150) {
      var flareY = cy + 28 + 3 * Math.sin(tSec * 7);
      var fCol = curAlt < 45 ? '#34D399' : '#F59E0B';
      ctx.save();
      ctx.strokeStyle = fCol;
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(cx - 48, flareY - 4);
      ctx.lineTo(cx - 48, flareY + 4);
      ctx.lineTo(cx + 48, flareY + 4);
      ctx.lineTo(cx + 48, flareY - 4);
      ctx.stroke();
      drawPill(ctx, cx - 44, flareY + 8, 88, 19, 9, alphaColor('#07111F', 0.88), fCol, 1.4);
      ctx.fillStyle = fCol;
      ctx.font = '800 10px ' + FONT_STACK;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(t('svs.flare'), cx, flareY + 17.5);
      ctx.restore();
    } else if (isDetailed) {
      /* Precision glideslope & reference readout chip (left-aligned across from top-right switcher) */
      var slTxt = Math.abs(slopeDeltaDeg) <= 0.6 ? t('svs.onSlope')
        : (slopeDeltaDeg > 0 ? t('svs.high') + ' +' + slopeDeltaDeg.toFixed(1) + '°' : t('svs.low') + ' ' + slopeDeltaDeg.toFixed(1) + '°');
      var slCol = Math.abs(slopeDeltaDeg) <= 0.8 ? '#34D399' : (Math.abs(slopeDeltaDeg) <= 1.8 ? '#F59E0B' : '#FB7185');
      ctx.font = '700 9.5px ' + FONT_STACK;
      var slw = Math.min(ctx.measureText(slTxt).width + 16, Math.max(76, cw - 176));
      drawPill(ctx, 8, 36, slw, 19, 9, alphaColor('#07111F', 0.84), slCol, 1.2);
      ctx.fillStyle = slCol;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(slTxt, 8 + slw / 2, 45.5);
    }

    /* --- 12. P0/P1 Alert Banner (all tiers) --- */
    drawCriticalAlertBanner(ctx, cw, ch - 51, vm, cw - 120, cx);

    /* --- 13. Bottom Core Indicator Pills (gear / flaps / belts / AP) --- */
    var chk = vm.checklist && typeof vm.checklist === 'object' ? vm.checklist : {};
    var pills = [
      { key: 'gear', lbl: t('svs.gear') },
      { key: 'flaps', lbl: t('svs.flaps') },
      { key: 'belts', lbl: t('svs.belts') },
      { key: 'ap', lbl: t('svs.ap') }
    ];
    var pW = 52, pH = 18, pGap = 5;
    var rowW = pills.length * pW + (pills.length - 1) * pGap;
    var pxStart = cx - rowW / 2;
    var pyBar = ch - 28;
    for (var ki = 0; ki < pills.length; ki++) {
      var st = normalizeCheckStatus(chk[pills[ki].key]);
      var col = st === 'Ok' ? '#34D399' : (st === 'Warning' ? '#F59E0B' : (st === 'Critical' ? '#FB7185' : '#64748B'));
      var bx = pxStart + ki * (pW + pGap);
      drawPill(ctx, bx, pyBar, pW, pH, 9, alphaColor('#07111F', 0.85), col, 1.2);
      ctx.fillStyle = col;
      ctx.beginPath(); ctx.arc(bx + 8, pyBar + pH / 2, 2.8, 0, Math.PI * 2); ctx.fill();
      ctx.fillStyle = '#EAF4FF';
      ctx.font = '700 8.5px ' + FONT_STACK;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillText(pills[ki].lbl, bx + 14, pyBar + pH / 2 + 0.5);
    }

    /* --- 14. Top Heading Tape (with cyan AP heading bug) --- */
    drawHeadingTape(ctx, cw, ac.heading, c, ext.apHeading);
  }

  function drawPredictionCone(ctx, axs, ays, noseScreenAngle, lenPx, c) {
    ctx.save();
    ctx.translate(axs, ays);
    ctx.rotate(noseScreenAngle);

    var spread = 0.26;
    var grad = ctx.createRadialGradient(0, 0, 10, 0, 0, lenPx);
    grad.addColorStop(0, alphaColor(c.accent, 0.22) || 'transparent');
    grad.addColorStop(0.65, alphaColor(c.accent, 0.06) || 'transparent');
    grad.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.beginPath();
    ctx.moveTo(0, 0);
    ctx.arc(0, 0, lenPx, -spread, spread);
    ctx.closePath();
    ctx.fillStyle = grad;
    ctx.fill();

    ctx.beginPath();
    ctx.moveTo(20, 0);
    ctx.lineTo(lenPx, 0);
    ctx.strokeStyle = alphaColor(c.accent, 0.65) || c.accent;
    ctx.lineWidth = 1.6;
    ctx.setLineDash([6, 6]);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.restore();
  }

  function getAircraftImage(id, c) {
    var key = id + '|' + c.border + '|' + c.accent + '|' + c.route + '|' + c.panel;
    if (mapAnim.imgKey !== key) {
      mapAnim.images = {};
      mapAnim.imgKey = key;
    }
    if (!mapAnim.images[id]) {
      var img = new Image();
      img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(iconSvg(id, c));
      mapAnim.images[id] = img;
    }
    return mapAnim.images[id];
  }

  function drawMap(tSec, dt) {
    var canvas = byId('mapCanvas');
    var wrap = byId('mapWrap');
    if (!canvas || !wrap) return;
    var cw = mapAnim.cw, ch = mapAnim.ch;
    if (cw < 10 || ch < 10) {
      cw = wrap.clientWidth;
      ch = wrap.clientHeight;
      if (cw > 0 && ch > 0) { mapAnim.cw = cw; mapAnim.ch = ch; }
    }
    if (cw < 10 || ch < 10) return;
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    var wantW = Math.round(cw * dpr), wantH = Math.round(ch * dpr);
    if (canvas.width !== wantW || canvas.height !== wantH) {
      canvas.width = wantW;
      canvas.height = wantH;
    }
    var ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cw, ch);
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.imageSmoothingEnabled = true;

    var baseC = state.cssColors || currentIconColors();
    var vm = state.vm || {};
    var map = vm.map && typeof vm.map === 'object' ? vm.map : null;
    var isNight = !!(map && map.is_night);
    var isSvs = mapAnim.mode === 'svs';
    wrap.classList.toggle('is-night', isNight);
    var nightBadge = byId('nightBadge');
    if (nightBadge) nightBadge.classList.toggle('hidden', !isNight || isSvs);

    var c = isNight ? Object.assign({}, baseC, {
      mapBg: NIGHT_PALETTE.bg,
      mapGrid: NIGHT_PALETTE.grid,
      panel: NIGHT_PALETTE.panel,
      border: NIGHT_PALETTE.border,
      text: NIGHT_PALETTE.text,
      textSecondary: NIGHT_PALETTE.textSecondary,
      done: NIGHT_PALETTE.done,
      isNight: true
    }) : Object.assign({}, baseC, { isNight: false });

    if (!map) {
      drawMapEmpty(ctx, cw, ch, c);
      return;
    }
    var hasContract = map.has_contract === true;
    var nav = vm.nav && typeof vm.nav === 'object' ? vm.nav : {};

    var destX = toNum(map.dest_x);
    if (destX === null) destX = 0;
    var destY = 0;

    /* --- Build route --- */
    var route = [];
    var waypoints = Array.isArray(map.waypoints) ? map.waypoints : [];
    waypoints.forEach(function (w) {
      if (!w || typeof w !== 'object') return;
      var wx = toNum(w.x), wy = toNum(w.y);
      if (wx !== null && wy !== null) route.push({ x: wx, y: wy });
    });
    var hasWaypoints = route.length > 0;
    if (hasWaypoints) {
      var last = route[route.length - 1];
      if (Math.hypot(last.x - destX, last.y - destY) > 25) route.push({ x: destX, y: destY });
      if (route.length < 2) hasWaypoints = false;
    }

    /* --- Departure point --- */
    var depPt = hasWaypoints ? { x: route[0].x, y: route[0].y } : (destX > 100 ? { x: 0, y: 0 } : null);

    /* --- Aircraft target (never fabricate aircraft position when aircraft_x is missing) --- */
    var rawAx = toNum(map.aircraft_x);
    var rawAy = toNum(map.aircraft_y);
    var hasAircraft = rawAx !== null;
    if (!hasAircraft) {
      if (isSvs || mapAnim.mode === 'track' || !hasWaypoints) {
        drawMapEmpty(ctx, cw, ch, c);
        return;
      }
    }
    var ax = hasAircraft ? rawAx : 0;
    var ay = rawAy !== null ? rawAy : 0;
    var heading = toNum(nav.heading_deg);
    if (heading === null) heading = hasAircraft ? Math.atan2(destY - ay, destX - ax) * 180 / Math.PI : 0;
    if (!hasWaypoints) {
      route = [{ x: ax, y: ay }, { x: destX, y: destY }];
    }

    var tel = vm.telemetry && typeof vm.telemetry === 'object' ? vm.telemetry : null;
    var ext = readTelemetryExt(tel);

    /* --- Smooth aircraft state (including pitch & roll for 3D SVS / wing tilt) --- */
    var ac = mapAnim.ac;
    var targetPitch = ext.pitchDeg !== null ? ext.pitchDeg : 0;
    var targetRoll = ext.rollDeg !== null ? ext.rollDeg : 0;
    if (hasAircraft) {
      if (!ac.init) {
        ac.x = ax; ac.y = ay; ac.heading = heading; ac.pitch = targetPitch; ac.roll = targetRoll; ac.init = true;
      } else {
        var jump = Math.hypot(ax - ac.x, ay - ac.y);
        if (jump > 8000) {
          ac.x = ax; ac.y = ay; ac.heading = heading; ac.pitch = targetPitch; ac.roll = targetRoll;
          mapAnim.svsLatInit = false;
        } else {
          var kp = 1 - Math.exp(-dt * 5.5);
          ac.x += (ax - ac.x) * kp;
          ac.y += (ay - ac.y) * kp;
          var dh = ((heading - ac.heading + 540) % 360) - 180;
          ac.heading += dh * (1 - Math.exp(-dt * 7.5));
          var ka = 1 - Math.exp(-dt * 8.5);
          ac.pitch += (targetPitch - ac.pitch) * ka;
          ac.roll += (targetRoll - ac.roll) * ka;
        }
      }
    }

    /* --- Route to 3D Synthetic Vision Approach Instrument when in 'svs' mode --- */
    if (isSvs) {
      drawSvsApproach(ctx, cw, ch, tSec, dt, vm, map, nav, tel, ext, ac, destX, route, hasWaypoints, c, isNight);
      return;
    }

    /* --- World bounds (for vertical full-route Overview) --- */
    var minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    function include(px, py) {
      if (px < minX) minX = px;
      if (px > maxX) maxX = px;
      if (py < minY) minY = py;
      if (py > maxY) maxY = py;
    }
    var boundsRoute = hasWaypoints ? route : [{ x: ax, y: ay }, { x: destX, y: destY }];
    boundsRoute.forEach(function (p) { include(p.x, p.y); });
    if (depPt) include(depPt.x, depPt.y);
    if (hasAircraft) include(ac.x, ac.y);
    include(destX, destY);
    var ridgeX = toNum(map.ridge_x);
    var cells = Array.isArray(map.weather_cells) ? map.weather_cells : [];
    cells.forEach(function (cell) {
      if (!cell || typeof cell !== 'object') return;
      var cxW0 = toNum(cell.x), cyW0 = toNum(cell.y);
      if (cxW0 === null || cyW0 === null) return;
      var rr = Math.min(Math.max(0, toNum(cell.radius) || 0), 60000) * 0.45;
      include(cxW0 - rr, cyW0 - rr);
      include(cxW0 + rr, cyW0 + rr);
    });
    if (ridgeX !== null) { include(ridgeX, minY); include(ridgeX, maxY); }

    var spanX = Math.max(maxX - minX, 600);
    var spanY = Math.max(maxY - minY, 600);
    var isTrack = mapAnim.mode === 'track';

    /* --- Rotation angle:
       Track-Up rotates nose straight UP;
       Overview rotates -90 deg so DEP is at BOTTOM and DEST runway is at TOP! --- */
    var targetRot = isTrack ? ((-90 - ac.heading) * Math.PI / 180) : (-Math.PI / 2);
    if (!mapAnim.rotInit) {
      mapAnim.rotRad = targetRot;
      mapAnim.rotInit = true;
    } else {
      var dr = ((targetRot - mapAnim.rotRad + Math.PI * 3) % (Math.PI * 2)) - Math.PI;
      mapAnim.rotRad += dr * (1 - Math.exp(-dt * 8.0));
    }
    var rotRad = mapAnim.rotRad;
    var cosR = Math.cos(rotRad), sinR = Math.sin(rotRad);

    /* --- Compute projection center & scale --- */
    var anchorX, anchorY, pivotX, pivotY, scale;
    var activeRangeM = MAP_ZOOM_RANGES[clamp(mapAnim.zoomIdx, 0, MAP_ZOOM_RANGES.length - 1)];
    if (isTrack) {
      var targetScale = (ch * 0.60) / Math.max(activeRangeM, 600);
      if (!mapAnim.trackScaleInit) {
        mapAnim.trackScale = targetScale;
        mapAnim.trackScaleInit = true;
      } else {
        mapAnim.trackScale += (targetScale - mapAnim.trackScale) * (1 - Math.exp(-dt * 6.5));
      }
      scale = mapAnim.trackScale;
      anchorX = cw * 0.5;
      anchorY = ch * 0.68;
      pivotX = ac.x;
      pivotY = ac.y;
    } else {
      /* Overview: -90 deg rotated -> world spanX maps vertically, spanY maps horizontally */
      var cxW = (minX + maxX) / 2, cyW = (minY + maxY) / 2;
      var availW = Math.max(80, cw - 52);
      var availH = Math.max(100, ch - 110);
      var scaleX = availW / Math.max(spanY * 1.25, 600);
      var scaleY = availH / Math.max(spanX * 1.18, 600);
      var targetOvScale = Math.min(scaleX, scaleY);
      var view = mapAnim.view;
      if (!view) {
        view = mapAnim.view = { cx: cxW, cy: cyW, scale: targetOvScale };
      } else {
        var kv = 1 - Math.exp(-dt * 3.0);
        view.cx += (cxW - view.cx) * kv;
        view.cy += (cyW - view.cy) * kv;
        view.scale += (targetOvScale - view.scale) * kv;
      }
      scale = view.scale;
      anchorX = cw * 0.5;
      anchorY = ch * 0.52;
      pivotX = view.cx;
      pivotY = view.cy;
    }

    function toSX(wx, wy) {
      var dx = wx - pivotX, dy = wy - pivotY;
      return anchorX + (dx * cosR - dy * sinR) * scale;
    }
    function toSY(wx, wy) {
      var dx = wx - pivotX, dy = wy - pivotY;
      return anchorY + (dx * sinR + dy * cosR) * scale;
    }
    function screenToWorld(sx, sy) {
      var rx = (sx - anchorX) / scale;
      var ry = (sy - anchorY) / scale;
      return {
        x: pivotX + (rx * cosR + ry * sinR),
        y: pivotY + (-rx * sinR + ry * cosR)
      };
    }

    /* --- Background + optional night starfield --- */
    ctx.fillStyle = c.mapBg;
    ctx.fillRect(0, 0, cw, ch);
    if (isNight) {
      for (var si = 0; si < NIGHT_STARS.length; si++) {
        var st = NIGHT_STARS[si];
        var sxStar = st.x * cw;
        var syStar = 32 + st.y * Math.max(20, ch - 40);
        ctx.fillStyle = 'rgba(226, 232, 240, ' + st.a.toFixed(2) + ')';
        ctx.beginPath();
        ctx.arc(sxStar, syStar, st.r, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    /* --- World-aligned grid (rotates cleanly in Track-Up mode) --- */
    var rawStep = 56 / scale;
    var pow = Math.pow(10, Math.floor(Math.log10(Math.max(rawStep, 1e-6))));
    var norm = rawStep / pow;
    var step = (norm < 1.5 ? 1 : (norm < 3.5 ? 2 : (norm < 7.5 ? 5 : 10))) * pow;
    var corners = [
      screenToWorld(0, 0),
      screenToWorld(cw, 0),
      screenToWorld(0, ch),
      screenToWorld(cw, ch)
    ];
    var wMinX = Infinity, wMaxX = -Infinity, wMinY = Infinity, wMaxY = -Infinity;
    for (var ci = 0; ci < 4; ci++) {
      if (corners[ci].x < wMinX) wMinX = corners[ci].x;
      if (corners[ci].x > wMaxX) wMaxX = corners[ci].x;
      if (corners[ci].y < wMinY) wMinY = corners[ci].y;
      if (corners[ci].y > wMaxY) wMaxY = corners[ci].y;
    }
    var gStartX = Math.floor(wMinX / step) * step;
    var gEndX = Math.ceil(wMaxX / step) * step;
    var gStartY = Math.floor(wMinY / step) * step;
    var gEndY = Math.ceil(wMaxY / step) * step;

    ctx.strokeStyle = alphaColor(c.mapGrid, isNight ? 0.65 : 0.9) || c.mapGrid;
    ctx.lineWidth = 1;
    ctx.beginPath();
    var maxLines = 48;
    var xLines = 0;
    for (var gx = gStartX; gx <= gEndX && xLines < maxLines; gx += step, xLines++) {
      ctx.moveTo(toSX(gx, gStartY), toSY(gx, gStartY));
      ctx.lineTo(toSX(gx, gEndY), toSY(gx, gEndY));
    }
    var yLines = 0;
    for (var gy = gStartY; gy <= gEndY && yLines < maxLines; gy += step, yLines++) {
      ctx.moveTo(toSX(gStartX, gy), toSY(gStartX, gy));
      ctx.lineTo(toSX(gEndX, gy), toSY(gEndX, gy));
    }
    ctx.stroke();

    /* --- Weather cells --- */
    cells.forEach(function (cell) {
      if (cell && typeof cell === 'object') drawWeatherCell(ctx, cell, toSX, toSY, scale, cw, ch, c);
    });

    /* --- Ridge warning corridor + recommended altitude (+150 m matching tj-core/src/nav.rs) --- */
    if (ridgeX !== null) {
      var rSpanY = Math.max((gEndY - gStartY) * 1.2, 40000);
      var rMidY = (wMinY + wMaxY) / 2;
      var ry0 = rMidY - rSpanY, ry1 = rMidY + rSpanY;
      var rx0s = toSX(ridgeX, ry0), ry0s = toSY(ridgeX, ry0);
      var rx1s = toSX(ridgeX, ry1), ry1s = toSY(ridgeX, ry1);

      var ridgeAlt = toNum(map.ridge_alt);
      var recAlt = ridgeAlt !== null ? Math.ceil((ridgeAlt + 150) / 100) * 100 : null;
      var curAlt = tel ? toNum(tel.alt_m) : null;
      var unsafe = ridgeAlt !== null && curAlt !== null && curAlt < ridgeAlt;
      var wc = unsafe ? c.crit : c.warn;

      ctx.save();
      ctx.strokeStyle = alphaColor(wc, 0.14) || 'transparent';
      ctx.lineWidth = 32;
      ctx.beginPath();
      ctx.moveTo(rx0s, ry0s);
      ctx.lineTo(rx1s, ry1s);
      ctx.stroke();

      ctx.strokeStyle = wc;
      ctx.lineWidth = 3;
      ctx.setLineDash([10, 8]);
      ctx.beginPath();
      ctx.moveTo(rx0s, ry0s);
      ctx.lineTo(rx1s, ry1s);
      ctx.stroke();
      ctx.setLineDash([]);

      /* Oriented chevrons along ridge line */
      var rdx = rx1s - rx0s, rdy = ry1s - ry0s;
      var rlen = Math.hypot(rdx, rdy);
      if (rlen > 20) {
        var ux = rdx / rlen, uy = rdy / rlen;
        var nx = -uy, ny = ux;
        ctx.strokeStyle = wc;
        ctx.lineWidth = 2.2;
        ctx.beginPath();
        for (var rd = 0; rd < rlen; rd += 54) {
          var cxp = rx0s + ux * rd, cyp = ry0s + uy * rd;
          if (cxp < -30 || cxp > cw + 30 || cyp < -30 || cyp > ch + 30) continue;
          ctx.moveTo(cxp - nx * 12 + ux * 8, cyp - ny * 12 + uy * 8);
          ctx.lineTo(cxp - ux * 6, cyp - uy * 6);
          ctx.lineTo(cxp + nx * 12 + ux * 8, cyp + ny * 12 + uy * 8);
        }
        ctx.stroke();
      }
      ctx.restore();

      /* Pill positioned on the closest visible point along ridge line (below heading tape) */
      var pxRef = toSX(ridgeX, ac.y);
      var pyRef = toSY(ridgeX, ac.y);
      if (pxRef > -80 && pxRef < cw + 80 && pyRef > -80 && pyRef < ch + 80) {
        var parts = [t('map.ridge')];
        if (ridgeAlt !== null) parts.push(fmtInt(ridgeAlt) + ' m');
        if (recAlt !== null) parts.push(t('map.safe') + ' ≥ ' + fmtInt(recAlt) + ' m');
        var rlabel = parts.join(' · ');
        ctx.font = '800 11px ' + FONT_STACK;
        var rlw = ctx.measureText(rlabel).width + 18;
        var rlx = clamp(pxRef - rlw / 2, 8, Math.max(8, cw - rlw - 8));
        var rly = clamp(pyRef - 11, 38, Math.max(38, ch - (isTrack ? 82 : 56)));
        drawPill(ctx, rlx, rly, rlw, 22, 11, alphaColor(c.panel, 0.95) || c.panel, wc, 2);
        ctx.fillStyle = c.text;
        ctx.textAlign = 'left';
        ctx.textBaseline = 'middle';
        ctx.fillText(rlabel, rlx + 9, rly + 11.5);
      }
    }

    /* --- Route split: glowing corridor ribbon + centerline + flow chevrons --- */
    var flownPts = [];
    var upcomingPts = [];
    if (!hasAircraft) {
      upcomingPts = route.slice();
    } else if (!hasWaypoints) {
      if (depPt) flownPts = [depPt, { x: ac.x, y: ac.y }];
      upcomingPts = [{ x: ac.x, y: ac.y }, { x: destX, y: destY }];
    } else {
      var near = nearestOnPolyline(route, ac.x, ac.y);
      for (var i1 = 0; i1 <= near.seg; i1++) flownPts.push(route[i1]);
      flownPts.push({ x: near.x, y: near.y });
      upcomingPts.push({ x: near.x, y: near.y });
      for (var j1 = near.seg + 1; j1 < route.length; j1++) upcomingPts.push(route[j1]);
    }
    function tracePath(pts) {
      ctx.beginPath();
      for (var k = 0; k < pts.length; k++) {
        var px = toSX(pts[k].x, pts[k].y), py = toSY(pts[k].x, pts[k].y);
        if (k === 0) ctx.moveTo(px, py);
        else ctx.lineTo(px, py);
      }
    }

    if (upcomingPts.length >= 2) {
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      /* Translucent glowing cyan corridor band (±350 m visual width) */
      var corrW = clamp(700 * scale, 14, 72);
      tracePath(upcomingPts);
      ctx.strokeStyle = alphaColor(c.route, 0.14) || 'transparent';
      ctx.lineWidth = corrW;
      ctx.stroke();
      tracePath(upcomingPts);
      ctx.strokeStyle = alphaColor(c.route, 0.34) || 'transparent';
      ctx.lineWidth = 10;
      ctx.stroke();
      tracePath(upcomingPts);
      ctx.strokeStyle = c.route;
      ctx.lineWidth = 4;
      ctx.stroke();
      drawRouteChevrons(ctx, upcomingPts, tSec, toSX, toSY, c);
    }
    if (flownPts.length >= 2) {
      ctx.save();
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      tracePath(flownPts);
      ctx.setLineDash([7, 7]);
      ctx.strokeStyle = alphaColor(c.done, 0.85) || c.done;
      ctx.lineWidth = 2.5;
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.restore();
    }

    /* --- Waypoint markers --- */
    if (hasWaypoints) {
      for (var wi = 0; wi < route.length; wi++) {
        var wp = route[wi];
        if (Math.hypot(wp.x - destX, wp.y - destY) <= 25) continue;
        if (depPt && Math.hypot(wp.x - depPt.x, wp.y - depPt.y) <= 25) continue;
        var wxs = toSX(wp.x, wp.y), wys = toSY(wp.x, wp.y);
        if (wxs < -20 || wxs > cw + 20 || wys < -20 || wys > ch + 20) continue;
        ctx.beginPath();
        ctx.arc(wxs, wys, 5.5, 0, Math.PI * 2);
        ctx.fillStyle = c.panel;
        ctx.fill();
        ctx.lineWidth = 1.8;
        ctx.strokeStyle = c.route;
        ctx.stroke();
        ctx.beginPath();
        ctx.arc(wxs, wys, 2, 0, Math.PI * 2);
        ctx.fillStyle = '#EAF4FF';
        ctx.fill();
      }
    }

    /* --- Upcoming bend/waypoint callout badge --- */
    if (isTrack) {
      drawUpcomingTurnBadge(ctx, upcomingPts, ac, toSX, toSY, cw, ch, c);
    }

    /* --- Departure DEP marker --- */
    if (depPt) {
      drawDepartureMarker(ctx, toSX(depPt.x, depPt.y), toSY(depPt.x, depPt.y), cw, ch, c, t('map.dep'));
    }

    /* --- Destination Digital-Twin Runway (strictly aligned along +X) --- */
    drawRunway(ctx, toSX(destX, destY), toSY(destX, destY), rotRad, scale, cw, ch, c, t('map.dest'), hasContract ? biomeName(map.biome, state.language) : '');

    if (hasAircraft) {
      /* --- Range rings & Threat radar pulse --- */
      var axs = toSX(ac.x, ac.y), ays = toSY(ac.x, ac.y);
      if (isTrack) {
        drawRangeRings(ctx, axs, ays, scale, activeRangeM, cw, ch, c);
      }
      if (nav.threat && typeof nav.threat === 'object') {
        drawThreat(ctx, nav.threat, axs, ays, ac.heading, rotRad, scale, cw, ch, c);
      }

      /* --- Forward heading prediction dashed line + searchlight sector --- */
      var acScreenAngle = isTrack ? -Math.PI / 2 : (ac.heading * Math.PI / 180 + rotRad);
      var coneLen = clamp(Math.min(cw, ch) * (isTrack ? 0.42 : 0.22), 70, 190);
      drawPredictionCone(ctx, axs, ays, acScreenAngle, coneLen, c);

      /* --- Ownship with roll tilt, contrails, and wing-ice glow --- */
      drawOwnship(ctx, axs, ays, acScreenAngle, ac.roll, ext.iceL, ext.iceR, tSec, c, isTrack);
    }

    /* --- Subtle far-edge vignette fade --- */
    var vig = ctx.createRadialGradient(cw / 2, ch * 0.52, Math.min(cw, ch) * 0.34, cw / 2, ch * 0.52, Math.max(cw, ch) * 0.72);
    vig.addColorStop(0, 'rgba(0,0,0,0)');
    vig.addColorStop(1, 'rgba(2, 6, 16, 0.36)');
    ctx.fillStyle = vig;
    ctx.fillRect(0, 0, cw, ch);

    /* --- Scale bar & embedded live vertical profile strip --- */
    if (isTrack) {
      drawScaleBar(ctx, cw, ch, scale, c, 54);
      drawVerticalProfileStrip(ctx, cw, ch, vm, map, tel, ext, ac, destX, c);
    } else {
      drawScaleBar(ctx, cw, ch, scale, c, 0);
    }

    /* --- Top Heading Tape with cyan AP heading bug --- */
    drawHeadingTape(ctx, cw, ac.heading, c, ext.apHeading);

    /* --- Compact high-contrast P0/P1 critical alert banner right beneath heading tape --- */
    if (isNight && cw < 420) {
      drawCriticalAlertBanner(ctx, cw, 70, vm, Math.max(120, cw - 32), cw / 2);
    } else {
      drawCriticalAlertBanner(ctx, cw, 45, vm, Math.max(100, cw - (isNight ? 248 : 178)), undefined, isNight ? 78 : 8);
    }
  }

  /* ======================================================================
   * 14. Event wiring
   * ====================================================================== */

  function bindEvents() {
    byId('gateRetry').addEventListener('click', retryPairManual);
    byId('unlockBtn').addEventListener('click', unlockAudio);
    var audioResumeBtn = byId('audioResumeBanner');
    if (audioResumeBtn) {
      audioResumeBtn.addEventListener('click', function () {
        KeepAwakeManager.activate({ force: false });
        resumeAudio();
      });
    }
    byId('usePcAudioBtn').addEventListener('click', function () {
      KeepAwakeManager.activate({ force: true });
      state.pcBypassUnlock = true;
      setSetting('audio_target', 'pc');
    });
    var kaBtn = byId('keepAwakeBtn');
    if (kaBtn) {
      kaBtn.addEventListener('click', function () {
        KeepAwakeManager.activate({ force: true }).then(function (ok) {
          if (ok) toast(state.language === 'en_us' ? 'Screen keep-awake active' : '屏幕常亮已开启');
        });
      });
    }
    byId('openSettings').addEventListener('click', openSettings);
    byId('settingsClose').addEventListener('click', closeSettings);
    byId('sheetScrim').addEventListener('click', closeSettings);

    /* Top bar blind-op controls */
    byId('topTargetBtn').addEventListener('click', function () {
      var cfg = effectiveConfig();
      var next = cfg.audio_target === 'pc' ? 'phone' : 'pc';
      setSetting('audio_target', next);
    });
    byId('topMuteBtn').addEventListener('click', function () {
      var cfg = effectiveConfig();
      setSetting('muted', !cfg.muted);
    });

    /* 3-segment map view switcher & zoom controls */
    $all('[data-map-view]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var view = btn.getAttribute('data-map-view');
        if (view !== 'track' && view !== 'svs' && view !== 'overview') return;
        mapAnim.mode = view;
        mapAnim.userOverride = true;
        if (view === 'track') mapAnim.trackScaleInit = false;
        syncMapControls();
      });
    });
    byId('mapZoomInBtn').addEventListener('click', function () {
      if (mapAnim.mode !== 'track') {
        mapAnim.mode = 'track';
        mapAnim.userOverride = true;
        mapAnim.zoomIdx = 1;
        mapAnim.trackScaleInit = false;
      } else {
        mapAnim.zoomIdx = Math.max(0, mapAnim.zoomIdx - 1);
      }
      syncMapControls();
    });
    byId('mapZoomOutBtn').addEventListener('click', function () {
      if (mapAnim.mode === 'track') {
        mapAnim.zoomIdx = Math.min(MAP_ZOOM_FACTORS.length - 1, mapAnim.zoomIdx + 1);
      }
      syncMapControls();
    });

    document.addEventListener('keydown', function (e) {
      if ((e.key === 'Escape' || e.key === 'Esc') && state.settingsOpen) closeSettings();
    });

    /* Mute */
    byId('muteBtn').addEventListener('click', function () {
      var cfg = effectiveConfig();
      setSetting('muted', !cfg.muted);
    });

    /* Volume slider (live preview + debounced persist) */
    var slider = byId('volumeSlider');
    slider.addEventListener('input', function () {
      var v = clamp(Number(slider.value) || 0, 0, 100) / 100;
      applyPending('volume', v, 3000);
      applyGain();
      afterLocalConfigChange(['volume']);
      schedulePost('volume', { volume: v }, 140);
    });
    slider.addEventListener('change', function () { flushPost('volume'); });

    /* Lite HUD toggle */
    byId('liteHudToggle').addEventListener('click', function () {
      var cfg = effectiveConfig();
      setSetting('lite_hud_enabled', !cfg.lite_hud_enabled);
    });

    /* Audition (shared handler for settings drawer + pre-flight rig) */
    function triggerAudition(btn, labelEl) {
      if (!btn || btn.disabled) return;
      var cfg = effectiveConfig();
      var pack = selectedVoicePack(cfg);
      btn.disabled = true;
      if (labelEl) labelEl.textContent = t('settings.auditionBusy');
      apiPost('/api/audition', { voice_pack: pack }).then(function (res) {
        if (res && res.status === 401) handleAuthLost();
        toast(res && res.ok ? t('toast.auditionSent') : t('toast.auditionFailed'));
      }).catch(function () {
        toast(t('toast.auditionFailed'));
      }).then(function () {
        setTimeout(function () {
          btn.disabled = false;
          if (labelEl) labelEl.textContent = t('settings.audition');
        }, 900);
      });
    }
    var auditionBtn = byId('auditionBtn');
    auditionBtn.addEventListener('click', function () { triggerAudition(auditionBtn, byId('auditionLabel')); });
    var rigAuditionBtn = byId('rigAuditionBtn');
    rigAuditionBtn.addEventListener('click', function () { triggerAudition(rigAuditionBtn, byId('rigAuditionLabel')); });

    /* Accent color */
    var accentPicker = byId('accentPicker');
    accentPicker.addEventListener('input', function () {
      var v = String(accentPicker.value || '').toUpperCase();
      if (!validHex6(v)) return;
      applyPending('custom_accent', v, 3000);
      afterLocalConfigChange(['custom_accent']);
      schedulePost('custom_accent', { custom_accent: v }, 150);
    });
    accentPicker.addEventListener('change', function () {
      flushPost('custom_accent');
    });
    byId('accentReset').addEventListener('click', function () {
      cancelPost('custom_accent');
      applyPending('custom_accent', null);
      sendSettings({ custom_accent: null }, 'custom_accent');
      afterLocalConfigChange(['custom_accent']);
    });

    /* Route color */
    var routePicker = byId('routePicker');
    routePicker.addEventListener('input', function () {
      var v = String(routePicker.value || '').toUpperCase();
      if (!validHex6(v)) return;
      applyPending('custom_route_color', v, 3000);
      afterLocalConfigChange(['custom_route_color']);
      schedulePost('custom_route_color', { custom_route_color: v }, 150);
    });
    routePicker.addEventListener('change', function () {
      flushPost('custom_route_color');
    });
    byId('routeReset').addEventListener('click', function () {
      cancelPost('custom_route_color');
      applyPending('custom_route_color', null);
      sendSettings({ custom_route_color: null }, 'custom_route_color');
      afterLocalConfigChange(['custom_route_color']);
    });

    /* Reset all appearance defaults */
    byId('resetAppearance').addEventListener('click', function () {
      cancelPost('custom_accent');
      cancelPost('custom_route_color');
      applyPending('theme_id', 'aero_twin');
      applyPending('custom_accent', null);
      applyPending('custom_route_color', null);
      applyPending('aircraft_icon', 'classic_jet');
      sendSettings({
        theme_id: 'aero_twin',
        custom_accent: null,
        custom_route_color: null,
        aircraft_icon: 'classic_jet'
      }, 'appearance');
      afterLocalConfigChange(['theme_id', 'custom_accent', 'custom_route_color', 'aircraft_icon']);
      toast(t('toast.resetDone'));
    });

    /* Wake lock / audio recovery / map loop resume */
    document.addEventListener('visibilitychange', function () {
      if (document.visibilityState === 'visible') {
        if (state.wasUnlocked) requestWakeLock();
        if (state.authUnlocked) resumeAudio();
        if (state.view === 'flight' && state.session && !state.gate.visible && !state.displaced) startMapLoop();
      }
    });

    function wakeOnGesture() {
      if (state.authUnlocked) resumeAudio();
    }
    document.addEventListener('pointerdown', wakeOnGesture, { passive: true });
    document.addEventListener('touchstart', wakeOnGesture, { passive: true });
    document.addEventListener('click', wakeOnGesture, { passive: true });

    window.addEventListener('online', function () {
      if (state.session && !state.displaced && !state.sseConnected) {
        if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
        scheduleReconnect(150, true);
      }
    });
  }

  /* ======================================================================
   * 15. Initialization
   * ====================================================================== */

  function init() {
    state.language = 'zh_cn';
    state.config = normalizeConfig(null, 'zh_cn');
    state.themes = normalizeThemes(FALLBACK_THEMES);
    state.clientId = loadClientId();

    bindEvents();
    KeepAwakeManager.init();
    initMapResizeObserver();

    applyLanguageIfNeeded(true);
    applyThemeIfNeeded(true);

    var urlToken = readTokenFromUrl();
    if (urlToken) {
      state.token = urlToken;
      saveCachedToken(urlToken);
    } else {
      state.token = loadCachedToken();
    }
    if (!state.token) {
      showGate('missing');
      updateUnlockOverlay();
      return;
    }
    showGate('loading');
    updateUnlockOverlay();
    pairNow({});
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
