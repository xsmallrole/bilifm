import { useState } from 'react';
import { Disc3, Loader2, Lock } from 'lucide-react';
import { api } from '../api/client';

interface PinGateProps {
  onUnlocked: () => void;
}

export function PinGate({ onUnlocked }: PinGateProps) {
  const [pin, setPin] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!pin.trim() || submitting) return;
    setSubmitting(true);
    setError(null);
    try {
      await api.verifyPin(pin.trim());
      onUnlocked();
    } catch {
      setError('访问口令错误，请重试');
      setPin('');
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="flex min-h-[100dvh] items-center justify-center bg-gradient-to-br from-slate-900 via-sky-950 to-slate-900 p-4 text-white">
      <form
        onSubmit={handleSubmit}
        className="w-full max-w-[320px] rounded-[22px] border border-white/25 bg-white/10 p-6 text-center shadow-2xl backdrop-blur-2xl"
      >
        <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-white/20 text-white ring-1 ring-white/30">
          <Disc3 className="h-6 w-6" />
        </div>
        <h1 className="mt-3 text-base font-semibold text-white">BiliFM 局域网访问验证</h1>
        <p className="mt-1 text-xs text-white/65">请输入桌面端设置的 4–6 位访问口令</p>

        <div className="relative mt-4">
          <Lock className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-white/50" />
          <input
            type="password"
            inputMode="numeric"
            pattern="[0-9]*"
            maxLength={6}
            autoFocus
            value={pin}
            onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))}
            placeholder="输入 4–6 位数字 PIN"
            className="w-full rounded-xl border border-white/20 bg-white/10 py-2.5 pr-3 pl-9 text-center text-sm tracking-[0.35em] text-white placeholder:text-white/45 focus:border-white/50 focus:bg-white/15 focus:outline-none"
          />
        </div>

        {error && <p className="mt-2 text-xs text-rose-300">{error}</p>}

        <button
          type="submit"
          disabled={pin.length < 4 || submitting}
          className="mt-4 flex w-full items-center justify-center gap-1.5 rounded-xl bg-white/25 py-2.5 text-sm font-medium text-white ring-1 ring-white/30 transition-colors hover:bg-white/35 disabled:opacity-40"
        >
          {submitting && <Loader2 className="h-4 w-4 animate-spin" />}
          <span>解锁收听</span>
        </button>
      </form>
    </div>
  );
}
