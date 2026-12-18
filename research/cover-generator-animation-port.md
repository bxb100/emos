# Cover Generator 动图化重构研究

来源:`wio-ki/moviepilot-plugins` `plugins.v2/mediacovergenerator` 与 `plugins.v3/mediacovergenerator`
(v3 为最新架构,核对提交 `58d2ac3b`,2026-12-14)。现有实现来自 `hbq0405/emby-toolkit`,仅输出静态 PNG。

## 上游核心架构

每款风格是一个 `Cover` 子类,渲染与动图编码分离:

```
Cover 子类
  prepare()      → 预计算循环中不变的图层(卡片、遮罩、标题块、取景后的素材)
  frame(phase)   → phase ∈ [0,1) 渲染循环中某一时刻的画面,返回 PIL Image
       │
       ├─ 静态封面 = frame(0) → JPEG(quality 92)
       └─ 动图 = 逐帧渲染 phase = i/total
             │
             ├─ 相邻帧 tobytes() 相同 → 合并成一帧、延长显示时长(GIF 帧差压缩靠这个)
             ├─ 每帧存 BMP 到临时目录,写 ffmpeg concat 清单(duration 逐帧指定)
             └─ ffmpeg -f concat → filter_complex 分两条路:
                   per-frame: palettegen stats_mode=single + paletteuse new=1 dither=none (干净,无噪点)
                   shared:    palettegen stats_mode=full   + paletteuse dither=bayer (兼容回退)
                 -fps_mode vfr 失败 → -vsync vfr → 再退共享调色板,共 4 组尝试
             └─ WebP 备选: ffmpeg rawvideo stdin 管道 → libwebp_anim,零临时磁盘 I/O,
                失败自动回退 GIF。preview_motion.py 还有 PIL 版 GIF→无损动态 WebP 转码。
```

动图三条设计约定(决定观感):

- 输出 GIF,各家 Emby 客户端都能显示
- `phase=0` 就是完整封面,只显示首帧的客户端看到的也是成品
- 大部分时间画面静止、只在转场运动;静止帧合并成一帧,体积才小、文字不闪

辅助动效工具(在 covers.py):`ease/ease_in_out/ease_out/ease_back`(缓动)、`beats`(把循环分成
count 拍,先停留再转场)、`bob/breathe`(微起伏/呼吸推拉)、`sweep/glass_sheen`(柔光扫过)。

## 模块清单与规模

| 模块 | 行数 | 作用 | 移植判定 |
| -- | -- | -- | -- |
| style/covers.py | 1582 | 8 款主风格 + 动效工具 + GIF/WebP 编码管线 | 核心 |
| style/catalog.py | 166 | 16 款风格注册表、TypeSpec 排版规格 | 核心 |
| style/typography.py | 314 | TitleLayout:缩放/折行/按笔画对齐/超采样 | 核心 |
| style/framing.py | 302 | Source/Picture 取景:比例匹配、人脸/内容窗口 | 核心 |
| style/faces.py | 214 | 纯 numpy LBP 级联人脸检测,无需 OpenCV | 核心 |
| style/cascades/\*.xml | 348K | 真人正脸/侧脸 + 动画脸 3 个模型 | 核心 |
| utils/color_helper.py | 291 | 主色提取、HSV、OKLCH | 核心 |
| style/poster_covers.py | 1128 | 海报系列风格 9-12(百叶/对开/月洞/展墙) | 可选 |
| style/extra_covers.py | 1339 | 扩展风格 13-16(焦距/叠影/胶卷/窥视) | 可选 |
| style/quality.py | 875 | 素材画质评分 + 风格协同匹配 + 多图重排 | 可选 |
| services/fonts.py | ~400 | 22 款命名字体解析与 GitHub 下载 | 需替换 |
| utils/preview_motion.py | 51 | 预览 GIF→动态 WebP 转码 | 不需要 |

## 与现有实现的差异

|  | 现有 (emby-toolkit 移植) | 上游 (moviepilot-plugins) |
| -- | -- | -- |
| 输出 | 静态 PNG 1920×1080 | 静态 JPEG / GIF / Animated WebP |
| 风格形态 | 函数,直接返回 bytes | Cover 类,prepare + frame(phase) |
| 风格数 | 3(single_1/single_2/multi_1) | 16 |
| 取景 | 简单居中裁剪 | 人脸检测 + 内容分布 + 完整海报兜底 |
| 标题 | 直接绘制 | TitleLayout:自适应缩放折行、笔画对齐、超采样 |
| 依赖 | 仅 PIL | PIL + numpy + ffmpeg 外部二进制 |
| 运行环境 | CLI(weekly workflow) | MoviePilot 插件(需剥掉 app.sdk.\* 耦合) |

## 现有消费方

- `just gen`(Justfile)→ weekly_cover_generator.yml 每周生成 `scifi/hot/trakt` 三张 PNG 提交到 `data/covers/`
- GitHub Actions ubuntu-latest 自带 ffmpeg;本地 macOS 需 `brew install ffmpeg`
- 上游字体来自 `https://raw.githubusercontent.com/wio-ki/MoviePilot-Plugins/main/fonts/`,需下载进仓库

## 移植方案（已实施，2026-12-18）

已全量移植 16 款风格。最终结构：

```
lib/cover_generator/
  main.py              CLI：收集图片 → 编号 staging → covergen 渲染 → 发布到 data/covers/
  covergen/
    render.py          编排层（原 create_cover 职责）：选色/构建风格/单文件封面字节
    fonts.py           标题字体解析（spec 按 CJK/拉丁选字）+ 风格 display 字体
    manifest.py        root manifest.json（task → 文件名）与双代留存清理
    sdk.py             logger 垫片，替代上游 app.sdk.logging
    style/             catalog(16 款注册表) + covers/poster_covers/extra_covers(全部设计)
                       + framing/typography/faces/quality + cascades/*.xml + 编码器
    utils/color_helper.py
  fonts/               9 款上游字体（目录实际引用的 7 款 + smiley/josefinsans 兔底），LFS
```

移植约定（便于后续同步上游）：

- style/\* 模块几乎逐字拷贝，仅重写 `app.*` 导入为包内相对导入（sed 一行完成）
- 编码器 encode_gif/encode_animated_webp 返回字节（上游返回 base64 供插件传输）
- design_for 注册表从 covers.py 移入 render.py（打破 covers↔poster↔extra 模块环，deslop module-cycle）
- quality.Assessment 增 note()/with_synergy() 收敛 reasons/score 的外部改写（deslop field-leak）
- 上游参数默认值同步：动图 400x225/15fps/12s/GIF/medium 减色；静态 720p

## 消费链（manifest 方案）

- The generator writes a single dated cover per run (`<task>-<yyMMdd>.gif`/`.webp`, or `.png` with `--no-animation`) directly under `data/covers/`.
- `data/covers/manifest.json` is a flat `task -> filename` map (e.g., `"hot": "hot-261218.gif"`).
- Each run retains the previous cover for that task (including legacy `data/covers/<task>.png` on the first dated run) to avoid broken links before downstream sync, and deletes older covers for the same task.
- `covers::cover_url(namespace)` reads `data/covers/manifest.json`, verifies the filename exists under `data/covers/`, and assembles `https://media.githubusercontent.com/media/bxb100/emos/refs/heads/main/data/covers/<file>` (falling back to legacy `<namespace>.png` otherwise).
- weekly workflow 增加 `Ensure ffmpeg` 步骤；.gitattributes 为 fonts 与 gif/webp 增加 LFS 规则

## 关键决策点（用户确认）

1. 风格范围：16 款全量（含 quality.py 选图评分、poster/extra 系列）
2. 输出映射：根目录 `data/covers/manifest.json`（扁平 `task -> 文件名`），由消费任务拼接完整媒体 URL；单次生成单一封面 `<task>-<yyMMdd>.<ext>`，保留上一代并清理更早封面
3. 格式行为：同步上游（默认 GIF，webp 失败自动回退）
4. CI：workflow 显式确保 ffmpeg；字体/动图走 LFS
5. 结构：上游生成逻辑做成 covergen lib，main.py 只做 CLI 编排
