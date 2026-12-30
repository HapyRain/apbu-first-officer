# APBU First Officer 静态官网 (`site/`)

极简深色开源工具主页，纯前端零后端、无外部 CDN 依赖，可直接部署到 **GitHub Pages**、**Cloudflare Pages** 或 **腾讯 EdgeOne Pages**。

## 页面结构

- 顶栏：Logo、版本号、`GitHub` 入口、`EN`/`中文` 切换
- 首屏：简介、下载按钮（支持本地直连节点自动切换为主按钮、GitHub Release、百度网盘 + 显式提取码复制）、GitHub Star 引导、B站实机演示卡片
- 交互预览：5 场景极简悬浮条示意图
- 快速上手：3 步说明
- 折叠说明：快捷键与 VB-CABLE 公麦步骤、SHA-256 校验、常见问题（FAQ）

## 配置与更新

只修改 [`config.js`](config.js) 即可同步整站版本号、下载链接、提取码与 SHA-256；请保持 `direct: { url: "" }` 格式不变，供 `tools/local_share/start_local_share.ps1` 在独立分发目录注入直连地址。

```powershell
# 本地预览
python -m http.server 8080 -d site
```
