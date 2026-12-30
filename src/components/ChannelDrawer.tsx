import { useState } from 'react';
import { Compass, FolderHeart, Link2, Loader2, Radio, RefreshCw, Sparkles } from 'lucide-react';
import { api } from '../api/client';
import { CHANNELS, type ChannelId, type ChannelStats, type FavFolder } from '../types';

interface ChannelDrawerProps {
  activeChannel: ChannelId;
  stats: ChannelStats | null;
  loggedIn: boolean;
  refreshingDiscover: boolean;
  onSelectChannel: (ch: ChannelId) => void;
  onRefreshDiscover: () => void;
  onImported: (message: string) => void;
}

export function ChannelDrawer({
  activeChannel,
  stats,
  loggedIn,
  refreshingDiscover,
  onSelectChannel,
  onRefreshDiscover,
  onImported,
}: ChannelDrawerProps) {
  const [videoInput, setVideoInput] = useState('');
  const [allPages, setAllPages] = useState(false);
  const [importingVideo, setImportingVideo] = useState(false);

  const [favFolders, setFavFolders] = useState<FavFolder[] | null>(null);
  const [loadingFolders, setLoadingFolders] = useState(false);
  const [importingFavId, setImportingFavId] = useState<number | null>(null);
  const [favUrlInput, setFavUrlInput] = useState('');
  const [importingFavUrl, setImportingFavUrl] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const countFor = (id: ChannelId): number => {
    if (!stats) return 0;
    return stats[id] ?? 0;
  };

  const handleImportVideo = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!videoInput.trim() || importingVideo) return;
    setErrorMsg(null);
    setImportingVideo(true);
    try {
      const res = await api.importVideo(videoInput.trim(), allPages);
      setVideoInput('');
      onImported(
        res.imported > 0
          ? `已导入「${res.title}」（+${res.imported} 首）`
          : `「${res.title}」已在曲库中`,
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : '导入失败');
    } finally {
      setImportingVideo(false);
    }
  };

  const handleLoadFavFolders = async () => {
    setErrorMsg(null);
    setLoadingFolders(true);
    try {
      const list = await api.listFavFolders();
      setFavFolders(list);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : '读取收藏夹失败');
    } finally {
      setLoadingFolders(false);
    }
  };

  const handleImportFavFolder = async (folder: FavFolder) => {
    setErrorMsg(null);
    setImportingFavId(folder.id);
    try {
      const res = await api.importFav({ media_id: folder.id });
      onImported(`已导入收藏夹「${res.title}」（+${res.imported} 首）`);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : '导入收藏夹失败');
    } finally {
      setImportingFavId(null);
    }
  };

  const handleImportFavUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!favUrlInput.trim() || importingFavUrl) return;
    setErrorMsg(null);
    setImportingFavUrl(true);
    try {
      const res = await api.importFav({ input: favUrlInput.trim() });
      setFavUrlInput('');
      onImported(`已导入收藏夹「${res.title}」（+${res.imported} 首）`);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : '导入收藏夹失败');
    } finally {
      setImportingFavUrl(false);
    }
  };

  return (
    <div className="fm-scroll flex flex-col gap-4 overflow-y-auto border-t border-white/15 bg-slate-950/35 px-4 py-3.5 text-white sm:h-[300px]">
      {/* Channels Grid */}
      <div>
        <div className="mb-2 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-xs font-semibold text-white/90">
            <span className="flex items-center gap-1.5">
              <Radio className="h-3.5 w-3.5 text-emerald-300" />
              <span>选择兆赫</span>
            </span>
            {stats && stats.total_active > 0 && (
              <button
                type="button"
                onClick={onRefreshDiscover}
                disabled={refreshingDiscover}
                title="按你的红心与常听品味，从 B 站再挖一波未听新歌"
                className="inline-flex items-center gap-1 rounded-full border border-emerald-300/30 bg-emerald-400/15 px-2 py-0.5 text-[10px] font-medium text-emerald-100 transition-colors hover:bg-emerald-400/25 disabled:opacity-50"
              >
                <RefreshCw className={`h-2.5 w-2.5 ${refreshingDiscover ? 'animate-spin' : ''}`} />
                <span>{refreshingDiscover ? '挖掘中…' : '挖新歌'}</span>
              </button>
            )}
          </div>
          {stats && (
            <span className="text-[11px] text-white/55">
              有效 {stats.total_active} 首 · 已屏蔽 {stats.blocked}
              {stats.unavailable > 0 ? ` · 失效 ${stats.unavailable}` : ''}
            </span>
          )}
        </div>

        <div className="grid grid-cols-2 gap-2">
          {CHANNELS.map((ch) => {
            const active = ch.id === activeChannel;
            const isDiscover = ch.id === 'discover';
            return (
              <button
                key={ch.id}
                type="button"
                onClick={() => onSelectChannel(ch.id)}
                className={`flex flex-col items-start rounded-2xl border px-3 py-2 text-left transition-all ${
                  active
                    ? isDiscover
                      ? 'border-emerald-300/55 bg-emerald-400/20 shadow-xs'
                      : 'border-white/45 bg-white/25 shadow-xs'
                    : 'border-white/15 bg-white/8 hover:border-white/30 hover:bg-white/15'
                }`}
              >
                <div className="flex w-full items-center justify-between">
                  <span className="flex items-center gap-1 text-xs font-semibold text-white">
                    {isDiscover && <Compass className="h-3 w-3 text-emerald-300" />}
                    <span>{ch.name}</span>
                  </span>
                  <span
                    className={`rounded-full px-1.5 py-0.5 text-[10px] font-medium tabular-nums ${
                      active ? 'bg-white text-slate-900' : 'bg-white/15 text-white/85'
                    }`}
                  >
                    {isDiscover && refreshingDiscover ? '…' : countFor(ch.id)}
                  </span>
                </div>
                <span className="mt-0.5 line-clamp-1 text-[10px] text-white/60">
                  {ch.desc}
                </span>
              </button>
            );
          })}
        </div>
      </div>

      {/* Cold-Start Manual Import */}
      <div className="space-y-2.5 border-t border-white/12 pt-3">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-white/90">
          <Sparkles className="h-3.5 w-3.5 text-emerald-300" />
          <span>手动补充曲库（跳过历史过滤）</span>
        </div>

        {errorMsg && (
          <div className="rounded-xl bg-rose-500/25 px-3 py-1.5 text-[11px] text-rose-100 ring-1 ring-rose-300/30">
            {errorMsg}
          </div>
        )}

        {/* Paste BV / Video URL */}
        <form onSubmit={handleImportVideo} className="space-y-1.5">
          <div className="flex gap-1.5">
            <div className="relative flex-1">
              <Link2 className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-white/45" />
              <input
                type="text"
                value={videoInput}
                onChange={(e) => setVideoInput(e.target.value)}
                placeholder="粘贴 BV 号、视频链接或 b23.tv 短链"
                className="w-full rounded-xl border border-white/18 bg-white/10 py-1.5 pr-2.5 pl-8 text-xs text-white placeholder:text-white/45 focus:border-white/45 focus:bg-white/15 focus:outline-none"
              />
            </div>
            <button
              type="submit"
              disabled={!videoInput.trim() || importingVideo}
              className="shrink-0 rounded-xl bg-white/25 px-3.5 py-1.5 text-xs font-medium text-white ring-1 ring-white/25 transition-colors hover:bg-white/35 disabled:opacity-40"
            >
              {importingVideo ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : '加歌'}
            </button>
          </div>
          <label className="inline-flex cursor-pointer items-center gap-1.5 text-[11px] text-white/65">
            <input
              type="checkbox"
              checked={allPages}
              onChange={(e) => setAllPages(e.target.checked)}
              className="rounded border-white/30 accent-emerald-400"
            />
            <span>如为多 P 合集，一次导入全部分 P</span>
          </label>
        </form>

        {/* Favorite Folder Import */}
        <div className="space-y-2 rounded-2xl border border-white/15 bg-white/8 p-2.5">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5 text-xs font-medium text-white/90">
              <FolderHeart className="h-3.5 w-3.5 text-rose-300" />
              导入 B 站收藏夹
            </span>
            {loggedIn && (
              <button
                type="button"
                onClick={handleLoadFavFolders}
                disabled={loadingFolders}
                className="text-[11px] font-medium text-emerald-300 hover:underline disabled:opacity-50"
              >
                {loadingFolders
                  ? '加载中…'
                  : favFolders
                    ? '刷新我的收藏夹'
                    : '读取我的收藏夹'}
              </button>
            )}
          </div>

          {favFolders && favFolders.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {favFolders.map((folder) => (
                <button
                  key={folder.id}
                  type="button"
                  onClick={() => handleImportFavFolder(folder)}
                  disabled={importingFavId !== null}
                  className="inline-flex items-center gap-1 rounded-full border border-white/20 bg-white/10 px-2.5 py-1 text-[11px] text-white/90 transition-colors hover:border-white/40 hover:bg-white/20 disabled:opacity-50"
                >
                  {importingFavId === folder.id ? (
                    <Loader2 className="h-3 w-3 animate-spin" />
                  ) : null}
                  <span className="max-w-[130px] truncate">{folder.title}</span>
                  <span className="text-[10px] text-white/55">({folder.media_count})</span>
                </button>
              ))}
            </div>
          )}

          {favFolders && favFolders.length === 0 && (
            <p className="text-[11px] text-white/50">未找到自建收藏夹。</p>
          )}

          <form onSubmit={handleImportFavUrl} className="flex gap-1.5">
            <input
              type="text"
              value={favUrlInput}
              onChange={(e) => setFavUrlInput(e.target.value)}
              placeholder="或粘贴公开收藏夹链接 / fid"
              className="flex-1 rounded-xl border border-white/18 bg-white/10 px-2.5 py-1 text-xs text-white placeholder:text-white/45 focus:border-white/45 focus:outline-none"
            />
            <button
              type="submit"
              disabled={!favUrlInput.trim() || importingFavUrl}
              className="shrink-0 rounded-xl border border-white/20 bg-white/15 px-3 py-1 text-xs font-medium text-white hover:bg-white/25 disabled:opacity-40"
            >
              {importingFavUrl ? '导入中' : '导入'}
            </button>
          </form>
        </div>
      </div>
    </div>
  );
}
