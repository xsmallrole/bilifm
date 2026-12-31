# Changelog

All notable changes to **BiliFM** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) starting from `0.5.0`.

## [0.6.0] - 2027-01-01

### Added
- **HarmonyOS（API 26）原生版本**：新增完整 `harmony/` Stage 模型工程（`targetSdkVersion: 26.0.1`、`compatibleSdkVersion: 26.0.0`，支持 `phone` / `tablet` / `2in1` 设备），实现免 PC 独立运行。
- **内嵌 Rust N-API 动态库 (`libbilifm_ohos.so`)**：新增 `harmony/native-rust` 交叉编译模块（`aarch64-unknown-linux-ohos`），复用全部 Axum 后端、SQLite 曲库、WBI 签名与 Range 流式音频代理，仅依赖系统 `libace_napi.z.so`、`libhilog_ndk.z.so` 与 `libc.so`，前端静态资源编译期打包内置。
- **系统播控与后台音频保活**：接入 `@kit.AVSessionKit`（播控中心/锁屏/蓝牙耳机控制播放、暂停、切歌、拖拽进度与封面元数据展示）与 `@kit.BackgroundTasksKit`（`AUDIO_PLAYBACK` 后台长时任务），熄屏或切后台不中断听歌。
- **ArkWeb 与前端鸿蒙桥接**：新增 `src/harmonyBridge.ts`，支持 ArkWeb 免手势自动连播、外链（原视频 / B 站授权链接）跳转系统浏览器或 B 站 App，以及鸿蒙端一键跳转授权登录入口。
- **一键构建脚本**：新增 `harmony/scripts/build-harmony.sh`，自动完成前端构建、Rust ARM64 交叉编译、符号裁剪与 `hvigorw assembleHap` 打包。

### Changed
- **Rust 核心与桌面壳解耦**：在 `src-tauri/Cargo.toml` 中将 `desktop`（Tauri）改为默认可选 feature，使桌面端与鸿蒙端 100% 共享同一套核心后端代码而互不影响。

## [0.5.0] - 2026-12-30

### Added
- **探索发现 MHz (`discover`)**：基于红心与常听高权曲目作为种子，调用 B 站关联推荐接口进行严格音乐筛选（60–600s、排除付费/杂谈/Reaction/访谈），与私人曲库完全隔离；点红心或听完（≥80%）自动收入私人兆赫，切歌则移出推荐池且不重复推荐。
- **大会员高阶音质三级回落**：登录大会员账号后自动按 **杜比全景声（E-AC-3）→ Hi-Res 无损（FLAC）→ 标准高码率 AAC** 顺序回落；客户端自动探测编解码能力，并在播放报错时按档位平滑降级。非大会员账号自动锁定标准 AAC。
- **桌面毛玻璃小窗与迷你挂件**：支持 `520 × 240` 无边框毛玻璃电台卡片（抽屉展开 `520 × 540`）、`340 × 68` 迷你桌面挂件、普通 / 置顶悬浮 / 贴桌面沉底三态窗口层级，以及独立位置记忆与系统托盘双向联动。
- **多源曲库与冷启动导入**：支持 B 站扫码登录、15 分钟增量历史同步、两级音乐过滤、单曲/多 P BV 号导入、收藏夹一键导入、多 P 一键展开及 UP 主拉黑/解封。
- **局域网 / Tailscale 手机端访问**：前后端同源、内嵌静态资源；支持热切换 `127.0.0.1 ↔ 0.0.0.0`、端口冲突自动顺延、局域网扫码二维码与可选 4–6 位 PIN 访问口令。

### Fixed
- **流式代理稳定性**：移除流式音频正文的固定 30 秒读取超时（仅保留 10 秒建连与 15 秒首包响应头超时），开启 TCP keepalive 与连接池，并优先选择官方 UPOS CDN 节点，消除长时回压导致的断流。
- **渲染与媒体会话优化**：全局缓存编解码能力探测结果，拆分并节流 `MediaSession` 更新频率，避免高频 `timeupdate` 触发多余的跨进程通信。
- **macOS 音量与休眠兼容**：引入感知音量曲线（`v^2.4`）、长暂停/休眠后自动重建 `<audio>` 实例与播放前静音校准，解决 macOS WKWebView 长时间暂停后恢复播放音量失控的问题。
- **历史同步首屏重叠保护**：增量同步始终完整扫描最新一页（30 条），避免重复观看旧视频时被游标提前截断。
