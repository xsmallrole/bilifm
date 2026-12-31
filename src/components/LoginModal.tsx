import { useCallback, useEffect, useState } from 'react';
import QRCode from 'qrcode';
import { ExternalLink, Loader2, RefreshCw, X } from 'lucide-react';
import { api } from '../api/client';
import { isHarmonyRuntime, openExternalUrlInHarmony } from '../harmonyBridge';

interface LoginModalProps {
  open: boolean;
  onClose: () => void;
  onSuccess: () => void;
}

export function LoginModal({ open, onClose, onSuccess }: LoginModalProps) {
  const [qrDataUrl, setQrDataUrl] = useState<string>('');
  const [qrRawUrl, setQrRawUrl] = useState<string>('');
  const [qrcodeKey, setQrcodeKey] = useState<string>('');
  const [statusText, setStatusText] = useState<string>('正在生成登录二维码…');
  const [expired, setExpired] = useState(false);
  const [loading, setLoading] = useState(false);
  const isHarmony = isHarmonyRuntime();

  const loadQr = useCallback(async () => {
    setLoading(true);
    setExpired(false);
    setStatusText('正在生成登录二维码…');
    try {
      const data = await api.generateQrCode();
      const img = await QRCode.toDataURL(data.url, {
        width: 200,
        margin: 1,
        color: { dark: '#0f172a', light: '#ffffff' },
      });
      setQrDataUrl(img);
      setQrRawUrl(data.url);
      setQrcodeKey(data.qrcode_key);
      setStatusText(
        isHarmony ? '可跳转本机授权，或用另一台设备 B 站扫码' : '请打开手机哔哩哔哩 App 扫一扫',
      );
    } catch (err) {
      setStatusText(err instanceof Error ? err.message : '生成二维码失败');
      setExpired(true);
    } finally {
      setLoading(false);
    }
  }, [isHarmony]);

  useEffect(() => {
    if (open) {
      loadQr();
    } else {
      setQrcodeKey('');
    }
  }, [open, loadQr]);

  useEffect(() => {
    if (!open || !qrcodeKey || expired) return;

    const timer = window.setInterval(async () => {
      try {
        const res = await api.pollQrCode(qrcodeKey);
        if (res.status === 'confirmed') {
          window.clearInterval(timer);
          setStatusText('登录成功！正在启动观看历史同步…');
          onSuccess();
          onClose();
        } else if (res.status === 'scanned') {
          setStatusText('已扫码，请在手机上点击确认登录');
        } else if (res.status === 'expired') {
          setExpired(true);
          setStatusText('二维码已过期，请点击刷新');
        }
      } catch {
        // Ignore transient poll errors
      }
    }, 2000);

    return () => window.clearInterval(timer);
  }, [open, qrcodeKey, expired, onSuccess, onClose]);

  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center rounded-[22px] bg-slate-950/65 p-4 backdrop-blur-md">
      <div className="relative w-full max-w-[290px] rounded-2xl border border-white/25 bg-slate-900/85 p-5 text-center text-white shadow-2xl backdrop-blur-xl">
        <button
          type="button"
          onClick={onClose}
          className="absolute top-3 right-3 rounded-full p-1 text-white/60 hover:bg-white/15 hover:text-white"
        >
          <X className="h-4 w-4" />
        </button>

        <h2 className="text-sm font-semibold text-white">B 站扫码登录</h2>
        <p className="mt-1 text-[11px] text-white/60">
          Cookie 仅保存在本机 SQLite，不上传任何第三方服务器
        </p>

        <div className="relative mx-auto mt-3.5 flex h-[164px] w-[164px] items-center justify-center overflow-hidden rounded-xl bg-white shadow-md">
          {loading ? (
            <Loader2 className="h-6 w-6 animate-spin text-emerald-600" />
          ) : qrDataUrl ? (
            <img src={qrDataUrl} alt="Bilibili Login QR" className="h-full w-full p-1.5" />
          ) : null}

          {expired && !loading && (
            <button
              type="button"
              onClick={loadQr}
              className="absolute inset-0 flex flex-col items-center justify-center gap-1 bg-white/92 text-xs font-medium text-emerald-700"
            >
              <RefreshCw className="h-5 w-5" />
              <span>点击刷新二维码</span>
            </button>
          )}
        </div>

        <p className="mt-3 text-xs font-medium text-white/80">{statusText}</p>

        {isHarmony && qrRawUrl && !expired && !loading && (
          <button
            type="button"
            onClick={() => openExternalUrlInHarmony(qrRawUrl)}
            className="mt-2.5 inline-flex items-center justify-center gap-1.5 rounded-full bg-emerald-500/85 px-3.5 py-1.5 text-xs font-medium text-white shadow transition-colors hover:bg-emerald-500"
          >
            <ExternalLink className="h-3.5 w-3.5" />
            <span>打开授权链接登录</span>
          </button>
        )}
      </div>
    </div>
  );
}
