# Cover Generator Rust 重构总结报告

本文总结将 `lib/cover_generator`（Python，6,637 行）完整重构为纯安全 Rust 工作区库 `crates/cover-gen` 并集成至 `emos generate_cover` 子命令的架构设计、关键技术选型与实测性能对比。

## 1. Python 基线性能剖析

以 Style 8（扇面 `scifi`，400×225、15 fps、12s、共 180 帧）作为基线测量，单张动态封面约 **12.8s**（三张 `scifi` / `hot` / `trakt` 约 **38s**），瓶颈分布如下：

| 阶段 | Python 基线耗时 | 占比 | 主要瓶颈 |
| :- | :- | :- | :- |
| 素材加载 `load` | ~0.27s | 2% | 串行解码与缩略 |
| 预处理 `prepare` | ~8.81s | 69% | `Source.heads` 懒加载触发单线程 NumPy LBP 级联检测（最多 8 图 × 3 级联 × 缩放积分图） |
| 帧渲染 `180frms` | ~1.69s | 13% | Pillow / NumPy 逐帧串行合成 |
| 编码 `ffmpeg` | ~2.05s | 16% | 写入 ~76 张 BMP 临时文件并拉起 `ffmpeg` 外部进程做 `palettegen` |
| **单张总计** | **~12.8s** | **100%** | — |

## 2. 前后架构对比

### 2.1 工程与运行时链路

```mermaid
flowchart LR
    subgraph Before["重构前 Python + ffmpeg"]
        PYCLI["uv run main.py"] --> PYCV["Python covergen 16 styles"]
        PYCV --> PYNP["Single-thread NumPy LBP + PIL"]
        PYNP --> BMP["Temp BMP Disk I/O"]
        BMP --> FFM["External ffmpeg Subprocess"]
    end

    subgraph After["重构后 纯安全 Rust 统一二进制"]
        RSCLI["emos generate_cover"] --> CG["cover-gen Crate 16 styles"]
        CG --> PARLBP["Rayon Parallel Zero-Alloc LBP"]
        CG --> SWASH["swash CFF/TTF Typography"]
        CG --> SKIA["tiny-skia + fast_image_resize SIMD"]
        PARLBP --> QNT["WEBP libwebp + GIF Quantette"]
        SWASH --> QNT
        SKIA --> QNT
    end
```

### 2.2 模块分层重构（`deslop-please` 零债务设计）

初版实现存在 7 处架构坏味道（`emos::cli` ↔ `emos::commands` 循环依赖、`CoverContext` / `Source` 字段泄露、`cover_gen::gfx` 浅模块堆积）。按正交关注点拆分后，全部消除至 0 错误：

```mermaid
flowchart TD
    CLI["emos::cli 解析参数与参数校验"] -->|"单向 Request"| CMD["emos::commands 调度执行"]
    CMD --> LIB["cover_gen 门面与发布管线"]

    LIB --> VISION["vision 并发加载 + LBP 人脸/人眼取景"]
    LIB --> TEXT["text swash 字形光栅化 + 版式布局"]
    LIB --> STYLES["styles 16 种封面风格与帧状态去重"]
    LIB --> ENCODE["encode PNG / Animated WebP / GIF"]
    LIB --> MANIFEST["manifest 日期清单与两代滚动清理"]

    STYLES --> GFX["gfx 像素混合与投影"]
    STYLES --> CANVAS["canvas tiny-skia 矢量与徽章"]
    STYLES --> FILTER["filter 模糊、对比度、流光滤镜"]
    STYLES --> WARP["warp SIMD 缩放、单应透视与双线性变形"]
    STYLES --> COLOR["color HSV / OKLCH 与直方图主色提取"]
```

## 3. 核心工程决策

1. **纯安全 Rust（`unsafe_code = "deny"`）**：全工作区禁用 `unsafe`，全部图形与编码均通过安全抽象完成。
2. **字体光栅化选型 `swash`**：内置的 `glowbold.otf`、`glowheavy.otf`、`serifblack.otf` 均为 OpenType CFF（`.otf`）字体，`swash` 原生支持 CFF 与 TrueType `.ttf` shaping、kerning 与精确墨迹边界度量；因此彻底移除了未使用的 `josefinsans.woff2`。
3. **并发预热 + 零分配 LBP 人脸检测**：基于 `roxmltree` 解析 OpenCV LBP XML 并通过 `OnceLock` 缓存级联器；单窗口检测零堆分配直接查积分图与 `u32` 8-word bitset；在构建封面风格前用 Rayon 并发预热所有加载素材的 `Source::heads()` 缓存。
4. **纯内存高清 Animated WebP 与无抖动 GIF 编码（零 `ffmpeg`）**：
    - 先通过可选 `Cover::state_key` 跳过静态保持帧的重复渲染；
    - Rayon 并行渲染唯一帧并立即折叠相邻完全一致的帧、累加时长；
    - 默认通过 `webp-animation`（封装 `libwebp`）在 `ColorMode::Rgb` 下进行有损 Animated WebP 编码（`quality = 80.0`、`segments = 2`），默认输出 **`960x540` @ `15fps`**，以 24-bit 真彩与帧间压缩消除 GIF 窄分辨率与暗部色带问题（并支持 `--format gif` 回退与任意 `WxH` 分辨率）；
    - GIF 模式则由 Rayon + `quantette`（Wu 算法 + `ditherer(None)` + 局部调色板）在无临时磁盘文件下直接生成紧凑 GIF。
5. **Release 热点优化配置**：全局保持 `opt-level = "z"` + LTO（最终单二进制 `7.66 MB`），同时对 `cover-gen`、`fast_image_resize`、`quantette`、`tiny-skia`、`gif`、`webp-animation`、`libwebp-sys2` 单独启用 `opt-level = 3`。

## 4. 实测 Benchmark（Release LTO 构建）

测试环境：macOS，`./target/release/emos generate_cover`，输入 `data/covers/{scifi,hot,trakt}` 真实海报集（15fps、12.00s、Style 8 扇面）。

### 4.1 同一基线分辨率对比（`400x225` GIF vs Python 基线）

| 任务 | 标题 | 冷启动首跑 | 热跑耗时 | 相对 Python 12.8s 加速 | 输出文件 | 分辨率与帧数 |
| :- | :- | :- | :- | :- | :- | :- |
| `scifi` | `科幻` / `Sci-fi` | 1.481s | 0.872s | **14.7x** | `scifi-261218.gif` (2.84 MB) | 400×225 / 76 帧 / 12.00s |
| `hot` | `热门追更` / `Hot` | 0.845s | 0.855s | **15.0x** | `hot-261218.gif` (2.68 MB) | 400×225 / 76 帧 / 12.00s |
| `trakt` | `热门趋势` / `Trending` | 0.826s | 0.814s | **15.7x** | `trakt-261218.gif` (2.81 MB) | 400×225 / 76 帧 / 12.00s |
| **三张合计** | — | **3.152s** | **2.541s** | **~15.0x** | 体积较 Python (3.2–3.4 MB) 缩小 ~16% | — |

### 4.2 默认高清 Animated WebP（`960x540`，像素量 5.76x，`libwebp-sys2 -O3` + `quality=80` + `segments=2`）

| 任务 | 标题 | 首轮耗时 | 次轮热跑耗时 | 输出文件（24-bit 真彩无色带） | 分辨率与帧数 |
| :- | :- | :- | :- | :- | :- |
| `scifi` | `科幻` / `Sci-fi` | 8.533s | 7.563s | `scifi-261218.webp` (4.11 MB) | 960×540 / 76 帧 / 12.00s |
| `hot` | `热门追更` / `Hot` | 7.427s | 7.337s | `hot-261218.webp` (3.48 MB) | 960×540 / 76 帧 / 12.00s |
| `trakt` | `热门趋势` / `Trending` | 7.494s | 7.460s | `trakt-261218.webp` (3.92 MB) | 960×540 / 76 帧 / 12.00s |
| **三张合计** | — | **23.455s** | **22.360s** | 5.76 倍像素下仍快于 Python 400×225 约 1.7 倍 | — |

## 5. CI 与构建精简

- 删除 `lib/cover_generator/` 整个 Python 目录及 `.gitattributes` 旧字体规则。
- `.github/workflows/weekly_cover_generator.yml` 移除 `astral-sh/setup-uv` 与 `apt install ffmpeg` 步骤，直接由预构建的 `emos` 二进制执行 `generate_cover`。
- `crates/cover-gen/assets/{fonts,cascades}` 在运行时解析并在 Git LFS 中跟踪，无需每次工作流重编译。
