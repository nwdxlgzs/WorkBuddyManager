# WorkBuddy Manager · 对话，跟你走。

本目录包含可编辑的 HyperFrames 时间线、素材生成脚本和合成所需的素材。运行渲染命令后会在这里生成 `WorkBuddy-Manager.mp4`，时长 33 秒，1920 × 1080，60 fps，H.264，静音。`Cover.png` 是全尺寸封面，`Storyboard.jpg` 是六张关键画面的拼图。

![使用模拟账号和虚构项目的分镜预览](Storyboard.jpg)

## 分镜

| 开始时间 | 镜头 |
| --- | --- |
| 0.00 秒 | 从图标的侧面特写拉远，出现“换个账号，带上对话。” |
| 4.40 秒 | 在任务列表中选中一条模拟对话，复制到另一个账号 |
| 9.66 秒 | 观测站插图从会话预览中展开 |
| 14.30 秒 | 备份副本逐层展开、归位，说明默认保留数与收藏 |
| 18.53 秒 | 展示可选加密的 .wbe 对话包和离线 HTML 图文网页 |
| 23.15 秒 | 展示十个可迁移到的本机客户端 |
| 27.60 秒 | 图标、产品名、平台和作者署名 |

## 本机预览

安装 Node.js 22 或更新版后，在 Windows x64 下双击 `Preview.cmd` 打开 HyperFrames Studio。首次使用需要联网获取依赖。其他平台请按下方说明启动。

## 编辑和复现

`Continuity` 是独立的 HyperFrames 项目，时间线及文案位于 `index.html`。`assets` 已包含合成需要的全部素材。成片和预览缓存不随源码提交。可在此目录使用 Node.js 22 或更新版及 FFmpeg、FFprobe，执行 `npm run dev` 预览，`npm run check` 检查，`npm run render` 重新输出同名 MP4。首次使用时 npx 可能需要联网获取 HyperFrames 0.10.67。中文在 Windows 上使用微软雅黑，拉丁字母使用随附的 Manrope 字体。

`art/studio.frag` 和 `art/studio.py` 用于生成图标、备份和数字的三维镜头，`art/fields.py` 用于重画背景。只改文案和节奏时无需重新生成素材。要重建图形，可在安装了 Python、ModernGL、NumPy、Pillow 及 FFmpeg，并支持桌面 OpenGL 3.3 的环境下，在 `Continuity` 目录执行以下命令。

```sh
python art/fields.py
python art/studio.py mark vault ten sign
```

界面来自 WorkBuddy Manager 自带的两张模拟截图，星空插图使用 `mock-night.jpg`。账号卡片是对复制过程的视觉演示。工程没有连接本机账号、任务库或登录服务。

## 许可与隐私

本项目自编脚本由 GitHub @nwdxlgzs 提供，采用 [AGPL-3.0-only](../LICENSE)。Manrope 字体遵循 [SIL OFL 1.1](Continuity/assets/OFL-Manrope.txt)。GSAP 3.14.2 保留其[原始版权和许可声明](Continuity/assets/gsap.min.js)。这些素材仅用于宣传片工程，桌面程序无需加载它们。

请仅使用模拟数据替换演示画面。公开前检查字幕、截图、视频帧和媒体元数据。不要提交 `.hyperframes`、依赖目录、渲染缓存、个人配置和导出的真实对话。
