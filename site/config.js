// 只需修改这个文件，整站的版本号、下载链接和校验哈希都会自动同步。
window.SITE_CONFIG = {
  appName: "APBU First Officer",
  version: "v1.0.2",
  releaseDate: "2026-12-30",
  fileName: "APBU-First-Officer-v1.0.2-win64-portable.zip",
  fileSizeLabel: "24.0 MiB",
  fileBytes: 25165860,

  // 校验哈希（来自 dist/SHA256SUMS.txt）
  sha256Zip: "f979befffb680ea5d14f63c5491220f932657306431d2abf517d99bf7820a0ba",
  sha256Exe: "f3357e2622c38dd15078446b27970123019efbfc041d1167c5bf5525199ea759",

  downloads: {
    // 本地直连/自有分发节点：仓库源码中保持 ""，由本地分发脚本在独立分发目录的 config.js 中写入 "./downloads/..."
    direct: {
      url: "",
    },
    // 已生效：直接指向 GitHub Release v1.0.2 便携包
    github: {
      url: "https://github.com/HapyRain/apbu-first-officer/releases/download/v1.0.2/APBU-First-Officer-v1.0.2-win64-portable.zip",
      releasePage: "https://github.com/HapyRain/apbu-first-officer/releases/tag/v1.0.2",
    },
    // 百度网盘国内高速镜像（链接内已含提取码）
    baidu: {
      url: "https://pan.baidu.com/s/1-rLC4sM19EhRJWNHi2jX8g?pwd=1202",
    },
  },

  links: {
    bilibili: "https://www.bilibili.com/video/BV1Kt1ZzuERM",
    bilibiliBvid: "BV1Kt1ZzuERM",
    repo: "https://github.com/HapyRain/apbu-first-officer",
    issues: "https://github.com/HapyRain/apbu-first-officer/issues",
    author: "https://github.com/HapyRain",
    license: "https://github.com/HapyRain/apbu-first-officer/blob/main/LICENSE",
    email: "949140960@qq.com",
  },
};
