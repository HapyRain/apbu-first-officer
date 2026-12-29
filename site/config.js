// 只需修改这个文件，整站的版本号、下载链接、提取码和校验哈希都会自动同步。
window.SITE_CONFIG = {
  appName: "APBU First Officer",
  version: "v1.0.1",
  releaseDate: "2026-12-29",
  fileName: "APBU-First-Officer-v1.0.1-win64-portable.zip",
  fileSizeLabel: "24.0 MiB",
  fileBytes: 25167247,

  // 校验哈希（来自 dist/SHA256SUMS.txt）
  sha256Zip: "808a1aebc049f49489a97769ad31bd61133d0e0e4d1f9805d16b7a6bdec4022d",
  sha256Exe: "69a4cd3b486d20ebdd15d11d28546065b69be8aa4e48f533e168e26ebdf15683",

  downloads: {
    // 本地直连/自有分发节点：仓库源码中保持 ""，由本地分发脚本在独立分发目录的 config.js 中写入 "./downloads/..."
    direct: {
      url: "",
    },
    // 已生效：直接指向 GitHub Release v1.0.1 便携包
    github: {
      url: "https://github.com/HapyRain/apbu-first-officer/releases/download/v1.0.1/APBU-First-Officer-v1.0.1-win64-portable.zip",
      releasePage: "https://github.com/HapyRain/apbu-first-officer/releases/tag/v1.0.1",
    },
    // 百度网盘国内高速镜像
    baidu: {
      url: "https://pan.baidu.com/s/1HgRBgx-w8wC1Xo0oHGBJug?pwd=1202",
      code: "1202",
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
