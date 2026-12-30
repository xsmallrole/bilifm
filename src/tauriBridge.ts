import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

export type WindowLayer = 'normal' | 'top' | 'desktop';

export interface DesktopPrefs {
  mini_mode: boolean;
  window_layer: WindowLayer;
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export async function getDesktopPrefs(): Promise<DesktopPrefs | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<DesktopPrefs>('get_desktop_prefs');
  } catch (err) {
    console.error('[BiliFM] get_desktop_prefs failed:', err);
    return null;
  }
}

export async function setDrawerExpanded(expanded: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke('set_drawer_expanded', { expanded });
  } catch (err) {
    console.error('[BiliFM] set_drawer_expanded failed:', err);
  }
}

export async function setMiniMode(mini: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke('set_mini_mode', { mini });
  } catch (err) {
    console.error('[BiliFM] set_mini_mode failed:', err);
  }
}

export async function setWindowLayer(layer: WindowLayer): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke('set_window_layer', { layer });
  } catch (err) {
    console.error('[BiliFM] set_window_layer failed:', err);
  }
}

export async function hideToTray(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke('hide_to_tray');
  } catch (err) {
    console.error('[BiliFM] hide_to_tray failed:', err);
  }
}

export async function startWindowDrag(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await getCurrentWindow().startDragging();
  } catch (err) {
    console.error('[BiliFM] startDragging failed:', err);
  }
}

export async function updateTrayState(payload: {
  title: string;
  isPlaying: boolean;
  isLiked: boolean;
}): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await invoke('update_tray_state', payload);
  } catch (err) {
    console.error('[BiliFM] update_tray_state failed:', err);
  }
}

export interface TrayEventHandlers {
  onTogglePlay: () => void;
  onNext: () => void;
  onToggleLike: () => void;
  onSync: () => void;
  onToggleMini: () => void;
}

export function subscribeTrayEvents(handlers: TrayEventHandlers): () => void {
  if (!isTauriRuntime()) return () => {};

  let disposed = false;
  const unlisteners: UnlistenFn[] = [];

  const register = async () => {
    const subs = await Promise.all([
      listen('tray://toggle-play', () => handlers.onTogglePlay()),
      listen('tray://next', () => handlers.onNext()),
      listen('tray://toggle-like', () => handlers.onToggleLike()),
      listen('tray://sync', () => handlers.onSync()),
      listen('tray://toggle-mini', () => handlers.onToggleMini()),
    ]);
    if (disposed) {
      subs.forEach((u) => u());
    } else {
      unlisteners.push(...subs);
    }
  };

  register().catch(() => {});

  return () => {
    disposed = true;
    unlisteners.forEach((u) => u());
  };
}
