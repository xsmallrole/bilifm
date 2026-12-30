export type ChannelId =
  | 'personal'
  | 'discover'
  | 'liked'
  | 'live_cover'
  | 'acg_other'
  | 'long_mix';

export interface ChannelMeta {
  id: ChannelId;
  name: string;
  mhz: string;
  desc: string;
}

export const CHANNELS: ChannelMeta[] = [
  { id: 'personal', name: '私人兆赫', mhz: 'MHz', desc: '全部短歌按偏好加权随机' },
  { id: 'discover', name: '探索发现', mhz: 'New MHz', desc: '按口味从 B 站挖未听新歌' },
  { id: 'liked', name: '红心兆赫', mhz: '♥ MHz', desc: '收藏的红心曲目循环' },
  { id: 'live_cover', name: '翻唱与现场', mhz: 'Live MHz', desc: '翻唱、演奏、Live 与 MV' },
  { id: 'acg_other', name: 'ACG 与原声', mhz: 'ACG MHz', desc: '原创、OST、VOCALOID 与鬼畜调教' },
  { id: 'long_mix', name: '长音频合集', mhz: 'Mix MHz', desc: '15 分钟以上歌单与学习 BGM' },
];

export function channelLabel(channelTag: string): string {
  switch (channelTag) {
    case 'discover':
      return '探索发现';
    case 'live_cover':
      return '翻唱与现场';
    case 'long_mix':
      return '长音频合集';
    case 'acg_other':
      return 'ACG 与原声';
    case 'liked':
      return '红心兆赫';
    default:
      return '私人兆赫';
  }
}

export interface Track {
  id: number;
  bvid: string;
  cid: number;
  aid: number;
  page_num: number;
  page_count: number;
  part_title: string;
  title: string;
  author_name: string;
  author_mid: number;
  cover_url: string;
  tag_name: string;
  channel_tag: string;
  source: string;
  duration: number;
  bili_view_at: number;
  weight: number;
  is_liked: boolean;
  status: string;
  error_reason: string;
  play_count: number;
  skip_count: number;
  last_played_at: number;
  created_at: number;
  updated_at: number;
  seed_title?: string;
}

export interface ChannelStats {
  personal: number;
  discover: number;
  liked: number;
  live_cover: number;
  acg_other: number;
  long_mix: number;
  total_active: number;
  blocked: number;
  unavailable: number;
}

export interface DiscoverRefreshResult {
  added: number;
  pool_size: number;
  seeds: string[];
}

export interface AuthStatus {
  logged_in: boolean;
  is_vip: boolean;
  mid: number | null;
  uname: string | null;
  face: string | null;
  cookie_expired: boolean;
  pin_required: boolean;
}

export interface QrCodeData {
  url: string;
  qrcode_key: string;
}

export interface QrPollData {
  code: number;
  status: 'confirmed' | 'waiting' | 'scanned' | 'expired' | 'unknown';
  message: string;
}

export interface SyncStatus {
  syncing: boolean;
  last_synced_at: number;
  last_synced_view_at: number;
  last_added_count: number;
  last_error: string | null;
  stats: ChannelStats;
}

export interface SyncTriggerResult {
  scanned: number;
  added: number;
  skipped: number;
  pages_fetched: number;
}

export interface ImportResult {
  imported: number;
  skipped: number;
  title: string;
}

export interface FavFolder {
  id: number;
  title: string;
  media_count: number;
}

export interface BlockedAuthor {
  author_mid: number;
  author_name: string;
  created_at: number;
}

export type AudioQualityTier = 'aac' | 'hires' | 'dolby';

export interface PrefetchResult {
  ok: boolean;
  quality: AudioQualityTier;
  audio_id: number;
  codecs: string;
  mime_type: string;
  bandwidth: number;
}

export interface SettingsData {
  lan_enabled: boolean;
  preferred_port: number;
  actual_port: number;
  lan_urls: string[];
  has_pin: boolean;
  custom_deny_keywords: string[];
  custom_allow_keywords: string[];
  hq_audio_enabled: boolean;
}

export interface UpdateSettingsPayload {
  lan_enabled?: boolean;
  preferred_port?: number;
  pin?: string;
  custom_deny_keywords?: string[];
  custom_allow_keywords?: string[];
  hq_audio_enabled?: boolean;
}

export type FeedbackEvent = 'start' | 'complete' | 'skip' | 'like' | 'unlike' | 'block' | 'unblock';
