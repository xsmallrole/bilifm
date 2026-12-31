# BiliFM

> 把你的 B 站观看历史变成一台豆瓣电台式的轻量级音乐收音机。

**BiliFM** 是一款基于 **Rust (Axum) + React 19 + SQLite** 构建的跨平台轻量音乐电台应用，桌面端基于 **Tauri v2**（支持 **macOS Apple Silicon** 与 **Windows**），移动端新增 **HarmonyOS（API 26）** 独立原生壳（内嵌 Rust N-API 动态库 + ArkWeb + AVSession 播控），同时内置同源 Web 服务，局域网或 Tailscale 下的任意浏览器扫码即可共享同一套电台界面与曲库。

---

## 核心特性

### 豆瓣电台式轻量体验
- **紧凑无边框毛玻璃卡片**：默认 `520 × 240 px` 卡片窗口，点击兆赫/设置平滑延展至 `520 × 540 px`，关闭默认最小化至系统托盘继续播放。
- **迷你桌面挂件**：一键切换 `340 × 68 px` 桌面迷你条，支持拖拽、滚轮调音量、点击微进度条跳转，并独立记忆普通卡片与迷你挂件的窗口位置。
- **三态窗口层级**：支持在「普通窗口 / 置顶悬浮 / 贴桌面沉底」间循环切换。
- **经典三核心交互**：❤️ 红心加权、🗑️ 垃圾桶拉黑（附 4 秒撤销 + 一键拉黑该 UP 主）、⏭️ 切歌（15 秒内切歌自动降权）。
- **原生媒体键接管**：桌面与浏览器端接入 `Media Session API`（支持 macOS 控制中心、Windows 媒体悬浮条与手机锁屏切歌/封面展示）；鸿蒙端额外接入原生 `AVSession` 与 `AUDIO_PLAYBACK` 后台长时任务，息屏或切后台持续连播。

### 六大兆赫（MHz）与智能调度
| 兆赫 | 说明 |
| :--- | :--- |
| **私人兆赫** | 全部有效短歌（< 15 分钟）按权重与 30 天新鲜度加权随机播放 |
| **探索发现** | 以你的红心/高权曲目为种子，从 B 站关联推荐中严选未听新歌；点红心或播完自动收入私人兆赫 |
| **红心兆赫** | 仅播放你点过红心的收藏曲目 |
| **翻唱与现场** | 翻唱、音乐现场、演奏、MV 分区 |
| **ACG 与原声** | 原创音乐、VOCALOID、影视/游戏 OST、BGM 等 |
| **长音频 / 合集** | ≥ 15 分钟的歌单合集与长音频，与短歌电台隔离不打断节奏 |

### 自动清洗 + 手动导入 + 抗风控
- **增量历史同步**：B 站扫码登录，每 15 分钟后台增量同步观看历史，首屏完整扫描防漏抓；内置两级过滤（白名单音乐分区 + 跨分区 OST/BGM/翻唱正则捞回）并支持自定义屏蔽/捞回关键词。
- **冷启动快速加歌**：支持直接粘贴 BV 号 / 视频链接 / `b23.tv` 短链导入单曲或多 P 合集，支持一键读取并导入个人收藏夹或公开收藏夹。
- **零第三方 SDK 裸调**：全部 B 站官方接口由 Rust `reqwest` 直接调用，自动补齐 `buvid3`/`buvid4` 并内置 WBI 签名。

### 大会员高阶音质与零拷贝流式代理
- **三级音质自动回落**（仅登录大会员账号时激活）：**杜比全景声（E-AC-3）→ Hi-Res 无损（FLAC）→ 标准高码率 AAC**；非大会员账号固定使用标准高码率 AAC。
- **原生 HTTP `Range` 代理**：前端与手机端统一请求内嵌 Axum HTTP 服务（默认 `127.0.0.1:18420`，冲突自动顺延），流式零拷贝透传音频与 `Range` 拖拽，优先调度官方 UPOS CDN 节点，自动切换备用链路。
- **局域网 / Tailscale 手机收听**：设置页一键热切换 `0.0.0.0` 监听并生成访问二维码，可选 4–6 位 PIN 访问口令（本机回环始终免密），手机端自动切换竖屏电台布局与 PWA 支持。

---

## 架构概览

```text
┌──────────────────────────────────────────────────────────────────────┐
│  Tauri v2 桌面壳 (macOS / Windows) │ HarmonyOS API 26 原生壳 (ArkTS)  │
│  ┌──────────────────────────┐      │ ┌────────────────────────────┐  │
│  │  原生 WebView (React 19)  │      │ │  ArkWeb + AVSession 播控    │  │
│  │  + 局域网手机浏览器        │      │ │  + AUDIO_PLAYBACK 后台保活  │  │
│  └────────────┬─────────────┘      │ └─────────────┬──────────────┘  │
│               └─────────────────┬──┘───────────────┘                 │
│                                 ▼ HTTP (含 Range 流式代理)            │
│  ┌────────────────────────────────────────────────────────────────┐  │
│  │     共享 Rust Axum 核心 (桌面内嵌 / 鸿蒙 N-API .so / 独立服务)    │  │
│  │  • rust-embed 托管前端静态资源       • WBI 签名 & B 站接口裸调    │  │
│  │  • 15 分钟增量同步 & 探索发现引擎     • PIN Cookie 鉴权中间件     │  │
│  └──────────────────────────────┬─────────────────────────────────┘  │
│                                 ▼                                    │
│                      SQLite (rusqlite bundled, WAL)                  │
└──────────────────────────────────────────────────────────────────────┘
```

更详细的数据表、过滤规则、API 契约与调度算法见 [SPEC.md](SPEC.md)。

---

## 目录结构

```text
bilifm/
├── SPEC.md                     # 技术架构与功能规格书
├── CHANGELOG.md                # 版本变更记录（SemVer）
├── .github/workflows/          # GitHub Actions 跨平台打包工作流
├── src/                        # React 19 + TypeScript + Tailwind CSS v4 前端
│   ├── api/client.ts           # HTTP API 客户端与流式 URL 构建
│   ├── components/
│   │   ├── RadioCard.tsx       # 520×240 电台主卡片（含窄屏竖版适配）
│   │   ├── MiniWidget.tsx      # 340×68 迷你桌面挂件
│   │   ├── ChannelDrawer.tsx   # 六兆赫切换、挖掘新歌与手动/收藏夹导入
│   │   ├── SettingsPanel.tsx   # 账号、大会员音质、局域网扫码/PIN、过滤词与黑名单
│   │   ├── LoginModal.tsx      # B 站扫码登录弹窗
│   │   └── PinGate.tsx         # 局域网非本机 PIN 验证界面
│   ├── hooks/useRadioPlayer.ts # HTML5 Audio、感知音量曲线、音质降级、预抽队列与 MediaSession
│   ├── tauriBridge.ts          # Tauri 窗口/托盘 IPC 封装（浏览器端自动降级）
│   └── harmonyBridge.ts        # HarmonyOS ArkWeb JS 桥接（AVSession 同步与外链跳转）
├── harmony/                    # HarmonyOS API 26 (Stage 模型) 原生应用工程
│   ├── native-rust/            # Rust + C N-API 桥接，交叉编译为 arm64-v8a libbilifm_ohos.so
│   ├── entry/src/main/ets/     # EntryAbility、ArkWeb 承载页、AVSession 与后台保活控制器
│   └── scripts/build-harmony.sh # 一键构建脚本（前端 -> Rust ARM64 -> hvigorw HAP）
└── src-tauri/                  # Tauri v2 + 共享 Rust Axum 核心（desktop feature 可选）
    └── src/
        ├── main.rs / desktop.rs # 桌面入口、无边框毛玻璃窗口、迷你模式与系统托盘
        ├── bin/bilifm-server.rs # 无头独立后端入口（支持直接浏览器调试）
        ├── server.rs           # Axum REST 路由、端口自动顺延与监听热重启
        ├── db.rs               # SQLite 建表迁移、曲库读写与加权随机抽签
        ├── sync.rs             # 定时增量同步、探索发现挖掘与大会员状态缓存
        ├── proxy.rs            # Range 零拷贝音频代理、UPOS 优选与封面代理
        ├── pin.rs              # 局域网访问 PIN 鉴权中间件
        └── bili/               # WBI 签名、B 站官方 API 裸调与音乐过滤规则
```

---

## 本地开发与构建

### 环境依赖
- **Node.js** `>= 20`（推荐 22）
- **Rust** stable 工具链（`rustup` / `cargo`）
- **macOS**：Xcode Command Line Tools
- **Windows**：Visual Studio C++ Build Tools + WebView2 Runtime
- **HarmonyOS（API 26，可选）**：DevEco Studio 26.0.1+（含 OpenHarmony API 26 SDK）+ `rustup target add aarch64-unknown-linux-ohos`

### 1. 安装前端依赖并启动开发模式

```bash
npm install
npm run tauri:dev
```

### 2. 无头后端 + 浏览器独立调试（不启动桌面壳）

```bash
# 构建前端资源（rust-embed 编译期需要 dist/ 目录）
npm run build

# 启动独立 HTTP 服务（数据默认存放在 ./data/bilifm.db）
cargo run --manifest-path src-tauri/Cargo.toml --bin bilifm-server
```

启动后在浏览器访问 `http://127.0.0.1:18420` 即可调试完整功能。

### 3. 运行单元测试

```bash
npm run build
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

### 4. 打包桌面安装包

```bash
npm run build
npx tauri build
```

构建产物位于 `src-tauri/target/release/bundle/`（macOS 为 `.app` / `.dmg`，Windows 为 `.exe` / `.msi`）。仓库同时内置了 `.github/workflows/release.yml`，推送形如 `v0.6.0` 的标签时会自动构建 macOS (Apple Silicon) 与 Windows (x64) 安装包并发布到 GitHub Release。

### 5. 编译与运行 HarmonyOS（API 26）版本

```bash
# 首次安装 OpenHarmony ARM64 Rust 编译目标
rustup target add aarch64-unknown-linux-ohos

# 一键构建前端、交叉编译 libbilifm_ohos.so 并打包 API 26 HAP
# 若 DevEco Studio 不在默认路径，可通过 DEVECO_HOME 指定
./harmony/scripts/build-harmony.sh release
```

构建完成后产出未签名安装包 `harmony/entry/build/default/outputs/default/entry-default-unsigned.hap`。如需真机或模拟器运行：
1. 使用 DevEco Studio 打开 `harmony/` 目录；
2. 连接鸿蒙真机或启动 ARM64 模拟器后，在 **File → Project Structure → Signing Configs** 勾选 **Automatically generate signature** 自动配置调试签名；
3. 点击 **Run** 即可安装运行（支持手机、平板与 2in1 设备，数据库保存在应用沙箱 `filesDir/bilifm.db`）。

---

## 隐私与安全说明

- **完全本地运行**：B 站登录 Cookie（`SESSDATA` 等）、观看历史曲库、红心与设置均只保存在本机 SQLite 数据库中（桌面端位于系统应用数据目录，Unix 权限为 `0600`），不向任何第三方服务器上传数据。
- **默认仅本机监听**：默认仅绑定 `127.0.0.1:18420`；开启局域网访问时建议同时配置 4–6 位 PIN 口令。
- **按需解析音频直链**：历史同步与收藏夹导入阶段不批量解析音频流，仅在播放或预热下一首时按需请求，降低接口风控风险。

---

## 免责声明与许可

本项目仅供个人学习与自用研究，请遵守 Bilibili 服务条款及音频内容版权规范，切勿用于批量爬取或商业用途。

本项目基于 [MIT License](LICENSE) 开源。
