import type {
  AudioQualityTier,
  AuthStatus,
  BlockedAuthor,
  ChannelId,
  DiscoverRefreshResult,
  FavFolder,
  FeedbackEvent,
  ImportResult,
  PrefetchResult,
  QrCodeData,
  QrPollData,
  SettingsData,
  SyncStatus,
  SyncTriggerResult,
  Track,
  UpdateSettingsPayload,
} from '../types';

export class ApiError extends Error {
  status: number;
  code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

let onPinRequiredCallback: (() => void) | null = null;

export function setPinRequiredHandler(cb: () => void) {
  onPinRequiredCallback = cb;
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    credentials: 'include',
    headers: {
      'Content-Type': 'application/json',
      ...(init?.headers ?? {}),
    },
    ...init,
  });

  if (!res.ok) {
    let code = 'http_error';
    let msg = `HTTP ${res.status}`;
    try {
      const data = await res.json();
      if (data?.code) code = data.code;
      if (data?.error) msg = data.error;
    } catch {
      // ignore non-JSON body
    }
    if (res.status === 401 && code === 'pin_required' && onPinRequiredCallback) {
      onPinRequiredCallback();
    }
    throw new ApiError(res.status, code, msg);
  }

  return (await res.json()) as T;
}

export function coverUrl(raw: string): string {
  if (!raw) return '';
  return `/api/cover?url=${encodeURIComponent(raw)}`;
}

export function streamUrl(
  bvid: string,
  cid: number,
  opts?: { caps?: string; maxTier?: AudioQualityTier; hqTag?: string },
): string {
  const params = new URLSearchParams();
  if (opts?.caps) params.set('caps', opts.caps);
  if (opts?.maxTier && opts.maxTier !== 'dolby') params.set('max_tier', opts.maxTier);
  if (opts?.hqTag) params.set('q', opts.hqTag);
  const qs = params.toString();
  return `/api/stream/${encodeURIComponent(bvid)}/${cid}${qs ? `?${qs}` : ''}`;
}

export function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '00:00';
  const total = Math.floor(seconds);
  const hrs = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  if (hrs > 0) {
    return `${hrs}:${pad(mins)}:${pad(secs)}`;
  }
  return `${pad(mins)}:${pad(secs)}`;
}

export const api = {
  getAuthStatus: () => request<AuthStatus>('/api/auth/status'),

  verifyPin: (pin: string) =>
    request<{ ok: boolean }>('/api/auth/pin', {
      method: 'POST',
      body: JSON.stringify({ pin }),
    }),

  generateQrCode: () => request<QrCodeData>('/api/auth/qrcode', { method: 'POST' }),

  pollQrCode: (qrcodeKey: string) =>
    request<QrPollData>(`/api/auth/poll?qrcode_key=${encodeURIComponent(qrcodeKey)}`),

  logout: () => request<{ ok: boolean }>('/api/auth/logout', { method: 'POST' }),

  triggerSync: () => request<SyncTriggerResult>('/api/sync/trigger', { method: 'POST' }),

  getSyncStatus: () => request<SyncStatus>('/api/sync/status'),

  importVideo: (input: string, allPages = false) =>
    request<ImportResult>('/api/import/video', {
      method: 'POST',
      body: JSON.stringify({ input, all_pages: allPages }),
    }),

  listFavFolders: () => request<FavFolder[]>('/api/bili/fav-folders'),

  importFav: (payload: { media_id?: number; input?: string }) =>
    request<ImportResult>('/api/import/fav', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  getNextTrack: (channel: ChannelId, excludeId?: number) => {
    const params = new URLSearchParams({ channel });
    if (excludeId && excludeId > 0) {
      params.set('exclude', String(excludeId));
    }
    return request<Track | null>(`/api/radio/next?${params.toString()}`);
  },

  refreshDiscover: () =>
    request<DiscoverRefreshResult>('/api/discover/refresh', { method: 'POST' }),

  prefetchAudio: (
    bvid: string,
    cid: number,
    caps?: string,
    maxTier: AudioQualityTier = 'dolby',
  ) =>
    request<PrefetchResult>('/api/radio/prefetch', {
      method: 'POST',
      body: JSON.stringify({
        bvid,
        cid,
        caps: caps || undefined,
        max_tier: maxTier,
      }),
    }),

  sendFeedback: (trackId: number, event: FeedbackEvent, playedSec = 0) =>
    request<{ track: Track }>(`/api/tracks/${trackId}/feedback`, {
      method: 'POST',
      body: JSON.stringify({ event, played_sec: Math.max(0, Math.floor(playedSec)) }),
    }),

  expandTrackPages: (trackId: number) =>
    request<ImportResult>(`/api/tracks/${trackId}/expand-pages`, {
      method: 'POST',
    }),

  listBlockedAuthors: () => request<BlockedAuthor[]>('/api/authors/blocked'),

  blockAuthor: (mid: number, authorName: string) =>
    request<{ author_mid: number; blocked_tracks: number }>(`/api/authors/${mid}/block`, {
      method: 'POST',
      body: JSON.stringify({ author_name: authorName }),
    }),

  unblockAuthor: (mid: number, restoreTracks = false) =>
    request<{ ok: boolean; author_mid: number; restored_tracks: number }>(
      `/api/authors/${mid}/block?restore_tracks=${restoreTracks ? 'true' : 'false'}`,
      { method: 'DELETE' },
    ),

  getSettings: () => request<SettingsData>('/api/settings'),

  updateSettings: (payload: UpdateSettingsPayload) =>
    request<SettingsData>('/api/settings', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
};
