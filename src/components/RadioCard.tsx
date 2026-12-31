import { useState } from 'react';
import {
  ChevronDown,
  Disc3,
  ExternalLink,
  Heart,
  Layers,
  Loader2,
  Minimize2,
  Monitor,
  Pause,
  Pin,
  Play,
  RefreshCw,
  Settings,
  SkipForward,
  Trash2,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import { coverUrl, formatTime } from '../api/client';
import { openExternalUrlInHarmony } from '../harmonyBridge';
import type { WindowLayer } from '../tauriBridge';
import {
  CHANNELS,
  channelLabel,
  type AudioQualityTier,
  type AuthStatus,
  type ChannelId,
  type SyncStatus,
  type Track,
} from '../types';
import type { NoticeToast, UndoBlockToast } from '../hooks/useRadioPlayer';

export type DrawerTab = 'none' | 'channels' | 'settings';

interface RadioCardProps {
  channel: ChannelId;
  track: Track | null;
  activeQuality?: AudioQualityTier | null;
  isPlaying: boolean;
  isLoading: boolean;
  currentTime: number;
  duration: number;
  volume: number;
  auth: AuthStatus | null;
  syncStatus: SyncStatus | null;
  drawerTab: DrawerTab;
  undoToast: UndoBlockToast | null;
  notice: NoticeToast | null;
  expandingPages: boolean;
  refreshingDiscover?: boolean;
  isTauri?: boolean;
  windowLayer?: WindowLayer;
  onToggleDrawer: (tab: Exclude<DrawerTab, 'none'>) => void;
  onTogglePlay: () => void;
  onSkipNext: () => void;
  onToggleLike: () => void;
  onBlockTrack: () => void;
  onUndoBlock: () => void;
  onBlockAuthorFromToast: () => void;
  onExpandPages: () => void;
  onSeek: (sec: number) => void;
  onVolumeChange: (v: number) => void;
  onTriggerSync: () => void;
  onRefreshDiscover?: () => void;
  onOpenLogin: () => void;
  onCycleWindowLayer?: () => void;
  onEnterMiniMode?: () => void;
  onHideToTray?: () => void;
}

export function RadioCard({
  channel,
  track,
  activeQuality = null,
  isPlaying,
  isLoading,
  currentTime,
  duration,
  volume,
  auth,
  syncStatus,
  drawerTab,
  undoToast,
  notice,
  expandingPages,
  refreshingDiscover = false,
  isTauri = false,
  windowLayer = 'normal',
  onToggleDrawer,
  onTogglePlay,
  onSkipNext,
  onToggleLike,
  onBlockTrack,
  onUndoBlock,
  onBlockAuthorFromToast,
  onExpandPages,
  onSeek,
  onVolumeChange,
  onTriggerSync,
  onRefreshDiscover,
  onOpenLogin,
  onCycleWindowLayer,
  onEnterMiniMode,
  onHideToTray,
}: RadioCardProps) {
  const [scrubValue, setScrubValue] = useState<number | null>(null);
  const [prevVolume, setPrevVolume] = useState(0.85);

  const activeChannel = CHANNELS.find((c) => c.id === channel) ?? CHANNELS[0];
  const displayTime = scrubValue ?? currentTime;
  const effectiveDuration = duration > 0 ? duration : track?.duration ?? 0;
  const progressPct =
    effectiveDuration > 0 ? Math.min(100, (displayTime / effectiveDuration) * 100) : 0;

  const isSyncing = Boolean(syncStatus?.syncing);
  const cookieExpired = Boolean(auth?.cookie_expired);
  const loggedIn = Boolean(auth?.logged_in);

  const statusDotClass = cookieExpired
    ? 'bg-rose-400 animate-pulse shadow-[0_0_6px_rgba(251,113,133,0.8)]'
    : isSyncing
      ? 'bg-emerald-300 animate-pulse shadow-[0_0_6px_rgba(110,231,183,0.8)]'
      : loggedIn
        ? 'bg-emerald-400 shadow-[0_0_6px_rgba(52,211,153,0.6)]'
        : 'bg-white/40';

  const statusTitle = cookieExpired
    ? 'B 站登录已失效，点击重新扫码'
    : isSyncing
      ? '正在同步 B 站观看历史…'
      : loggedIn
        ? `已登录：${auth?.uname ?? 'B 站用户'}`
        : '未登录 B 站，点击扫码';

  const handleMuteToggle = () => {
    if (volume > 0) {
      setPrevVolume(volume);
      onVolumeChange(0);
    } else {
      onVolumeChange(prevVolume > 0 ? prevVolume : 0.8);
    }
  };

  const bilibiliVideoUrl = track
    ? `https://www.bilibili.com/video/${track.bvid}${track.page_num > 1 ? `?p=${track.page_num}` : ''}`
    : '';

  return (
    <div className="relative flex w-full flex-col bg-transparent text-white select-none sm:h-[240px]">
      {/* Top Micro Bar (drag region in Tauri desktop shell) */}
      <div
        data-tauri-drag-region="deep"
        className="flex h-11 shrink-0 items-center justify-between border-b border-white/12 px-4 sm:h-8 sm:px-3.5"
      >
        <button
          type="button"
          onClick={() => onToggleDrawer('channels')}
          className={`flex items-center gap-1 rounded-full px-2.5 py-0.5 text-xs font-medium transition-all ${
            drawerTab === 'channels'
              ? 'bg-white/30 text-white shadow-xs ring-1 ring-white/30'
              : 'bg-white/14 text-white/90 hover:bg-white/22'
          }`}
        >
          <span className="drop-shadow-[0_1px_1px_rgba(0,0,0,0.2)]">{activeChannel.name}</span>
          <span className="text-[10px] text-white/70">{activeChannel.mhz}</span>
          <ChevronDown
            className={`h-3 w-3 text-white/75 transition-transform ${
              drawerTab === 'channels' ? 'rotate-180' : ''
            }`}
          />
        </button>

        <div className="flex items-center gap-1">
          {/* Login / Sync Status Light */}
          <button
            type="button"
            onClick={() => {
              if (!loggedIn || cookieExpired) {
                onOpenLogin();
              } else {
                onToggleDrawer('settings');
              }
            }}
            title={statusTitle}
            className="flex items-center gap-1.5 rounded-full px-1.5 py-0.5 text-[11px] text-white/80 transition-colors hover:bg-white/15"
          >
            <span className={`inline-block h-2 w-2 rounded-full ${statusDotClass}`} />
            {(!loggedIn || cookieExpired) && (
              <span className={cookieExpired ? 'font-medium text-rose-300' : 'text-white/90'}>
                {cookieExpired ? '重新登录' : '登录'}
              </span>
            )}
          </button>

          {/* Manual Sync Button */}
          {loggedIn && (
            <button
              type="button"
              onClick={onTriggerSync}
              disabled={isSyncing}
              title="立即同步观看历史"
              className="rounded-full p-1 text-white/70 transition-colors hover:bg-white/15 hover:text-white disabled:opacity-45"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${isSyncing ? 'animate-spin text-emerald-300' : ''}`} />
            </button>
          )}

          {/* Window Layer Cycle: Normal -> Top -> Desktop Wallpaper */}
          {isTauri && onCycleWindowLayer && (
            <button
              type="button"
              onClick={onCycleWindowLayer}
              title={
                windowLayer === 'top'
                  ? '当前：置顶悬浮（点击切换贴桌面沉底）'
                  : windowLayer === 'desktop'
                    ? '当前：贴桌面沉底（点击恢复普通窗口）'
                    : '当前：普通窗口（点击切换置顶悬浮）'
              }
              className={`rounded-full p-1 transition-colors ${
                windowLayer === 'top'
                  ? 'bg-emerald-400/25 text-emerald-200 ring-1 ring-emerald-300/40'
                  : windowLayer === 'desktop'
                    ? 'bg-sky-400/25 text-sky-200 ring-1 ring-sky-300/40'
                    : 'text-white/70 hover:bg-white/15 hover:text-white'
              }`}
            >
              {windowLayer === 'desktop' ? (
                <Monitor className="h-3.5 w-3.5" />
              ) : (
                <Pin className="h-3.5 w-3.5" />
              )}
            </button>
          )}

          {/* Mini Desktop Widget Mode */}
          {isTauri && onEnterMiniMode && (
            <button
              type="button"
              onClick={onEnterMiniMode}
              title="切换迷你桌面挂件"
              className="rounded-full p-1 text-white/70 transition-colors hover:bg-white/15 hover:text-white"
            >
              <Minimize2 className="h-3.5 w-3.5" />
            </button>
          )}

          {/* Settings Drawer Toggle */}
          <button
            type="button"
            onClick={() => onToggleDrawer('settings')}
            title="设置与局域网访问"
            className={`rounded-full p-1 transition-colors ${
              drawerTab === 'settings'
                ? 'bg-white/30 text-white'
                : 'text-white/70 hover:bg-white/15 hover:text-white'
            }`}
          >
            <Settings className="h-3.5 w-3.5" />
          </button>

          {/* Hide to Tray */}
          {isTauri && onHideToTray && (
            <button
              type="button"
              onClick={onHideToTray}
              title="最小化到系统托盘"
              className="rounded-full p-1 text-white/70 transition-colors hover:bg-rose-400/25 hover:text-rose-200"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Main Content Area: Desktop horizontal 520x208 | Mobile vertical */}
      <div className="flex flex-1 flex-col items-center justify-between gap-5 px-5 py-6 sm:flex-row sm:items-stretch sm:gap-4 sm:px-4 sm:py-3.5">
        {/* Square Cover */}
        <div className="group relative h-60 w-60 shrink-0 overflow-hidden rounded-2xl bg-white/10 shadow-lg ring-1 ring-white/25 sm:h-[178px] sm:w-[178px] sm:rounded-[16px]">
          {track?.cover_url ? (
            <img
              src={coverUrl(track.cover_url)}
              alt={track.title}
              className="h-full w-full object-cover transition-transform duration-500 group-hover:scale-[1.03]"
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center bg-white/8 text-white/45">
              <Disc3 className={`h-16 w-16 ${isSyncing ? 'animate-spin' : ''}`} />
              <span className="mt-2 text-xs font-medium tracking-wider text-white/50">
                BiliFM
              </span>
            </div>
          )}

          {/* Hover Play/Pause Overlay */}
          {track && (
            <button
              type="button"
              onClick={onTogglePlay}
              aria-label={isPlaying ? '暂停' : '播放'}
              className={`absolute inset-0 flex items-center justify-center bg-black/20 transition-opacity duration-200 ${
                isLoading || !isPlaying
                  ? 'opacity-100 sm:opacity-90'
                  : 'opacity-0 group-hover:opacity-100'
              }`}
            >
              <span className="flex h-12 w-12 items-center justify-center rounded-full bg-white/25 text-white shadow-lg ring-1 ring-white/40 backdrop-blur-md transition-transform active:scale-95">
                {isLoading ? (
                  <Loader2 className="h-5 w-5 animate-spin text-white" />
                ) : isPlaying ? (
                  <Pause className="h-5 w-5 fill-current" />
                ) : (
                  <Play className="ml-0.5 h-5 w-5 fill-current" />
                )}
              </span>
            </button>
          )}

          {/* External Bilibili link corner button */}
          {track && (
            <a
              href={bilibiliVideoUrl}
              target="_blank"
              rel="noreferrer"
              onClick={(e) => {
                e.stopPropagation();
                if (openExternalUrlInHarmony(bilibiliVideoUrl)) {
                  e.preventDefault();
                }
              }}
              title="在 B 站打开原视频"
              className="absolute top-2 right-2 flex h-7 w-7 items-center justify-center rounded-full bg-black/40 text-white opacity-90 ring-1 ring-white/20 backdrop-blur-md transition-all hover:bg-black/65 sm:h-6 sm:w-6 sm:opacity-0 sm:group-hover:opacity-100"
            >
              <ExternalLink className="h-3.5 w-3.5" />
            </a>
          )}
        </div>

        {/* Right Info & Controls Column */}
        <div className="flex w-full min-w-0 flex-1 flex-col justify-between sm:py-0.5">
          {track ? (
            <>
              {/* Title + Author + Badges */}
              <div className="space-y-1.5 text-center sm:space-y-1 sm:text-left">
                <h1
                  title={track.title}
                  className="line-clamp-2 text-base font-semibold leading-snug text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.3)] sm:text-[15px]"
                >
                  {track.title}
                </h1>
                {track.page_count > 1 && track.part_title && track.part_title !== track.title && (
                  <p className="truncate text-xs text-white/65">
                    P{track.page_num} · {track.part_title}
                  </p>
                )}
                <div className="flex flex-wrap items-center justify-center gap-1.5 text-xs text-white/75 sm:justify-start">
                  <span className="max-w-[140px] truncate font-medium text-white/85 drop-shadow-[0_1px_1px_rgba(0,0,0,0.2)]">
                    {track.author_name || '未知 UP 主'}
                  </span>
                  <span className="rounded-full bg-white/15 px-2 py-0.5 text-[10px] font-medium text-white/90 ring-1 ring-white/20">
                    {channelLabel(track.channel_tag)}
                  </span>
                  {track.source === 'recommend' && (
                    <span
                      title={
                        track.seed_title
                          ? `根据「${track.seed_title}」相似推荐 · 点红心或听完自动收入私人兆赫`
                          : 'B 站关联推荐 · 点红心或听完自动收入私人兆赫'
                      }
                      className="rounded-full bg-emerald-400/20 px-2 py-0.5 text-[10px] font-medium text-emerald-100 ring-1 ring-emerald-300/35"
                    >
                      探索
                    </span>
                  )}
                  {activeQuality === 'hires' && (
                    <span
                      title="当前播放：Hi-Res 无损 FLAC 音轨"
                      className="rounded-full bg-amber-400/20 px-2 py-0.5 text-[10px] font-medium text-amber-100 ring-1 ring-amber-300/35"
                    >
                      Hi-Res
                    </span>
                  )}
                  {activeQuality === 'dolby' && (
                    <span
                      title="当前播放：杜比全景声 E-AC-3 音轨"
                      className="rounded-full bg-sky-400/20 px-2 py-0.5 text-[10px] font-medium text-sky-100 ring-1 ring-sky-300/35"
                    >
                      Dolby
                    </span>
                  )}
                  {track.page_count > 1 && (
                    <button
                      type="button"
                      onClick={onExpandPages}
                      disabled={expandingPages}
                      title="点击一键导入该多 P 稿件全部分 P"
                      className="inline-flex items-center gap-0.5 rounded-full bg-amber-400/20 px-2 py-0.5 text-[10px] font-medium text-amber-100 ring-1 ring-amber-300/35 transition-colors hover:bg-amber-400/30 disabled:opacity-50"
                    >
                      <Layers className="h-2.5 w-2.5" />
                      <span>
                        {expandingPages ? '导入中' : `P${track.page_num}/${track.page_count}`}
                      </span>
                    </button>
                  )}
                </div>
              </div>

              {/* Seek Bar + Time + Volume */}
              <div className="mt-4 space-y-1.5 sm:mt-0">
                <div className="relative flex items-center">
                  <div className="pointer-events-none absolute inset-x-0 h-[3px] overflow-hidden rounded-full bg-white/22">
                    <div
                      className="h-full bg-white/90 transition-[width] duration-100"
                      style={{ width: `${progressPct}%` }}
                    />
                  </div>
                  <input
                    type="range"
                    min={0}
                    max={Math.max(effectiveDuration, 1)}
                    step={0.5}
                    value={Math.min(displayTime, Math.max(effectiveDuration, 1))}
                    onChange={(e) => setScrubValue(Number(e.target.value))}
                    onMouseUp={() => {
                      if (scrubValue !== null) {
                        onSeek(scrubValue);
                        setScrubValue(null);
                      }
                    }}
                    onTouchEnd={() => {
                      if (scrubValue !== null) {
                        onSeek(scrubValue);
                        setScrubValue(null);
                      }
                    }}
                    onKeyUp={() => {
                      if (scrubValue !== null) {
                        onSeek(scrubValue);
                        setScrubValue(null);
                      }
                    }}
                    aria-label="播放进度"
                    className="fm-range relative z-10 h-4 w-full"
                  />
                </div>

                <div className="flex items-center justify-between text-[11px] tabular-nums text-white/65">
                  <span>
                    {formatTime(displayTime)} / {formatTime(effectiveDuration)}
                  </span>

                  {/* Desktop Inline Volume Control (scroll or drag) */}
                  <div
                    onWheel={(e) => {
                      e.preventDefault();
                      const delta = e.deltaY < 0 ? 0.05 : -0.05;
                      onVolumeChange(Math.min(1, Math.max(0, volume + delta)));
                    }}
                    title={`音量 ${Math.round(volume * 100)}%（可拖拽或滚轮调节）`}
                    className="hidden items-center gap-1.5 sm:flex"
                  >
                    <button
                      type="button"
                      onClick={handleMuteToggle}
                      title={volume === 0 ? '取消静音' : '静音'}
                      className="text-white/70 transition-colors hover:text-white"
                    >
                      {volume === 0 ? (
                        <VolumeX className="h-3.5 w-3.5" />
                      ) : (
                        <Volume2 className="h-3.5 w-3.5" />
                      )}
                    </button>
                    <div className="relative flex w-20 items-center">
                      <div className="pointer-events-none absolute inset-x-0 h-[3px] overflow-hidden rounded-full bg-white/22">
                        <div
                          className="h-full bg-white/85"
                          style={{ width: `${Math.round(volume * 100)}%` }}
                        />
                      </div>
                      <input
                        type="range"
                        min={0}
                        max={1}
                        step={0.01}
                        value={volume}
                        onInput={(e) => onVolumeChange(Number((e.target as HTMLInputElement).value))}
                        onChange={(e) => onVolumeChange(Number(e.target.value))}
                        aria-label="音量"
                        className="fm-range relative z-10 h-4 w-full"
                      />
                    </div>
                    <span className="w-7 text-right text-[10px] text-white/55">
                      {Math.round(volume * 100)}%
                    </span>
                  </div>
                </div>
              </div>

              {/* Douban Classic 3-Button Action Bar (+ Mobile Play button) */}
              <div className="mt-5 flex items-center justify-center gap-5 sm:mt-0 sm:justify-start sm:gap-3">
                {/* Mobile Dedicated Play/Pause */}
                <button
                  type="button"
                  onClick={onTogglePlay}
                  aria-label={isPlaying ? '暂停' : '播放'}
                  className="flex h-14 w-14 items-center justify-center rounded-full bg-white/25 text-white shadow-lg ring-1 ring-white/35 backdrop-blur-md transition-transform active:scale-95 sm:hidden"
                >
                  {isLoading ? (
                    <Loader2 className="h-6 w-6 animate-spin" />
                  ) : isPlaying ? (
                    <Pause className="h-6 w-6 fill-current" />
                  ) : (
                    <Play className="ml-0.5 h-6 w-6 fill-current" />
                  )}
                </button>

                {/* Heart / Like */}
                <button
                  type="button"
                  onClick={onToggleLike}
                  title={track.is_liked ? '取消红心' : '红心收藏'}
                  className={`flex h-12 w-12 items-center justify-center rounded-full border transition-all active:scale-95 sm:h-10 sm:w-10 ${
                    track.is_liked
                      ? 'border-rose-300/50 bg-rose-500/30 text-rose-200 shadow-[0_0_12px_rgba(244,63,94,0.25)]'
                      : 'border-white/20 bg-white/12 text-white/85 hover:border-white/35 hover:bg-white/22 hover:text-white'
                  }`}
                >
                  <Heart
                    className={`h-5 w-5 sm:h-[18px] sm:w-[18px] ${
                      track.is_liked ? 'fill-current' : ''
                    }`}
                  />
                </button>

                {/* Trash / Block */}
                <button
                  type="button"
                  onClick={onBlockTrack}
                  title="不再播放（垃圾桶）"
                  className="flex h-12 w-12 items-center justify-center rounded-full border border-white/20 bg-white/12 text-white/85 transition-all hover:border-white/35 hover:bg-white/22 hover:text-white active:scale-95 sm:h-10 sm:w-10"
                >
                  <Trash2 className="h-5 w-5 sm:h-[18px] sm:w-[18px]" />
                </button>

                {/* Next Track */}
                <button
                  type="button"
                  onClick={onSkipNext}
                  title="下一首"
                  className="flex h-12 w-12 items-center justify-center rounded-full border border-white/20 bg-white/12 text-white/90 transition-all hover:border-white/40 hover:bg-white/25 hover:text-white active:scale-95 sm:h-10 sm:w-10"
                >
                  <SkipForward className="h-5 w-5 sm:h-[18px] sm:w-[18px]" />
                </button>
              </div>
            </>
          ) : (
            /* Empty Channel / First Run State */
            <div className="flex flex-1 flex-col items-center justify-center gap-3 text-center sm:items-start sm:text-left">
              <div>
                <p className="text-sm font-semibold text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.25)]">
                  {channel === 'discover'
                    ? isLoading || refreshingDiscover
                      ? '正在从 B 站挖掘合口味的新歌…'
                      : (syncStatus?.stats.total_active ?? 0) === 0
                        ? '探索发现需要先有曲库种子'
                        : '探索发现暂未找到更多新歌'
                    : !loggedIn
                      ? '欢迎使用 BiliFM 音乐电台'
                      : isSyncing
                        ? '正在清洗你的 B 站观看历史…'
                        : `${activeChannel.name} 暂无可播曲目`}
                </p>
                <p className="mt-1 text-xs text-white/70">
                  {channel === 'discover'
                    ? (syncStatus?.stats.total_active ?? 0) === 0
                      ? '请先同步 B 站观看历史或手动导入几首喜欢的歌，作为算法推荐种子。'
                      : '基于你的红心与常听偏好以歌推歌；听到喜欢的点红心或播完即自动收入私人兆赫。'
                    : !loggedIn
                      ? '扫码登录 B 站自动从观看历史提取音乐，或手动导入视频/收藏夹。'
                      : isSyncing
                        ? '首次同步会回溯最近观看记录并自动筛出音乐稿件，请稍候。'
                        : '你可以切换其他兆赫，或点击下方导入单曲/收藏夹充实曲库。'}
                </p>
              </div>
              <div className="flex flex-wrap justify-center gap-2 sm:justify-start">
                {channel === 'discover' &&
                (syncStatus?.stats.total_active ?? 0) > 0 &&
                onRefreshDiscover ? (
                  <button
                    type="button"
                    onClick={onRefreshDiscover}
                    disabled={refreshingDiscover || isLoading}
                    className="rounded-full bg-emerald-400/25 px-4 py-1.5 text-xs font-medium text-emerald-50 ring-1 ring-emerald-300/40 transition-colors hover:bg-emerald-400/35 disabled:opacity-50"
                  >
                    {refreshingDiscover || isLoading ? '挖掘中…' : '立即挖掘新歌'}
                  </button>
                ) : !loggedIn ? (
                  <button
                    type="button"
                    onClick={onOpenLogin}
                    className="rounded-full bg-white/25 px-4 py-1.5 text-xs font-medium text-white ring-1 ring-white/35 transition-colors hover:bg-white/35"
                  >
                    扫码登录 B 站
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={onTriggerSync}
                    disabled={isSyncing}
                    className="rounded-full bg-white/25 px-4 py-1.5 text-xs font-medium text-white ring-1 ring-white/35 transition-colors hover:bg-white/35 disabled:opacity-50"
                  >
                    {isSyncing ? '同步中…' : '立即同步历史'}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => onToggleDrawer('channels')}
                  className="rounded-full border border-white/20 bg-white/10 px-3.5 py-1.5 text-xs font-medium text-white/90 transition-colors hover:bg-white/20"
                >
                  兆赫 / 手动导入
                </button>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* 4-Second Undo Block Toast */}
      {undoToast && (
        <div className="absolute right-3.5 bottom-3 z-30 flex items-center gap-2 rounded-full bg-slate-950/80 px-3.5 py-1.5 text-xs text-white shadow-xl ring-1 ring-white/20 backdrop-blur-xl">
          <span className="max-w-[100px] truncate text-white/80">已屏蔽该曲</span>
          <button
            type="button"
            onClick={onUndoBlock}
            className="font-medium text-emerald-300 hover:text-emerald-200"
          >
            撤销
          </button>
          <span className="text-white/25">|</span>
          <button
            type="button"
            onClick={onBlockAuthorFromToast}
            className="font-medium text-rose-300 hover:text-rose-200"
          >
            拉黑 UP 主
          </button>
        </div>
      )}

      {/* Subtle General Notice Toast */}
      {!undoToast && notice && (
        <div
          className={`absolute right-3.5 bottom-3 z-30 rounded-full px-3.5 py-1.5 text-xs font-medium shadow-xl ring-1 backdrop-blur-xl ${
            notice.kind === 'error'
              ? 'bg-rose-950/85 text-rose-100 ring-rose-400/40'
              : 'bg-slate-950/75 text-white ring-white/20'
          }`}
        >
          {notice.text}
        </div>
      )}
    </div>
  );
}
