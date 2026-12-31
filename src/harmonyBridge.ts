export interface HarmonyMediaMetadata {
  assetId: string;
  title: string;
  artist: string;
  album: string;
  coverUrl: string;
  durationMs: number;
  isLiked: boolean;
}

interface HarmonyNativeBridge {
  updateMetadata?: (payloadJson: string) => void;
  updatePlaybackState?: (isPlaying: boolean, positionMs: number, durationMs: number) => void;
  openExternalUrl?: (url: string) => void;
}

export interface HarmonyControlHandlers {
  play: () => void;
  pause: () => void;
  togglePlay: () => void;
  next: () => void;
  seekTo: (seconds: number) => void;
  toggleLike: () => void;
}

declare global {
  interface Window {
    bilifmHarmony?: HarmonyNativeBridge;
    __bilifmHarmonyControl?: HarmonyControlHandlers;
  }
}

export function isHarmonyRuntime(): boolean {
  return typeof window !== 'undefined' && Boolean(window.bilifmHarmony);
}

export function updateHarmonyMetadata(meta: HarmonyMediaMetadata): void {
  if (!isHarmonyRuntime()) return;
  try {
    window.bilifmHarmony?.updateMetadata?.(JSON.stringify(meta));
  } catch {
    // ignore bridge errors
  }
}

export function updateHarmonyPlaybackState(
  isPlaying: boolean,
  positionMs: number,
  durationMs: number,
): void {
  if (!isHarmonyRuntime()) return;
  try {
    window.bilifmHarmony?.updatePlaybackState?.(
      Boolean(isPlaying),
      Math.max(0, Math.round(positionMs)),
      Math.max(0, Math.round(durationMs)),
    );
  } catch {
    // ignore bridge errors
  }
}

export function openExternalUrlInHarmony(url: string): boolean {
  if (!isHarmonyRuntime() || !window.bilifmHarmony?.openExternalUrl) {
    return false;
  }
  try {
    window.bilifmHarmony.openExternalUrl(url);
    return true;
  } catch {
    return false;
  }
}

export function registerHarmonyControls(handlers: HarmonyControlHandlers): () => void {
  if (typeof window === 'undefined') return () => {};
  window.__bilifmHarmonyControl = handlers;
  return () => {
    if (window.__bilifmHarmonyControl === handlers) {
      delete window.__bilifmHarmonyControl;
    }
  };
}
