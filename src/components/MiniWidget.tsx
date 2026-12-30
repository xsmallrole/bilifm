import {
  Disc3,
  GripVertical,
  Heart,
  Loader2,
  Maximize2,
  Monitor,
  Pause,
  Pin,
  Play,
  SkipForward,
} from 'lucide-react';
import { coverUrl, formatTime } from '../api/client';
import type { WindowLayer } from '../tauriBridge';
import type { Track } from '../types';

interface MiniWidgetProps {
  track: Track | null;
  isPlaying: boolean;
  isLoading: boolean;
  currentTime: number;
  duration: number;
  volume: number;
  windowLayer: WindowLayer;
  onTogglePlay: () => void;
  onSkipNext: () => void;
  onToggleLike: () => void;
  onSeek: (sec: number) => void;
  onVolumeChange: (v: number) => void;
  onCycleLayer: () => void;
  onExpandFull: () => void;
}

export function MiniWidget({
  track,
  isPlaying,
  isLoading,
  currentTime,
  duration,
  volume,
  windowLayer,
  onTogglePlay,
  onSkipNext,
  onToggleLike,
  onSeek,
  onVolumeChange,
  onCycleLayer,
  onExpandFull,
}: MiniWidgetProps) {
  const effectiveDuration = duration > 0 ? duration : track?.duration ?? 0;
  const progressPct =
    effectiveDuration > 0 ? Math.min(100, (currentTime / effectiveDuration) * 100) : 0;

  const layerTitle =
    windowLayer === 'top'
      ? '当前：置顶悬浮（点击切换贴桌面沉底）'
      : windowLayer === 'desktop'
        ? '当前：贴桌面沉底（点击恢复普通窗口）'
        : '当前：普通窗口（点击切换置顶悬浮）';

  const handleBarSeek = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!track || effectiveDuration <= 0) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
    onSeek(ratio * effectiveDuration);
  };

  return (
    <div
      title={`音量 ${Math.round(volume * 100)}%（滚轮可调节）`}
      onWheel={(e) => {
        const delta = e.deltaY < 0 ? 0.05 : -0.05;
        onVolumeChange(Math.min(1, Math.max(0, volume + delta)));
      }}
      className="relative flex h-screen w-screen select-none flex-col justify-between overflow-hidden rounded-[18px] bg-slate-950/18 text-white ring-1 ring-inset ring-white/25"
    >
      <div
        data-tauri-drag-region="deep"
        className="flex flex-1 cursor-grab items-center gap-2 pr-2.5 pl-1.5 active:cursor-grabbing"
      >
        {/* Subtle Drag Grip */}
        <GripVertical className="h-3.5 w-3.5 shrink-0 text-white/35" />

        {/* 46x46 Square Cover with Play/Pause Toggle */}
        <button
          type="button"
          onClick={onTogglePlay}
          title={isPlaying ? '暂停' : '播放'}
          className="group relative h-[46px] w-[46px] shrink-0 cursor-pointer overflow-hidden rounded-xl bg-white/10 shadow-md ring-1 ring-white/25"
        >
          {track?.cover_url ? (
            <img
              src={coverUrl(track.cover_url)}
              alt={track.title}
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full w-full items-center justify-center bg-white/10 text-white/50">
              <Disc3 className="h-6 w-6" />
            </div>
          )}

          <span
            className={`absolute inset-0 flex items-center justify-center bg-black/30 text-white transition-opacity ${
              isLoading || !isPlaying
                ? 'opacity-100'
                : 'opacity-0 group-hover:opacity-100'
            }`}
          >
            {isLoading ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : isPlaying ? (
              <Pause className="h-4 w-4 fill-current" />
            ) : (
              <Play className="ml-0.5 h-4 w-4 fill-current" />
            )}
          </span>
        </button>

        {/* Draggable Song Title & Author */}
        <div className="flex min-w-0 flex-1 flex-col justify-center">
          <p className="truncate text-[12.5px] font-semibold leading-tight text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.3)]">
            {track ? track.title : 'BiliFM 音乐电台'}
          </p>
          <div className="mt-0.5 flex items-center gap-1.5 text-[10.5px] text-white/70">
            <span className="truncate">{track?.author_name || '点击右侧展开设置'}</span>
            {track && effectiveDuration > 0 && (
              <span className="shrink-0 tabular-nums text-white/55">
                {formatTime(currentTime)}/{formatTime(effectiveDuration)}
              </span>
            )}
          </div>
        </div>

        {/* Compact Action Controls */}
        <div className="flex shrink-0 items-center gap-0.5">
          {track && (
            <>
              <button
                type="button"
                onClick={onToggleLike}
                title={track.is_liked ? '取消红心' : '红心收藏'}
                className={`cursor-pointer rounded-full p-1.5 transition-colors ${
                  track.is_liked
                    ? 'bg-rose-500/25 text-rose-200'
                    : 'text-white/70 hover:bg-white/15 hover:text-white'
                }`}
              >
                <Heart className={`h-3.5 w-3.5 ${track.is_liked ? 'fill-current' : ''}`} />
              </button>

              <button
                type="button"
                onClick={onSkipNext}
                title="下一首"
                className="cursor-pointer rounded-full p-1.5 text-white/75 transition-colors hover:bg-white/15 hover:text-white"
              >
                <SkipForward className="h-3.5 w-3.5" />
              </button>
            </>
          )}

          <button
            type="button"
            onClick={onCycleLayer}
            title={layerTitle}
            className={`cursor-pointer rounded-full p-1.5 transition-colors ${
              windowLayer === 'top'
                ? 'bg-emerald-400/25 text-emerald-200'
                : windowLayer === 'desktop'
                  ? 'bg-sky-400/25 text-sky-200'
                  : 'text-white/65 hover:bg-white/15 hover:text-white'
            }`}
          >
            {windowLayer === 'desktop' ? (
              <Monitor className="h-3.5 w-3.5" />
            ) : (
              <Pin className="h-3.5 w-3.5" />
            )}
          </button>

          <button
            type="button"
            onClick={onExpandFull}
            title="还原完整卡片"
            className="cursor-pointer rounded-full p-1.5 text-white/75 transition-colors hover:bg-white/15 hover:text-white"
          >
            <Maximize2 className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Bottom Interactive Micro Progress Bar */}
      <div
        data-tauri-drag-region="false"
        onClick={handleBarSeek}
        title="点击跳转进度"
        className="h-[3.5px] w-full shrink-0 cursor-pointer bg-white/15"
      >
        <div
          className="h-full bg-white/85 transition-[width] duration-150"
          style={{ width: `${progressPct}%` }}
        />
      </div>
    </div>
  );
}
