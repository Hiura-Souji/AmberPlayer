# 自訂初始頁與主題
> 外觀

## 自訂初始頁

設定檔是 `portable_config\idle.ini`，從 «偏好設定 › 外觀 › 待機畫面» 可以打開，**存檔立即生效**。

| 項目 | 說明 |
|---|---|
| `logo` | LOGO 圖片路徑，`none` 不顯示 |
| `logo_scale` | LOGO 大小，30～300 |
| `title`、`title_color`、`title_size` | 標題文字、顏色、大小 |
| `subtitle` | 標題下面那行，預設是版本 |
| `hint` | 下方的提示文字 |
| `background` | 背景色，例如 `202020` |
| `background_image` | 背景圖片 |
| `background_dim` | 背景圖淡化程度，0～90 |

文字裡可以用 `{app}`、`{version}`、`{mpv}`。圖片路徑可以寫相對路徑，例如 `images\logo.png`，整個資料夾搬到別台電腦也能用。

## 做自己的主題

在 `portable_config\themes` 新增一個 `.ini`，只寫要改的項目就好：

```
名稱=我的主題
base=acg_light
accent=#FF7A3D
bg_image=wall.jpg
glass_alpha=60
```

| 項目 | 說明 |
|---|---|
| `base` | 以哪個主題為底，加 `_light` 是淺色 |
| `accent` | 強調色 |
| `glass` | `yes` 開啟磨砂 |
| `glass_alpha` | 磨砂底色濃度，0～100 |
| `glow1`～`glow3` | 沒有背景圖時的光暈顏色 |
| `bg_image` | 主題自帶的背景圖，放在同一個資料夾 |

做好後會出現在 «右鍵 › 佈景主題 › 自訂主題»。完整項目請看同資料夾的「範例主題.ini」。
