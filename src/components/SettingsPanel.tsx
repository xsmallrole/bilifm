import { useCallback, useEffect, useState } from 'react';
import QRCode from 'qrcode';
import {
  AudioLines,
  Check,
  Copy,
  Filter,
  Loader2,
  Lock,
  LogOut,
  RefreshCw,
  ShieldBan,
  UserCheck,
  Wifi,
} from 'lucide-react';
import { api, coverUrl } from '../api/client';
import { probeAudioCapabilities } from '../hooks/useRadioPlayer';
import type {
  AuthStatus,
  BlockedAuthor,
  SettingsData,
  SyncStatus,
} from '../types';

interface SettingsPanelProps {
  auth: AuthStatus | null;
  syncStatus: SyncStatus | null;
  onOpenLogin: () => void;
  onAuthChanged: () => void;
  onTriggerSync: () => void;
  onHqAudioChanged?: (enabled: boolean) => void;
  onNotice: (msg: string, kind?: 'info' | 'error') => void;
}

export function SettingsPanel({
  auth,
  syncStatus,
  onOpenLogin,
  onAuthChanged,
  onTriggerSync,
  onHqAudioChanged,
  onNotice,
}: SettingsPanelProps) {
  const [settings, setSettings] = useState<SettingsData | null>(null);
  const [blockedAuthors, setBlockedAuthors] = useState<BlockedAuthor[]>([]);
  const [restoreOnUnblock, setRestoreOnUnblock] = useState(false);

  const [pinInput, setPinInput] = useState('');
  const [denyInput, setDenyInput] = useState('');
  const [allowInput, setAllowInput] = useState('');
  const [savingLan, setSavingLan] = useState(false);
  const [savingQuality, setSavingQuality] = useState(false);
  const [savingPin, setSavingPin] = useState(false);
  const [savingKeywords, setSavingKeywords] = useState(false);
  const [lanQr, setLanQr] = useState<string>('');
  const [copiedUrl, setCopiedUrl] = useState<string | null>(null);
  const [caps] = useState(() => probeAudioCapabilities());

  const loadAll = useCallback(async () => {
    try {
      const [s, authors] = await Promise.all([api.getSettings(), api.listBlockedAuthors()]);
      setSettings(s);
      setBlockedAuthors(authors);
      setDenyInput(s.custom_deny_keywords.join(', '));
      setAllowInput(s.custom_allow_keywords.join(', '));
    } catch {
      // ignore
    }
  }, []);

  useEffect(() => {
    loadAll();
  }, [loadAll]);

  useEffect(() => {
    const primaryUrl = settings?.lan_enabled ? settings.lan_urls[0] : '';
    if (!primaryUrl) {
      setLanQr('');
      return;
    }
    QRCode.toDataURL(primaryUrl, {
      width: 140,
      margin: 1,
      color: { dark: '#0f172a', light: '#ffffff' },
    })
      .then(setLanQr)
      .catch(() => setLanQr(''));
  }, [settings?.lan_enabled, settings?.lan_urls]);

  const handleToggleLan = async () => {
    if (!settings || savingLan) return;
    setSavingLan(true);
    try {
      const nextLan = !settings.lan_enabled;
      const updated = await api.updateSettings({ lan_enabled: nextLan });
      setSettings(updated);
      onNotice(nextLan ? '已开启局域网 / Tailscale 访问（热生效）' : '已切换为仅本机访问');
      window.setTimeout(() => {
        api.getSettings().then(setSettings).catch(() => {});
      }, 250);
    } catch (err) {
      onNotice(err instanceof Error ? err.message : '切换失败', 'error');
    } finally {
      setSavingLan(false);
    }
  };

  const isVip = Boolean(auth?.logged_in && auth?.is_vip);

  const handleToggleHqAudio = async () => {
    if (!settings || !isVip || savingQuality) return;
    setSavingQuality(true);
    try {
      const nextVal = !settings.hq_audio_enabled;
      const updated = await api.updateSettings({ hq_audio_enabled: nextVal });
      setSettings(updated);
      onHqAudioChanged?.(updated.hq_audio_enabled);
      onNotice(
        updated.hq_audio_enabled
          ? '已开启高阶音质（杜比 → Hi-Res → 标准 AAC，切歌生效）'
          : '已关闭高阶音质，统一使用标准高码率 AAC',
      );
    } catch (err) {
      onNotice(err instanceof Error ? err.message : '音质设置保存失败', 'error');
    } finally {
      setSavingQuality(false);
    }
  };

  const handleSavePin = async (e: React.FormEvent) => {
    e.preventDefault();
    if (savingPin) return;
    setSavingPin(true);
    try {
      const updated = await api.updateSettings({ pin: pinInput.trim() });
      setSettings(updated);
      setPinInput('');
      onNotice(updated.has_pin ? '已更新局域网访问口令' : '已关闭访问口令');
    } catch (err) {
      onNotice(err instanceof Error ? err.message : '保存口令失败', 'error');
    } finally {
      setSavingPin(false);
    }
  };

  const handleClearPin = async () => {
    if (savingPin) return;
    setSavingPin(true);
    try {
      const updated = await api.updateSettings({ pin: '' });
      setSettings(updated);
      setPinInput('');
      onNotice('已清除访问口令');
    } catch (err) {
      onNotice(err instanceof Error ? err.message : '清除口令失败', 'error');
    } finally {
      setSavingPin(false);
    }
  };

  const handleSaveKeywords = async (e: React.FormEvent) => {
    e.preventDefault();
    if (savingKeywords) return;
    setSavingKeywords(true);
    try {
      const splitList = (raw: string) =>
        raw
          .split(/[,，\n]/)
          .map((s) => s.trim())
          .filter(Boolean);
      const updated = await api.updateSettings({
        custom_deny_keywords: splitList(denyInput),
        custom_allow_keywords: splitList(allowInput),
      });
      setSettings(updated);
      onNotice('过滤关键词已保存（对后续同步生效）');
    } catch (err) {
      onNotice(err instanceof Error ? err.message : '保存失败', 'error');
    } finally {
      setSavingKeywords(false);
    }
  };

  const handleUnblockAuthor = async (author: BlockedAuthor) => {
    try {
      const res = await api.unblockAuthor(author.author_mid, restoreOnUnblock);
      setBlockedAuthors((prev) => prev.filter((a) => a.author_mid !== author.author_mid));
      onNotice(
        restoreOnUnblock
          ? `已解封「${author.author_name}」（恢复 ${res.restored_tracks} 首）`
          : `已解封「${author.author_name}」`,
      );
      onAuthChanged();
    } catch {
      onNotice('解封失败', 'error');
    }
  };

  const handleLogout = async () => {
    try {
      await api.logout();
      onAuthChanged();
      onNotice('已退出 B 站账号（本地曲库与红心已保留）');
    } catch {
      onNotice('退出失败', 'error');
    }
  };

  const handleCopy = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      setCopiedUrl(url);
      window.setTimeout(() => setCopiedUrl(null), 1500);
    } catch {
      onNotice('复制失败，请手动选中复制', 'error');
    }
  };

  const lastSyncStr = syncStatus?.last_synced_at
    ? new Date(syncStatus.last_synced_at * 1000).toLocaleTimeString('zh-CN', {
        hour: '2-digit',
        minute: '2-digit',
      })
    : '尚未同步';

  return (
    <div className="fm-scroll flex flex-col gap-3.5 overflow-y-auto border-t border-white/15 bg-slate-950/35 px-4 py-3.5 text-white sm:h-[300px]">
      {/* Bilibili Account Card */}
      <div className="flex items-center justify-between rounded-2xl border border-white/15 bg-white/8 px-3 py-2.5">
        <div className="flex min-w-0 items-center gap-2.5">
          {auth?.face ? (
            <img
              src={coverUrl(auth.face)}
              alt={auth.uname ?? 'avatar'}
              className="h-9 w-9 rounded-full object-cover ring-1 ring-white/25"
            />
          ) : (
            <div className="flex h-9 w-9 items-center justify-center rounded-full bg-white/15 text-xs font-semibold text-white">
              B
            </div>
          )}
          <div className="min-w-0">
            <p className="truncate text-xs font-semibold text-white">
              {auth?.logged_in
                ? auth.uname || `UID ${auth.mid}`
                : auth?.cookie_expired
                  ? '登录态已过期'
                  : '未登录 B 站'}
            </p>
            <p className="text-[10px] text-white/60">
              上次同步：{lastSyncStr} · 有效曲目 {syncStatus?.stats.total_active ?? 0} 首
            </p>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {auth?.logged_in ? (
            <>
              <button
                type="button"
                onClick={onTriggerSync}
                disabled={syncStatus?.syncing}
                className="inline-flex items-center gap-1 rounded-full border border-white/20 bg-white/12 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-white/22 disabled:opacity-50"
              >
                <RefreshCw
                  className={`h-3 w-3 ${syncStatus?.syncing ? 'animate-spin text-emerald-300' : ''}`}
                />
                同步
              </button>
              <button
                type="button"
                onClick={handleLogout}
                title="退出登录"
                className="rounded-full border border-white/20 bg-white/10 p-1.5 text-white/75 hover:border-rose-300/40 hover:bg-rose-500/20 hover:text-rose-200"
              >
                <LogOut className="h-3.5 w-3.5" />
              </button>
            </>
          ) : (
            <button
              type="button"
              onClick={onOpenLogin}
              className="rounded-full bg-white/25 px-3 py-1 text-[11px] font-medium text-white ring-1 ring-white/30 hover:bg-white/35"
            >
              扫码登录
            </button>
          )}
        </div>
      </div>

      {/* VIP Audio Fallback Chain: Dolby -> Hi-Res -> Standard AAC */}
      <div className="space-y-2 rounded-2xl border border-white/15 bg-white/8 p-3">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5">
            <AudioLines className="h-3.5 w-3.5 text-amber-300" />
            <span className="text-xs font-semibold text-white/95">大会员高阶音质回落</span>
            <span
              className={`rounded-full px-1.5 py-0.5 text-[9px] font-medium ${
                isVip
                  ? 'bg-emerald-400/20 text-emerald-200 ring-1 ring-emerald-300/30'
                  : 'bg-white/12 text-white/55'
              }`}
            >
              {isVip ? '大会员' : '未激活'}
            </span>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={Boolean(isVip && settings?.hq_audio_enabled)}
            disabled={!settings || !isVip || savingQuality}
            onClick={handleToggleHqAudio}
            title={isVip ? '开启/关闭 杜比 → Hi-Res → AAC 自动回落' : '需登录大会员账号后激活'}
            className={`relative inline-flex h-5 w-9 shrink-0 rounded-full transition-colors disabled:cursor-not-allowed disabled:opacity-45 ${
              isVip && settings?.hq_audio_enabled
                ? 'cursor-pointer bg-amber-400/80'
                : 'cursor-pointer bg-white/25'
            }`}
          >
            <span
              className={`inline-block h-4 w-4 translate-y-0.5 rounded-full bg-white shadow-xs transition-transform ${
                isVip && settings?.hq_audio_enabled ? 'translate-x-4.5' : 'translate-x-0.5'
              }`}
            />
          </button>
        </div>

        <p className="text-[10px] leading-relaxed text-white/60">
          {isVip
            ? `开启后自动按「杜比全景声 → Hi-Res 无损 → 标准 AAC」顺序回落（本机探测：杜比 ${caps.dolby ? '✓' : '×'} · FLAC ${caps.flac ? '✓' : '×'}），切歌生效。`
            : '仅登录 B 站大会员账号后激活「杜比 → Hi-Res → AAC」自动回落；当前固定播放标准高码率 AAC。'}
        </p>
      </div>

      {/* LAN / Tailscale + Phone QR */}
      <div className="space-y-2.5 rounded-2xl border border-white/15 bg-white/8 p-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5">
            <Wifi className="h-3.5 w-3.5 text-emerald-300" />
            <span className="text-xs font-semibold text-white/95">
              允许局域网 / Tailscale 手机访问
            </span>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={Boolean(settings?.lan_enabled)}
            disabled={!settings || savingLan}
            onClick={handleToggleLan}
            className={`relative inline-flex h-5 w-9 shrink-0 cursor-pointer rounded-full transition-colors ${
              settings?.lan_enabled ? 'bg-emerald-400/80' : 'bg-white/25'
            }`}
          >
            <span
              className={`inline-block h-4 w-4 translate-y-0.5 rounded-full bg-white shadow-xs transition-transform ${
                settings?.lan_enabled ? 'translate-x-4.5' : 'translate-x-0.5'
              }`}
            />
          </button>
        </div>

        <p className="text-[11px] text-white/65">
          当前实际监听端口：<strong className="font-mono text-white">{settings?.actual_port ?? 18420}</strong>
          {settings && settings.actual_port !== settings.preferred_port
            ? `（默认 ${settings.preferred_port} 被占用，已自动顺延）`
            : ''}
        </p>

        {settings?.lan_enabled && settings.lan_urls.length > 0 && (
          <div className="flex items-center gap-3 rounded-xl border border-white/15 bg-black/25 p-2.5">
            {lanQr && (
              <img
                src={lanQr}
                alt="LAN URL QR"
                className="h-20 w-20 shrink-0 rounded-lg bg-white p-1"
              />
            )}
            <div className="min-w-0 flex-1 space-y-1.5">
              <p className="text-[11px] font-medium text-white/85">
                手机扫码或浏览器打开：
              </p>
              {settings.lan_urls.map((url) => (
                <div key={url} className="flex items-center gap-1">
                  <code className="truncate rounded-md bg-white/12 px-1.5 py-0.5 text-[11px] text-emerald-200">
                    {url}
                  </code>
                  <button
                    type="button"
                    onClick={() => handleCopy(url)}
                    className="shrink-0 rounded p-1 text-white/65 hover:bg-white/15 hover:text-white"
                    title="复制地址"
                  >
                    {copiedUrl === url ? (
                      <Check className="h-3 w-3 text-emerald-300" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Optional 4-6 digit PIN */}
        <form onSubmit={handleSavePin} className="flex items-center gap-1.5 pt-1">
          <div className="relative flex-1">
            <Lock className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-white/45" />
            <input
              type="password"
              inputMode="numeric"
              maxLength={6}
              value={pinInput}
              onChange={(e) => setPinInput(e.target.value.replace(/\D/g, ''))}
              placeholder={
                settings?.has_pin
                  ? '已启用 PIN（输入 4–6 位修改）'
                  : '可选：设置 4–6 位局域网访问 PIN'
              }
              className="w-full rounded-xl border border-white/18 bg-white/10 py-1.5 pr-2.5 pl-8 text-xs text-white placeholder:text-white/45 focus:border-white/45 focus:outline-none"
            />
          </div>
          <button
            type="submit"
            disabled={pinInput.length < 4 || savingPin}
            className="shrink-0 rounded-xl bg-white/25 px-3 py-1.5 text-xs font-medium text-white hover:bg-white/35 disabled:opacity-40"
          >
            {savingPin ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : '保存 PIN'}
          </button>
          {settings?.has_pin && (
            <button
              type="button"
              onClick={handleClearPin}
              disabled={savingPin}
              className="shrink-0 rounded-xl border border-rose-300/35 bg-rose-500/20 px-2.5 py-1.5 text-xs text-rose-200 hover:bg-rose-500/30"
            >
              清除
            </button>
          )}
        </form>
      </div>

      {/* Custom Filter Keywords */}
      <form
        onSubmit={handleSaveKeywords}
        className="space-y-2 rounded-2xl border border-white/15 bg-white/8 p-3"
      >
        <div className="flex items-center justify-between">
          <span className="flex items-center gap-1.5 text-xs font-semibold text-white/95">
            <Filter className="h-3.5 w-3.5 text-emerald-300" />
            自定义过滤词（逗号分隔，仅对新同步生效）
          </span>
          <button
            type="submit"
            disabled={savingKeywords}
            className="rounded-full bg-white/25 px-3 py-1 text-[11px] font-medium text-white hover:bg-white/35 disabled:opacity-45"
          >
            {savingKeywords ? '保存中' : '保存'}
          </button>
        </div>
        <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
          <input
            type="text"
            value={denyInput}
            onChange={(e) => setDenyInput(e.target.value)}
            placeholder="额外降噪屏蔽词（如：鬼畜, 吐槽）"
            className="rounded-xl border border-white/18 bg-white/10 px-2.5 py-1.5 text-xs text-white placeholder:text-white/45 focus:border-white/45 focus:outline-none"
          />
          <input
            type="text"
            value={allowInput}
            onChange={(e) => setAllowInput(e.target.value)}
            placeholder="额外跨分区捞回词（如：Lo-Fi, 爵士）"
            className="rounded-xl border border-white/18 bg-white/10 px-2.5 py-1.5 text-xs text-white placeholder:text-white/45 focus:border-white/45 focus:outline-none"
          />
        </div>
      </form>

      {/* Blocked UP Authors */}
      <div className="space-y-2 rounded-2xl border border-white/15 bg-white/8 p-3">
        <div className="flex items-center justify-between">
          <span className="flex items-center gap-1.5 text-xs font-semibold text-white/95">
            <ShieldBan className="h-3.5 w-3.5 text-rose-300" />
            已拉黑 UP 主（{blockedAuthors.length}）
          </span>
          {blockedAuthors.length > 0 && (
            <label className="inline-flex cursor-pointer items-center gap-1 text-[11px] text-white/65">
              <input
                type="checkbox"
                checked={restoreOnUnblock}
                onChange={(e) => setRestoreOnUnblock(e.target.checked)}
                className="accent-emerald-400"
              />
              <span>解封时恢复曲目</span>
            </label>
          )}
        </div>

        {blockedAuthors.length === 0 ? (
          <p className="text-[11px] text-white/45">暂无拉黑的 UP 主。</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {blockedAuthors.map((author) => (
              <div
                key={author.author_mid}
                className="inline-flex items-center gap-1.5 rounded-full border border-white/20 bg-white/10 px-2.5 py-1 text-[11px] text-white/90"
              >
                <span className="max-w-[120px] truncate">{author.author_name}</span>
                <button
                  type="button"
                  onClick={() => handleUnblockAuthor(author)}
                  className="inline-flex items-center gap-0.5 text-emerald-300 hover:underline"
                >
                  <UserCheck className="h-3 w-3" />
                  解封
                </button>
              </div>
            ))}
          </div>
        )}
      </div>

      <p className="pb-0.5 text-center text-[10px] text-white/35">BiliFM v0.5.0</p>
    </div>
  );
}
