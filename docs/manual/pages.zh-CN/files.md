# 文件夹与文件
> 设置

所有设置都在程序旁边，整个文件夹复制到 U 盘或别的电脑就能用。

| 位置 | 内容 |
|---|---|
| `AmberPlayer.exe` | 主程序 |
| `libmpv-2.dll` | mpv 内核 |
| `icons` | 文件类型图标 |
| `mascot` | 看板娘「琥珀娘」的图片 |
| `runtime` | Vulkan 运行组件，系统没有时才会用到 |
| `yt-dlp` | 播放网址用，需要时下载 |
| `vapoursynth` | 补帧、AI 超分辨率用，需要时下载 |
| `ai` | AI 消人声、AI 字幕的程序与模型 |
| `portable_config` | 你的所有设置 |

## portable_config 里面

| 文件 | 内容 |
|---|---|
| `AmberPlayer.ini` | 界面设置 |
| `mpv.conf` | 播放设置 |
| `input.conf` | 快捷键 |
| `idle.ini` | 初始页自定义 |
| `themes` | 自定义主题 |
| `fonts` | 字幕和提示用的字体 |
| `shaders` | 着色器 |
| `scripts` | mpv 脚本 |

## 备份

只要备份 `portable_config` 就够了。

!warn 如果登录过影音网站，这个文件夹也包含登录信息，不要传给别人。

## 文件关联

«偏好设置 › 常规 › 文件关联» 可以选择要用琥珀影音打开的格式，并挑选图标样式。只影响目前的用户，不需要管理员权限。
