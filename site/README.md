# APBU First Officer 静态展示站 (`site/`)

纯前端零后端静态页面（总计约 1.9 MB，无外部 CDN / Google Fonts 阻塞），可直接部署到 **腾讯 EdgeOne Pages**、**Cloudflare Pages** 或 **GitHub Pages**。

## 填入百度网盘链接

只需编辑 [`config.js`](config.js) 中的 `downloads.baidu`：

```js
baidu: {
  url: "https://pan.baidu.com/s/你的链接",
  code: "abcd", // 4 位提取码，留空则不显示提取码条
},
```

保存后重新部署即可，页面顶部和底部下载区的百度网盘按钮会自动激活，并显示一键复制提取码按钮。以后发布新版本也只需改 `config.js` 顶部几行（`version` / `fileName` / `sha256Zip` / `sha256Exe` / `downloads.github.url`）。

## 1 分钟上线

- **国内观众优先（推荐）**：打开腾讯 **EdgeOne Pages**（免费版）直接拖入或绑定仓库目录 `site/`。
- **海外/GitHub 同步**：也可在仓库 Settings → Pages 或 Cloudflare Pages 中将发布目录设为 `site/`。
- **本地预览**：双击 `index.html`，或运行 `python -m http.server 8080 -d site`。
