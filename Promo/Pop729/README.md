# WorkBuddy Manager · 让对话，跟你走。

本地配乐版采用 33 秒、1920 × 1080、60 帧/秒和双声道音轨。成片位于 `renders/WorkBuddy-Manager-Pop729.mp4`。独立工程保留了 `../Continuity/` 中的原版时间线和静音成片。

## 镜头与音乐

剪辑保留原曲开场和尾奏，在第 9.51 秒附近用 120 毫秒交叉淡化连接两段，相隔 28 个四拍小节，保持 109 BPM 的原速。下表中的时间按转场中心或文字入场节拍计算。

| 时间 | 画面 |
| --- | --- |
| 0.00 秒 | 立体图标从特写拉远，揭示产品名 |
| 4.43 秒 | 第一组鼓点带出模拟账号和跨账号复制 |
| 8.85 秒 | 放大会话中的星空观测站插画 |
| 13.25 秒 | 展示临时备份与收藏 |
| 17.65 秒 | 分拍展示 .wbe 和 HTML |
| 20.95 秒 | 放大模拟 HTML 导出页，依次标示步骤 3 和步骤 4 的图片 |
| 24.25 秒 | 分五组展示十个本机迁移目标 |
| 28.67 秒 | 图标与产品名回到画面中央 |
| 29.77 秒、30.32 秒 | “让对话，”和“跟你走。”依次出现，保留音乐尾音 |

## 本地复现

使用你已获授权的 `mixkit-pop-track-03-729.mp3`，将它放在 `Promo/` 目录，再运行 `python prepare.py`。脚本会核对文件 SHA-256，并从 `../Continuity/assets` 和 `../../docs/mock-html.png` 准备素材。原曲、剪辑后的独立音轨、渲染缓存和成片已排除在 Git 提交之外。仓库不重新分发音乐文件。所有界面均使用模拟数据。

在本目录中，使用 Python 3.10 或更高版本、NumPy、SciPy、pyloudnorm 和 FFmpeg 运行 `python prepare.py`。如果 FFmpeg 未加入 PATH，可设置 `HYPERFRAMES_FFMPEG_PATH`，或为准备脚本安装 imageio-ffmpeg。已有 `assets/` 内全部文件时可以直接使用下方命令。

使用 Node.js 22 或更新版本、FFmpeg 和 FFprobe 执行 `npm run dev` 预览，`npm run check` 检查，`npm run render` 输出视频。命令使用 HyperFrames 0.10.67。首次使用可能需要联网获取工具。工程使用本机中文字体、随附的 Manrope 和 GSAP，第三方声明参见 [原工程说明](../README.md)。
