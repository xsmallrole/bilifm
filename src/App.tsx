import { useCallback, useEffect, useRef, useState } from 'react';
import { api, setPinRequiredHandler } from './api/client';
import { ChannelDrawer } from './components/ChannelDrawer';
import { LoginModal } from './components/LoginModal';
import { MiniWidget } from './components/MiniWidget';
import { PinGate } from './components/PinGate';
import { RadioCard, type DrawerTab } from './components/RadioCard';
import { SettingsPanel } from './components/SettingsPanel';
import { useRadioPlayer } from './hooks/useRadioPlayer';
import {
  getDesktopPrefs,
  hideToTray,
  isTauriRuntime,
  setDrawerExpanded,
  setMiniMode,
  setWindowLayer,
  subscribeTrayEvents,
  updateTrayState,
  type WindowLayer,
} from './tauriBridge';
import type { AuthStatus, SyncStatus } from './types';

export function App() {
  const isTauri = isTauriRuntime();
  const [auth, setAuth] = useState<AuthStatus | null>(null);
  const [syncStatus, setSyncStatus] = useState<SyncStatus | null>(null);
  const [pinLocked, setPinLocked] = useState(false);
  const [drawerTab, setDrawerTab] = useState<DrawerTab>('none');
  const [miniMode, setMiniModeState] = useState(false);
  const [windowLayer, setWindowLayerState] = useState<WindowLayer>('normal');
  const [loginOpen, setLoginOpen] = useState(false);
  const [bootDone, setBootDone] = useState(false);
  const [refreshingDiscover, setRefreshingDiscover] = useState(false);

  const fetchSyncStatus = useCallback(async () => {
    try {
      const s = await api.getSyncStatus();
      setSyncStatus(s);
      return s;
    } catch {
      return null;
    }
  }, []);

  const fetchAuthAndStatus = useCallback(async () => {
    try {
      const a = await api.getAuthStatus();
      setAuth(a);
      if (a.pin_required) {
        setPinLocked(true);
        setBootDone(true);
        return;
      }
      setPinLocked(false);
      await fetchSyncStatus();
    } catch {
      // keep UI responsive even on transient error
    } finally {
      setBootDone(true);
    }
  }, [fetchSyncStatus]);

  useEffect(() => {
    setPinRequiredHandler(() => setPinLocked(true));
    fetchAuthAndStatus();
    if (isTauri) {
      getDesktopPrefs().then((prefs) => {
        if (!prefs) return;
        setMiniModeState(prefs.mini_mode);
        setWindowLayerState(prefs.window_layer);
      });
    }
  }, [fetchAuthAndStatus, isTauri]);

  const player = useRadioPlayer({
    enabled: bootDone && !pinLocked,
    isVip: Boolean(auth?.logged_in && auth?.is_vip),
    onStatsMutated: fetchSyncStatus,
  });

  // Poll sync status quickly while initial/manual sync is running, and auto-prime first track once tracks arrive
  const reloadIfEmptyRef = useRef(player.reloadIfEmpty);
  reloadIfEmptyRef.current = player.reloadIfEmpty;

  useEffect(() => {
    if (pinLocked) return;
    const intervalMs = syncStatus?.syncing ? 2000 : 60000;
    const timer = window.setInterval(async () => {
      const latest = await fetchSyncStatus();
      if (latest && latest.stats.total_active > 0) {
        reloadIfEmptyRef.current();
      }
    }, intervalMs);
    return () => window.clearInterval(timer);
  }, [pinLocked, syncStatus?.syncing, fetchSyncStatus]);

  const handleToggleDrawer = useCallback((tab: Exclude<DrawerTab, 'none'>) => {
    setDrawerTab((prev) => {
      const next = prev === tab ? 'none' : tab;
      setDrawerExpanded(next !== 'none');
      return next;
    });
  }, []);

  const handleCycleWindowLayer = useCallback(() => {
    setWindowLayerState((prev) => {
      const next: WindowLayer =
        prev === 'normal' ? 'top' : prev === 'top' ? 'desktop' : 'normal';
      setWindowLayer(next);
      const label =
        next === 'top'
          ? '已置顶悬浮（全桌面可见）'
          : next === 'desktop'
            ? '已贴桌面沉底（不遮挡其他窗口）'
            : '已恢复普通窗口层级';
      player.showNotice(label, 'info', 2200);
      return next;
    });
  }, [player]);

  const handleSetMiniMode = useCallback((nextMini: boolean) => {
    setDrawerTab('none');
    setMiniModeState(nextMini);
    setMiniMode(nextMini);
  }, []);

  const handleToggleMiniMode = useCallback(() => {
    setMiniModeState((prev) => {
      const next = !prev;
      setDrawerTab('none');
      setMiniMode(next);
      return next;
    });
  }, []);

  const handleHideToTray = useCallback(() => {
    hideToTray();
  }, []);

  const handleTriggerSync = useCallback(async () => {
    try {
      const res = await api.triggerSync();
      const latest = await fetchSyncStatus();
      await player.reloadIfEmpty();
      const totalSuffix = latest ? `，曲库共 ${latest.stats.total_active} 首` : '';
      player.showNotice(
        res.added > 0
          ? `同步完成：新增 ${res.added} 首音乐${totalSuffix}`
          : `同步完成：已是最新${totalSuffix}`,
      );
    } catch (err) {
      player.showNotice(err instanceof Error ? err.message : '同步失败', 'error');
      fetchAuthAndStatus();
    }
  }, [fetchAuthAndStatus, fetchSyncStatus, player]);

  const handleLoginSuccess = useCallback(async () => {
    await fetchAuthAndStatus();
    // Kick off quick polling so newly synced tracks appear smoothly
    window.setTimeout(() => {
      fetchSyncStatus().then((s) => {
        if (s && s.stats.total_active > 0) player.reloadIfEmpty();
      });
    }, 1500);
  }, [fetchAuthAndStatus, fetchSyncStatus, player]);

  const handleImported = useCallback(
    async (msg: string) => {
      player.showNotice(msg);
      await fetchSyncStatus();
      await player.reloadIfEmpty();
    },
    [fetchSyncStatus, player],
  );

  const handleRefreshDiscover = useCallback(async () => {
    if (refreshingDiscover) return;
    setRefreshingDiscover(true);
    try {
      const res = await api.refreshDiscover();
      await fetchSyncStatus();
      if (player.channel === 'discover') {
        if (!player.currentTrack) {
          await player.reloadIfEmpty();
        } else {
          player.refreshLookahead();
        }
      }
      if (res.added > 0) {
        player.showNotice(`已挖掘 ${res.added} 首未听新歌（探索池共 ${res.pool_size} 首）`);
      } else if (res.pool_size > 0) {
        player.showNotice(`探索池已有 ${res.pool_size} 首新歌待听`);
      } else {
        player.showNotice('暂未匹配到新的推荐音乐，稍后再试试');
      }
    } catch (err) {
      player.showNotice(err instanceof Error ? err.message : '探索推荐拉取失败', 'error');
    } finally {
      setRefreshingDiscover(false);
    }
  }, [fetchSyncStatus, player, refreshingDiscover]);

  // Keep desktop tray menu synced with current track / play / like state
  useEffect(() => {
    if (!isTauri) return;
    updateTrayState({
      title: player.currentTrack?.title ?? '',
      isPlaying: player.isPlaying,
      isLiked: Boolean(player.currentTrack?.is_liked),
    });
  }, [isTauri, player.currentTrack?.title, player.currentTrack?.is_liked, player.isPlaying]);

  // Listen for desktop tray clicks using refs so subscription stays stable
  const trayHandlersRef = useRef({
    onTogglePlay: player.togglePlay,
    onNext: player.skipNext,
    onToggleLike: player.toggleLike,
    onSync: handleTriggerSync,
    onToggleMini: handleToggleMiniMode,
  });
  trayHandlersRef.current = {
    onTogglePlay: player.togglePlay,
    onNext: player.skipNext,
    onToggleLike: player.toggleLike,
    onSync: handleTriggerSync,
    onToggleMini: handleToggleMiniMode,
  };

  useEffect(() => {
    if (!isTauri) return;
    return subscribeTrayEvents({
      onTogglePlay: () => trayHandlersRef.current.onTogglePlay(),
      onNext: () => trayHandlersRef.current.onNext(),
      onToggleLike: () => trayHandlersRef.current.onToggleLike(),
      onSync: () => trayHandlersRef.current.onSync(),
      onToggleMini: () => trayHandlersRef.current.onToggleMini(),
    });
  }, [isTauri]);

  if (pinLocked) {
    return (
      <PinGate
        onUnlocked={() => {
          setPinLocked(false);
          fetchAuthAndStatus();
        }}
      />
    );
  }

  if (isTauri && miniMode) {
    return (
      <MiniWidget
        track={player.currentTrack}
        isPlaying={player.isPlaying}
        isLoading={player.isLoading}
        currentTime={player.currentTime}
        duration={player.duration}
        volume={player.volume}
        windowLayer={windowLayer}
        onTogglePlay={player.togglePlay}
        onSkipNext={player.skipNext}
        onToggleLike={player.toggleLike}
        onSeek={player.seekTo}
        onVolumeChange={player.setVolume}
        onCycleLayer={handleCycleWindowLayer}
        onExpandFull={() => handleSetMiniMode(false)}
      />
    );
  }

  return (
    <div
      className={
        isTauri
          ? 'flex h-screen w-screen flex-col overflow-hidden bg-transparent'
          : 'flex min-h-[100dvh] w-full items-stretch justify-center bg-gradient-to-br from-slate-900 via-sky-950 to-slate-900 sm:items-center sm:p-4'
      }
    >
      <div
        className={
          isTauri
            ? 'flex h-full w-full flex-col overflow-hidden rounded-[22px] bg-slate-950/18 ring-1 ring-inset ring-white/25'
            : 'flex w-full flex-col overflow-hidden bg-white/10 backdrop-blur-2xl sm:w-[520px] sm:rounded-[22px] sm:shadow-2xl sm:ring-1 sm:ring-inset sm:ring-white/25'
        }
      >
        <RadioCard
          channel={player.channel}
          track={player.currentTrack}
          activeQuality={player.activeQuality}
          isPlaying={player.isPlaying}
          isLoading={player.isLoading}
          currentTime={player.currentTime}
          duration={player.duration}
          volume={player.volume}
          auth={auth}
          syncStatus={syncStatus}
          drawerTab={drawerTab}
          undoToast={player.undoToast}
          notice={player.notice}
          expandingPages={player.expandingPages}
          refreshingDiscover={refreshingDiscover}
          isTauri={isTauri}
          windowLayer={windowLayer}
          onToggleDrawer={handleToggleDrawer}
          onTogglePlay={player.togglePlay}
          onSkipNext={player.skipNext}
          onToggleLike={player.toggleLike}
          onBlockTrack={player.blockCurrentTrack}
          onUndoBlock={player.undoBlock}
          onBlockAuthorFromToast={player.blockAuthorFromToast}
          onExpandPages={player.expandPages}
          onSeek={player.seekTo}
          onVolumeChange={player.setVolume}
          onTriggerSync={handleTriggerSync}
          onRefreshDiscover={handleRefreshDiscover}
          onOpenLogin={() => setLoginOpen(true)}
          onCycleWindowLayer={handleCycleWindowLayer}
          onEnterMiniMode={() => handleSetMiniMode(true)}
          onHideToTray={handleHideToTray}
        />

        {drawerTab === 'channels' && (
          <ChannelDrawer
            activeChannel={player.channel}
            stats={syncStatus?.stats ?? null}
            loggedIn={Boolean(auth?.logged_in)}
            refreshingDiscover={refreshingDiscover}
            onSelectChannel={(ch) => {
              player.switchChannel(ch);
            }}
            onRefreshDiscover={handleRefreshDiscover}
            onImported={handleImported}
          />
        )}

        {drawerTab === 'settings' && (
          <SettingsPanel
            auth={auth}
            syncStatus={syncStatus}
            onOpenLogin={() => setLoginOpen(true)}
            onAuthChanged={fetchAuthAndStatus}
            onTriggerSync={handleTriggerSync}
            onHqAudioChanged={player.setHqAudioEnabled}
            onNotice={player.showNotice}
          />
        )}
      </div>

      <LoginModal
        open={loginOpen}
        onClose={() => setLoginOpen(false)}
        onSuccess={handleLoginSuccess}
      />
    </div>
  );
}

export default App;
