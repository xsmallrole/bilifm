# BiliFM — B 站观看历史音乐电台技术规格书

> 本文档与当前 **`v0.6.0`** 实现保持同步，描述 BiliFM 的架构边界、界面规格、推荐/过滤算法、数据模型与接口契约。

## 1. 技术栈与项目边界

| 模块 | 选型 | 说明 |
| :--- | :--- | :--- |
| **桌面壳** | Tauri v2 (Rust) | 原生 WebView（macOS WKWebView / Windows WebView2），支持无边框毛玻璃小窗、迷你桌面挂件、系统托盘与跨平台打包（通过 Cargo `desktop` feature 与核心后端解耦） |
| **鸿蒙壳** | HarmonyOS API 26 (ArkTS Stage + ArkWeb) | 独立移动端/平板/2in1 原生壳，通过 N-API 动态库 `libbilifm_ohos.so` 进程内拉起同一套 Rust Axum 服务，接入 `AVSession` 播控与 `AUDIO_PLAYBACK` 后台长时任务 |
| **内嵌后端** | Rust + `axum` + `reqwest` + `tokio` | 随桌面应用或鸿蒙进程启动的异步 HTTP 服务（亦支持独立无头二进制 `bilifm-server`），负责 B 站接口调用、WBI 签名、定时同步、探索发现挖掘、收藏夹/单曲导入与音频流代理 |
| **持久化** | SQLite（`rusqlite` 开启 `bundled` 特性） | 单文件存储，桌面端使用 Tauri `app_data_dir()`，鸿蒙端使用应用沙箱 `filesDir/bilifm.db`（独立后端模式默认 `./data/bilifm.db`），Unix 侧文件权限设 `0600`，避免外部动态库依赖 |
| **前端** | React 19 + TypeScript + Vite + Tailwind CSS v4 | 构建产物由 `rust-embed` 打进后端二进制，桌面 WebView 与手机浏览器访问同一份静态资源 |
| **二维码渲染** | 前端 `qrcode` 库 | 后端仅返回 B 站登录 URL 与局域网访问地址，不在 Rust 侧引入图片编解码依赖 |

**硬性约束：**
* **禁止引入任何第三方 B 站 SDK**，所有 B 站官方接口均使用 `reqwest` 裸调。
* **禁止在历史同步/收藏夹导入/探索挖掘阶段批量解析音频直链**，仅在播放/预加载下一首时按需请求 `playurl`。
* **音频代理禁止整首缓存在内存**，必须零拷贝流式转发并完整透传 HTTP `Range` 请求头。
* **端口与网络绑定**：
  * 默认尝试绑定 `127.0.0.1:18420`；若端口被占用，**自动向后顺延寻找空闲端口**（最多探测 100 个端口），Tauri 桌面壳动态加载实际监听端口，设置面板展示当前实际端口与可扫码访问地址。
  * 设置中提供「允许局域网 / Tailscale 访问」开关，切换时**热重启内嵌 HTTP Server 监听地址**（`127.0.0.1` ↔ `0.0.0.0`），无需重启桌面应用。
  * **PIN 访问口令机制**：可选 4–6 位数字口令。本机回环地址（`127.0.0.1` / `::1`）始终免密放行；非回环外部设备首次访问时通过 `POST /api/auth/pin` 验证口令，由后端种下 `HttpOnly; SameSite=Lax` 会话 Cookie，统一鉴权 REST API、`<audio>` 音频流与 `<img>` 封面代理。
* **双端独立播放**：桌面端与手机端共享同一份 SQLite 曲库、红心、黑名单与设置，各自独立维护当前播放状态与本地音量/上次兆赫。

---

## 2. 界面形态与交互规格（豆瓣电台范式）

### 2.1 桌面端窗口、挂件与托盘行为
* **完整电台卡片**：默认 **520 × 240 px** 无边框毛玻璃卡片（macOS `Effect::HudWindow` / Windows `Effect::Acrylic`，带顶部自定义拖拽条）；点击顶部「兆赫 / 设置」按钮时，窗口平滑向下延展至 **520 × 540 px**，收起后恢复 240 px。
* **迷你桌面挂件**：支持一键切换为 **340 × 68 px** 紧凑迷你条（拖拽把手、46×46 封面播放钮、歌名/UP主/时间、红心、下一首、窗口层级切换、展开还原及底部微进度条），支持滚轮调节音量，并独立持久化普通卡片与迷你挂件的屏幕坐标（启动时校验多屏可见性）。
* **三态窗口层级**：支持在「普通窗口 (`normal`) → 置顶悬浮 (`top`) → 贴桌面沉底 (`desktop`)」间循环切换并持久化。
* **系统托盘菜单**：显示当前曲名（截断前 20 字）、播放/暂停、下一首、红心、立即同步历史、切换迷你挂件/完整卡片、显示主窗口、彻底退出；点击关闭按钮默认最小化到托盘继续后台播放。
* **媒体键接管**：前端接入 `Media Session API`（注册 `play`、`pause`、`nexttrack`、`seekto` 及封面/歌名/UP主元数据），并将进度同步节流至 ≤ 1 次 / 2 秒，降低系统 XPC 开销。
* **音量体验与 WKWebView 稳定性**：
  * 采用感知音量曲线（`gain = slider^2.4`），让低音量区间在专业声卡/高敏耳机下具备细腻调节能力。
  * 针对 macOS WKWebView 休眠或长暂停（≥ 15 秒）后 `AVPlayer` 音量失步问题，采用「播放前静音写入 → 轻量数值微调（`±0.001`）绕过 WebKit 短路 → 播放就绪后安全解静音」及长暂停/休眠自动重建 `<audio>` 实例机制。

### 2.2 卡片布局、按钮状态机与极简抽屉
主视图左右分栏：左侧 **178 × 178 px** 方形裁剪封面（悬停显示播放/暂停遮罩及「打开原视频」外链图标）；右侧自上而下依次为：
1. **标题行**：两行截断歌名 + UP 主名 + 当前所属兆赫标签；按曲目状态显示 `探索`（悬停展示种子歌曲）、`Dolby` / `Hi-Res` 当前音质徽标；多 P 稿件显示 `P3/12` 徽标，点击一键展开导入全部分 P。
2. **进度与音量条**：极细可拖拽进度条（当前时间 / 总时长）+ 桌面端内联音量滑块（支持拖拽与滚轮调节）。
3. **豆瓣经典三核心交互键**：
   * **❤️ 红心（切换）**：标记 `is_liked = 1`，权重加分；若当前为「探索发现」曲目则同时自动收入私人兆赫。
   * **🗑️ 垃圾桶（核心去噪）**：单击立即切歌并将当前曲目设为 `status = 'blocked'`；卡片右下角弹出 4 秒轻提示（Toast），附带「撤销」与「拉黑 UP 主」按钮。
   * **⏭️ 下一首**：立即切歌；若已播放时长 `< 15` 秒触发降权逻辑；若为「探索发现」曲目则移出待听推荐池且不再重复推荐。
4. **顶部微状态栏**：左侧为当前兆赫下拉切换；右侧为登录/同步状态灯（绿点正常 / 呼吸灯同步中 / 红点 Cookie 失效）、手动同步、窗口层级切换、迷你挂件切换、设置抽屉、最小化到托盘。
5. **极简抽屉（纯电台盲听）**：
   * **兆赫与导入 Tab**：2×3 对称网格展示 6 个兆赫（含可用曲目统计与「挖新歌」快捷按钮）、单曲/多 P BV 号或短链导入、一键读取并导入个人/公开收藏夹。
   * **设置 Tab**：B 站账号信息、大会员高阶音质回落开关（含本机编解码探测状态）、局域网/Tailscale 访问开关与扫码二维码、可选 4–6 位访问 PIN、自定义降噪/捞回关键词、已拉黑 UP 主列表与一键解封。

### 2.3 手机端响应式适配与预抽连播
* 视口宽度 `< 560 px` 时自动切换为竖屏电台卡片：居中大封面、大尺寸触控按钮、底部抽屉切换兆赫与设置，附带 PWA `manifest.json`。
* **前端 1 首预抽队列**：播放当前曲目时提前调用 `/api/radio/next?channel=...&exclude={currentId}` 预抽 1 首 `nextTrack` 并调用 `/api/radio/prefetch` 预热直链缓存，切歌与自然播完时零延迟切换 `<audio>.src`。
* **启动恢复**：各终端通过 `localStorage` 独立记住上次兆赫、音量与最后一首歌，重新打开默认处于暂停态。

### 2.4 HarmonyOS（API 26）原生集成规范
* **进程内 Rust 引擎**：`EntryAbility.onCreate` 调用 `libbilifm_ohos.so` 导出的 `startServer(filesDir + '/bilifm.db')`，同步完成端口绑定并在后台 2 线程 Tokio 运行时启动完整 Axum 服务；`onDestroy` 调用 `stopServer()` 优雅回收。
* **ArkWeb 承载与桥接**：`Index.ets` 加载 `http://127.0.0.1:<port>/`，关闭媒体播放手势限制（`mediaPlayGestureAccess(false)`）以保障后台自动连播；通过 `javaScriptProxy` 注入 `window.bilifmHarmony`（`updateMetadata` / `updatePlaybackState` / `openExternalUrl`），外链跳转自动交由系统浏览器或 B 站 App 处理。
* **播控中心与后台保活**：`MediaSessionController.ets` 创建并激活 `AVSession`（`audio` 类型），接收锁屏/播控中心/蓝牙耳机发出的 `play`、`pause`、`playNext`、`seek` 事件回传 ArkWeb；播放时申请 `backgroundTaskManager.BackgroundMode.AUDIO_PLAYBACK` 长时任务（暂停 30 秒后自动释放以节省电量），并在 `module.json5` 声明 `audioPlayback` 与 `ohos.permission.KEEP_BACKGROUND_RUNNING`。

---

## 3. 曲库数据源、过滤规则与电台调度算法

### 3.1 历史同步与两级音乐过滤
历史同步默认每 **15 分钟**后台执行一次，支持手动触发。增量同步采用**首屏完整重叠扫描**策略（始终完整扫完第 1 页 30 条，第 2 页起遇到 `view_at <= last_synced_view_at` 即停止），避免重看旧视频时漏抓；首次初始化最多回溯 20 页（约 600 条，页间随机延迟 500–900 ms）。

对接口返回的每条 `history.business == "archive"` 记录执行过滤：
1. **硬排除检查**：`bvid` 为空或 `cid <= 0`；UP 主在 `blocked_authors` 中；`(bvid, cid)` 已为 `blocked` 或 `unavailable`；观看进度无效（`progress != -1 && progress < 20`）；总时长 `< 45` 秒。
2. **音乐命中判定（满足其一即入库）**：
   * **一级（子分区白名单）**：`tag_name` 命中 `["原创音乐", "翻唱", "演奏", "VOCALOID·UTAU", "音乐现场", "MV", "电音", "音乐综合", "鬼畜调教", "人力VOCALOID", "AI音乐"]`，且标题不含默认降噪词（`["乐理", "教程", "教学", "评测", "开箱", "盘点", "锐评", "解析", "声乐课"]`）及用户自定义降噪词。
   * **二级（跨分区捞回）**：标题命中正则 `(?i)(OST|BGM|Cover|翻唱|主题曲|片头曲|片尾曲|插曲|完整版|纯音乐|音乐合集|Live|MV|Vocal|钢琴版|吉他弹唱)` 或用户自定义捞回词，且观看完成度 ≥ 50%（或 `progress == -1`）。
3. **频道自动打标**：`duration >= 900` 秒 → `long_mix`；`tag_name` 属 `["翻唱", "音乐现场", "演奏", "MV"]` → `live_cover`；其余 → `acg_other`。

### 3.2 探索发现 MHz（以歌推歌）
* **种子选取**：从非 `recommend` 的有效曲库中按权重抽取最多 3 首种子（红心曲目 3 倍加权，同 UP 主去重，维护最近 24 首种子环缓冲避免重复拉取）。
* **严格筛选**：调用 `archive/related` 获取关联视频，过滤已入库 `bvid`、黑名单 UP 主、付费稿件（`pay`/`ugc_pay`/`arc_pay`）、时长超出 `60–600` 秒范围、以及额外杂谈屏蔽词（Reaction、访谈、幕后、花絮、录播、乐评等）；每次挖掘每种子最多收 8 首、单轮上限 20 首。
* **曲库隔离与自动转正**：探索曲目以 `source = 'recommend'` 入库，完全不混入私人/分类兆赫与常规曲库计数；用户**点红心**或**完整播完（≥ 80%）**后自动升级为 `source = 'discover_saved'` 并收入私人与对应分类兆赫；用户跳过则增加 `skip_count` 移出推荐池（仍保留记录以防重复推荐）。

### 3.3 手动导入（解决冷启动）
* **单曲 / 多 P 导入**（`POST /api/import/video`）：支持 BV 号、完整链接或 `b23.tv` 短链，可选一次导入全部分 P。
* **收藏夹导入**（`GET /api/bili/fav-folders` + `POST /api/import/fav`）：列出本人自建收藏夹或粘贴公开收藏夹链接/ID，分页导入有效视频（单次最多 20 页 ≈ 400 首）。
* **过滤豁免**：手动导入跳过观看时长与关键词过滤；若曲目曾为 `blocked`/`unavailable`/`recommend`，手动导入将激活或转正。

### 3.4 六大兆赫（MHz）与加权抽签
* **私人兆赫 (`personal`)**：全部 `status = 'active'`、`source != 'recommend'` 且 `duration < 900` 秒的曲目。
* **探索发现 (`discover`)**：`status = 'active'`、`source = 'recommend'` 且 `skip_count = 0` 的待听推荐曲目（余量不足时同步补仓，余量 ≤ 5 时后台预挖）。
* **红心兆赫 (`liked`)**：`is_liked = 1` 且 `status = 'active'`。
* **翻唱与现场 (`live_cover`)**：`channel_tag = 'live_cover'`、`source != 'recommend'`。
* **ACG 与原声 (`acg_other`)**：`channel_tag = 'acg_other'`、`source != 'recommend'`。
* **长音频 / 合集 (`long_mix`)**：`channel_tag = 'long_mix'`、`source != 'recommend'`。

每首新入库曲目初始 `weight = 100.0`（范围 `[10.0, 500.0]`）：播完 `+15`，点红心 `+60`，15 秒内切歌 `-25`。抽签排除 `exclude` 与近期已播曲目（最多排除 20 首；总量不足 25 首时排除 `floor(N / 2)` 首），最近 30 天内观看/导入曲目乘以 `1.4` 新鲜度系数后加权随机抽样。

---

## 4. SQLite 数据表结构

应用启动时自动建表与幂等迁移（开启 `PRAGMA journal_mode = WAL;` 与 `PRAGMA foreign_keys = ON;`）：

```sql
-- 核心曲库表（以 bvid + cid 唯一标识，兼容多 P 视频）
CREATE TABLE IF NOT EXISTS tracks (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    bvid            TEXT NOT NULL,
    cid             INTEGER NOT NULL,
    aid             INTEGER NOT NULL DEFAULT 0,
    page_num        INTEGER NOT NULL DEFAULT 1,
    page_count      INTEGER NOT NULL DEFAULT 1,
    part_title      TEXT NOT NULL DEFAULT '',
    title           TEXT NOT NULL,
    author_name     TEXT NOT NULL,
    author_mid      INTEGER NOT NULL,
    cover_url       TEXT NOT NULL,
    tag_name        TEXT NOT NULL DEFAULT '',
    channel_tag     TEXT NOT NULL DEFAULT 'acg_other', -- live_cover | acg_other | long_mix
    source          TEXT NOT NULL DEFAULT 'history',   -- history | manual | fav | recommend | discover_saved
    seed_title      TEXT NOT NULL DEFAULT '',          -- source=recommend 时的种子曲名
    duration        INTEGER NOT NULL DEFAULT 0,        -- 单位：秒
    bili_view_at    INTEGER NOT NULL DEFAULT 0,        -- B 站观看时间戳或导入时间（秒）
    weight          REAL NOT NULL DEFAULT 100.0,
    is_liked        INTEGER NOT NULL DEFAULT 0,        -- 0 或 1
    status          TEXT NOT NULL DEFAULT 'active',    -- active | blocked | unavailable
    error_reason    TEXT NOT NULL DEFAULT '',
    play_count      INTEGER NOT NULL DEFAULT 0,
    skip_count      INTEGER NOT NULL DEFAULT 0,
    last_played_at  INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    UNIQUE(bvid, cid)
);

CREATE INDEX IF NOT EXISTS idx_tracks_channel_status ON tracks(status, channel_tag);
CREATE INDEX IF NOT EXISTS idx_tracks_liked ON tracks(status, is_liked);
CREATE INDEX IF NOT EXISTS idx_tracks_author ON tracks(author_mid);
CREATE INDEX IF NOT EXISTS idx_tracks_source_status ON tracks(source, status);

-- UP 主黑名单表
CREATE TABLE IF NOT EXISTS blocked_authors (
    author_mid      INTEGER PRIMARY KEY,
    author_name     TEXT NOT NULL,
    created_at      INTEGER NOT NULL
);

-- 近期播放日志（用于防重复与统计）
CREATE TABLE IF NOT EXISTS play_logs (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id        INTEGER NOT NULL,
    played_sec      INTEGER NOT NULL DEFAULT 0,
    event_type      TEXT NOT NULL, -- start | complete | skip | block | error
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_play_logs_created ON play_logs(created_at DESC);

-- 键值配置表（存 Cookie、buvid、WBI 缓存、同步游标、网络/音质/窗口偏好、PIN 哈希与过滤规则）
CREATE TABLE IF NOT EXISTS kv_store (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL,
    updated_at      INTEGER NOT NULL
);
```

---

## 5. B 站接口、音质回落与流式代理规范

所有请求统一附带固定桌面浏览器 `User-Agent`；除登录与 `finger/spi` 外，均附带本地保存的 Cookie（含 `SESSDATA`、`bili_jct`、`DedeUserID`、`buvid3`、`buvid4`）。

### 5.1 外部接口清单

| 用途 | 方法与地址 | 关键处理 |
| :--- | :--- | :--- |
| **1. 生成二维码** | `GET https://passport.bilibili.com/x/passport-login/web/qrcode/generate` | 返回 `data.url` 与 `data.qrcode_key` |
| **2. 轮询扫码** | `GET https://passport.bilibili.com/x/passport-login/web/qrcode/poll?qrcode_key={key}` | `code=0` 时提取登录 Cookie 存入 `kv_store`；`86038` 为过期 |
| **3. 补齐 buvid** | `GET https://api.bilibili.com/x/frontend/finger/spi` | 补齐 `buvid3` / `buvid4`，降低 `-352` / `-412` 风控 |
| **4. 账号与 WBI 密钥** | `GET https://api.bilibili.com/x/web-interface/nav` | 提取 `wbi_img` 密钥、`mid`/`uname`/`face` 及 `vipStatus`/`vip.status`（判断是否大会员） |
| **5. 观看历史游标** | `GET https://api.bilibili.com/x/web-interface/history/cursor?max={max}&view_at={view_at}&ps=30&type=archive` | 仅处理 `archive` 稿件，增量拉取 |
| **6. 视频详情** | `GET https://api.bilibili.com/x/web-interface/view?bvid={bvid}` | 用于手动导入单曲及多 P 展开 |
| **7. 收藏夹列表与内容** | `GET https://api.bilibili.com/x/v3/fav/folder/created/list-all?up_mid={mid}`<br>`GET https://api.bilibili.com/x/v3/fav/resource/list?media_id={fid}&pn={pn}&ps=20` | 列出自建收藏夹并分页导入有效稿件 |
| **8. 关联推荐** | `GET https://api.bilibili.com/x/web-interface/archive/related?bvid={bvid}` | 供「探索发现 MHz」以歌推歌 |
| **9. 音频流地址** | `GET https://api.bilibili.com/x/player/wbi/playurl?bvid={bvid}&cid={cid}&qn=127&fnval=4048&fnver=0&fourk=1` | **WBI 签名** + `Referer`；解析 `dash.dolby`、`dash.flac` 与 `dash.audio` |

### 5.2 WBI 签名规范
1. 固定重排表 `MIXIN_KEY_ENC_TAB` 生成 32 位 `mixin_key`，内存缓存 12 小时。
2. 注入 `wts` Unix 秒级时间戳，过滤值内 `!'()*`，按参数名 ASCII 升序 RFC3986 编码，拼接 `mixin_key` 计算小写 MD5 追加 `w_rid`。

### 5.3 音质三级回落与 HTTP `Range` 代理规范
* **大会员音质回落链**：
  * 未登录大会员或设置关闭高阶音质：固定仅返回标准高码率 AAC（`mp4a`，ID 优先级 `30280 → 30232 → 30216`）。
  * 登录大会员且开启高阶音质：根据客户端探测能力（`caps=dolby,flac`）与 `max_tier`，严格按 **Dolby E-AC-3 → Hi-Res FLAC (`30251`) → 标准 AAC** 顺序构建回落链；前端遇到解码报错时自动按档位降级重试（同一编解码器连续解码失败 2 次后在当前会话自动禁用）。
* **CDN 优选与连接保活**：优先排序官方 UPOS 节点（`upos-*.bilivideo.com`），将 `*.mcdn.bilivideo.cn` / PCDN 节点排后作为备选；流式客户端仅设 `connect_timeout(10s)` 与首包响应头超时（`15s`），不设正文读超时（防止长播放被回压误杀），并启用 `tcp_keepalive(30s)` 与连接池。
* **永久失效 vs 临时错误**：稿件下架/版权受限等返回 `410 Gone` 并标记 `unavailable`；网络/CDN 临时错误切换备用链接并允许刷新一次 `playurl` 后重试，前端连续失败 5 首自动熔断暂停。
* **流式代理端点 `GET /api/stream/{bvid}/{cid}`**：零拷贝透传 `StatusCode`（`200`/`206`）、`Content-Type`、`Content-Length`、`Content-Range`、`Accept-Ranges: bytes` 及 `X-BiliFM-Quality` / `X-BiliFM-Audio-Id` / `X-BiliFM-Codecs` 响应头。
* **封面代理端点 `GET /api/cover?url={encoded_url}`**：仅白名单放行 `*.hdslb.com`，补齐 `Referer` 并缓存 24 小时。

---

## 6. 内嵌后端 REST API 契约

| 端点 | 方法 | 作用 |
| :--- | :--- | :--- |
| `/api/health` | `GET` | 健康检查与当前监听端口 |
| `/api/auth/status` | `GET` | 登录状态（`logged_in`、`mid`、`uname`、`face`、`is_vip`、`cookie_expired`、`pin_required`） |
| `/api/auth/pin` | `POST` | 非本机设备提交 `{ pin }` 校验口令，下发 `HttpOnly; SameSite=Lax` Cookie |
| `/api/auth/qrcode` | `POST` | 申请 B 站登录二维码 `{ url, qrcode_key }` |
| `/api/auth/poll` | `GET` | 轮询扫码状态，成功后补齐 `buvid` 并触发初始化同步 |
| `/api/auth/logout` | `POST` | 清空本地 Cookie（保留曲库与红心） |
| `/api/sync/trigger` | `POST` | 手动触发增量历史同步 |
| `/api/sync/status` | `GET` | 返回同步运行状态、上次同步时间与各频道统计（含 `discover`） |
| `/api/discover/refresh` | `POST` | 手动触发一次「探索发现」新歌挖掘 |
| `/api/import/video` | `POST` | 手动导入单曲或多 P（`{ input, all_pages? }`） |
| `/api/bili/fav-folders` | `GET` | 获取当前账号自建收藏夹列表 |
| `/api/import/fav` | `POST` | 导入指定收藏夹（`{ media_id }` 或 `{ input }`） |
| `/api/radio/next` | `GET` | 抽取下一首（`?channel=personal\|discover\|liked\|live_cover\|acg_other\|long_mix&exclude={id}`） |
| `/api/radio/prefetch` | `POST` | 预热指定 `(bvid, cid)` 音轨直链缓存，返回实际选中的 `quality`/`audio_id`/`codecs` |
| `/api/tracks/{id}/feedback` | `POST` | 上报 `start \| complete \| skip \| like \| unlike \| block \| unblock` |
| `/api/tracks/{id}/expand-pages` | `POST` | 展开多 P 稿件全部分 P 并入库 |
| `/api/authors/blocked` | `GET` | 获取已拉黑 UP 主列表 |
| `/api/authors/{mid}/block` | `POST` / `DELETE` | 拉黑或解封 UP 主（解封支持 `?restore_tracks=true`） |
| `/api/stream/{bvid}/{cid}` | `GET` | 支持 `Range` 与音质参数（`caps`、`max_tier`）的音频流代理 |
| `/api/cover` | `GET` | `hdslb.com` 封面代理 |
| `/api/settings` | `GET` / `PUT` | 读写局域网绑定开关（热生效）、端口、PIN、自定义过滤词及 `hq_audio_enabled` |

---

## 7. 版本管理约定

自 `0.5.0` 起遵循语义化版本（**Semantic Versioning** `MAJOR.MINOR.PATCH`）：
* `PATCH`（`0.5.x`）：Bug 修复与稳定性优化
* `MINOR`（`0.x.0`）：向后兼容的新功能
* `MAJOR`（`1.0.0`）：首个长期稳定版或破坏性变更

每次发版同步更新以下 9 处版本号：`package.json`、`package-lock.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`、`src/components/SettingsPanel.tsx`、`harmony/AppScope/app.json5`（含 `versionCode`）、`harmony/entry/oh-package.json5`、`harmony/entry/src/main/cpp/types/libbilifm_ohos/oh-package.json5`、`harmony/native-rust/Cargo.toml`，并在 `CHANGELOG.md` 记录变更。
