import { useCallback, useEffect, useRef, useState } from 'react';
import { api, coverUrl, streamUrl } from '../api/client';
import {
  registerHarmonyControls,
  updateHarmonyMetadata,
  updateHarmonyPlaybackState,
} from '../harmonyBridge';
import {
  channelLabel,
  type AudioQualityTier,
  type ChannelId,
  type Track,
} from '../types';

const LS_CHANNEL = 'bilifm_channel';
const LS_VOLUME = 'bilifm_volume';
const LS_LAST_TRACK = 'bilifm_last_track';
const LS_HQ_AUDIO = 'bilifm_hq_audio';
const MAX_CONSECUTIVE_ERRORS = 5;
/** Rebuild the underlying HTMLAudioElement after pausing this long (defeats macOS WKWebView AVPlayer volume desync) */
const LONG_PAUSE_REBUILD_MS = 15_000;

let cachedAudioCaps: { flac: boolean; dolby: boolean } | null = null;

/** Probes browser/WebView codec support ONCE per session (never recreates <audio> on re-renders). */
export function probeAudioCapabilities(): { flac: boolean; dolby: boolean } {
  if (cachedAudioCaps) return cachedAudioCaps;
  if (typeof document === 'undefined') {
    cachedAudioCaps = { flac: false, dolby: false };
    return cachedAudioCaps;
  }
  try {
    const probe = document.createElement('audio');
    const flac = Boolean(
      probe.canPlayType('audio/mp4; codecs="fLaC"') ||
        probe.canPlayType('audio/mp4; codecs="flac"'),
    );
    const dolby = Boolean(
      probe.canPlayType('audio/mp4; codecs="ec-3"') ||
        probe.canPlayType('audio/mp4; codecs="ac-3"'),
    );
    cachedAudioCaps = { flac, dolby };
    return cachedAudioCaps;
  } catch {
    cachedAudioCaps = { flac: false, dolby: false };
    return cachedAudioCaps;
  }
}

function loadStoredHqEnabled(): boolean {
  const val = localStorage.getItem(LS_HQ_AUDIO);
  if (val === 'false' || val === '0') return false;
  return true;
}

export interface UndoBlockToast {
  track: Track;
}

export interface NoticeToast {
  text: string;
  kind?: 'info' | 'error';
}

function loadStoredChannel(): ChannelId {
  const val = localStorage.getItem(LS_CHANNEL);
  if (
    val === 'personal' ||
    val === 'discover' ||
    val === 'liked' ||
    val === 'live_cover' ||
    val === 'acg_other' ||
    val === 'long_mix'
  ) {
    return val;
  }
  return 'personal';
}

function loadStoredVolume(): number {
  const raw = localStorage.getItem(LS_VOLUME);
  const num = raw ? Number(raw) : 0.55;
  if (!Number.isFinite(num)) return 0.55;
  return Math.min(1, Math.max(0, num));
}

/** Perceptual volume curve (v^2.4) so low volumes have fine, gentle control on studio DACs */
function sliderToGain(slider: number): number {
  const clamped = Math.min(1, Math.max(0, slider));
  if (clamped <= 0) return 0;
  return Math.min(1, Math.pow(clamped, 2.4));
}

function loadStoredTrack(): Track | null {
  try {
    const raw = localStorage.getItem(LS_LAST_TRACK);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Track;
    return parsed?.bvid && parsed?.cid ? parsed : null;
  } catch {
    return null;
  }
}

export function useRadioPlayer(options: {
  enabled: boolean;
  isVip?: boolean;
  onStatsMutated?: () => void;
}) {
  const { enabled, isVip = false, onStatsMutated } = options;

  const [channel, setChannelState] = useState<ChannelId>(loadStoredChannel);
  const [currentTrack, setCurrentTrack] = useState<Track | null>(loadStoredTrack);
  const [isPlaying, setIsPlaying] = useState(false);
  const [isLoading, setIsLoading] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolumeState] = useState<number>(loadStoredVolume);
  const [undoToast, setUndoToast] = useState<UndoBlockToast | null>(null);
  const [notice, setNotice] = useState<NoticeToast | null>(null);
  const [expandingPages, setExpandingPages] = useState(false);
  const [activeQuality, setActiveQuality] = useState<AudioQualityTier | null>(null);

  const audioRef = useRef<HTMLAudioElement | null>(null);
  const audioCleanupRef = useRef<(() => void) | null>(null);
  const volumeSyncTimerRef = useRef<number | null>(null);
  const syncingVolumeRef = useRef(false);
  const pausedAtRef = useRef<number>(Date.now());
  const needsRebuildRef = useRef(false);
  const pendingResumeSeekRef = useRef<number | null>(null);
  const currentTimeRef = useRef(0);
  const currentTrackRef = useRef<Track | null>(currentTrack);
  const channelRef = useRef<ChannelId>(channel);
  const volumeRef = useRef<number>(volume);
  const isVipRef = useRef<boolean>(isVip);
  const hqAudioEnabledRef = useRef<boolean>(loadStoredHqEnabled());
  const detectedCapsRef = useRef<{ flac: boolean; dolby: boolean } | null>(null);
  if (detectedCapsRef.current === null) {
    detectedCapsRef.current = probeAudioCapabilities();
  }
  const sessionDisabledCodecsRef = useRef<{ flac: boolean; dolby: boolean }>({
    flac: false,
    dolby: false,
  });
  const codecFailCountRef = useRef<{ flac: number; dolby: number }>({ flac: 0, dolby: 0 });
  const currentTrackMaxTierRef = useRef<AudioQualityTier>('dolby');
  const activeQualityRef = useRef<AudioQualityTier | null>(null);
  const onStatsMutatedRef = useRef<(() => void) | undefined>(onStatsMutated);
  const lastPosSyncAtRef = useRef<number>(0);
  const nextTrackRef = useRef<{
    channel: ChannelId;
    track: Track;
    quality?: AudioQualityTier;
  } | null>(null);
  const wantPlayRef = useRef(false);
  const consecutiveErrorsRef = useRef(0);
  const undoTimerRef = useRef<number | null>(null);
  const noticeTimerRef = useRef<number | null>(null);
  const prefetchSeqRef = useRef(0);
  const startedTrackIdRef = useRef<number | null>(null);
  const advanceToNextRef = useRef<
    (
      reason: 'ended' | 'skip' | 'block' | 'error' | 'channel_switch',
      targetChannel?: ChannelId,
      autoPlay?: boolean,
    ) => Promise<void>
  >(async () => {});
  const showNoticeRef = useRef<(text: string, kind?: 'info' | 'error', ms?: number) => void>(
    () => {},
  );

  currentTrackRef.current = currentTrack;
  channelRef.current = channel;
  volumeRef.current = volume;
  isVipRef.current = isVip;
  onStatsMutatedRef.current = onStatsMutated;

  const showNotice = useCallback((text: string, kind: 'info' | 'error' = 'info', ms = 3200) => {
    setNotice({ text, kind });
    if (noticeTimerRef.current) window.clearTimeout(noticeTimerRef.current);
    noticeTimerRef.current = window.setTimeout(() => setNotice(null), ms);
  }, []);
  showNoticeRef.current = showNotice;

  const getEffectiveCaps = useCallback((): string => {
    if (!isVipRef.current || !hqAudioEnabledRef.current) return '';
    const detected = detectedCapsRef.current ?? { flac: false, dolby: false };
    const caps: string[] = [];
    if (detected.dolby && !sessionDisabledCodecsRef.current.dolby) {
      caps.push('dolby');
    }
    if (detected.flac && !sessionDisabledCodecsRef.current.flac) {
      caps.push('flac');
    }
    return caps.join(',');
  }, []);

  const buildTrackStreamUrl = useCallback(
    (track: Track, maxTier: AudioQualityTier): string => {
      const vipHq = isVipRef.current && hqAudioEnabledRef.current;
      const effectiveTier: AudioQualityTier = vipHq ? maxTier : 'aac';
      const caps = effectiveTier === 'aac' ? '' : getEffectiveCaps();
      return streamUrl(track.bvid, track.cid, {
        caps,
        maxTier: effectiveTier,
        hqTag: vipHq ? `vip-${effectiveTier}` : 'aac',
      });
    },
    [getEffectiveCaps],
  );

  /**
   * Synchronizes desired volume to HTMLAudioElement.
   * WebKit short-circuits `if (m_volume == volume) return;` without sending IPC to WebKit.GPU's AVPlayer,
   * so `forceNudge` writes a +/-0.001 step first to guarantee the native player receives the attenuated gain.
   */
  const applyVolumeToAudio = useCallback(
    (
      audio: HTMLAudioElement,
      sliderVal: number,
      opts?: { forceNudge?: boolean; keepMuted?: boolean },
    ) => {
      const gain = sliderToGain(sliderVal);
      syncingVolumeRef.current = true;
      try {
        if (gain <= 0) {
          audio.volume = 0;
          audio.muted = true;
          return;
        }
        if (opts?.forceNudge || Math.abs(audio.volume - gain) < 0.0005) {
          const nudge = gain > 0.002 ? gain - 0.001 : gain + 0.001;
          audio.volume = nudge;
        }
        audio.volume = gain;
        if (!opts?.keepMuted) {
          audio.muted = false;
        }
      } finally {
        syncingVolumeRef.current = false;
      }
    },
    [],
  );

  /** Creates a brand-new HTMLAudioElement with full event bindings & volume watchdog, tearing down any prior instance. */
  const createAndBindAudio = useCallback((): HTMLAudioElement => {
    if (volumeSyncTimerRef.current) {
      window.clearTimeout(volumeSyncTimerRef.current);
      volumeSyncTimerRef.current = null;
    }
    audioCleanupRef.current?.();
    audioCleanupRef.current = null;

    const audio = new Audio();
    audio.preload = 'auto';
    audio.muted = true;
    applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: true });
    audioRef.current = audio;

    const scheduleSafeUnmuteSync = () => {
      if (pendingResumeSeekRef.current !== null || audio.seeking) return;
      applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: false });
      if (volumeSyncTimerRef.current) window.clearTimeout(volumeSyncTimerRef.current);
      volumeSyncTimerRef.current = window.setTimeout(() => {
        volumeSyncTimerRef.current = null;
        if (
          audioRef.current === audio &&
          !audio.paused &&
          !audio.seeking &&
          pendingResumeSeekRef.current === null
        ) {
          applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: false });
        }
      }, 80);
    };

    const onPlay = () => {
      // Keep muted until `playing` fires so AVPlayer never outputs a single unattenuated frame
      applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: true });
      setIsPlaying(true);
    };
    const onPlaying = () => {
      scheduleSafeUnmuteSync();
      setIsPlaying(true);
      setIsLoading(false);
      consecutiveErrorsRef.current = 0;
    };
    const onSeeked = () => {
      if (!audio.paused && wantPlayRef.current && pendingResumeSeekRef.current === null) {
        scheduleSafeUnmuteSync();
      }
    };
    const onPause = () => {
      pausedAtRef.current = Date.now();
      if (volumeSyncTimerRef.current) {
        window.clearTimeout(volumeSyncTimerRef.current);
        volumeSyncTimerRef.current = null;
      }
      setIsPlaying(false);
      setIsLoading(false);
    };
    const onWaiting = () => {
      if (wantPlayRef.current) setIsLoading(true);
    };
    const onTimeUpdate = () => {
      if (pendingResumeSeekRef.current !== null) return;
      const t = audio.currentTime || 0;
      currentTimeRef.current = t;
      setCurrentTime(t);
    };
    const onLoadedMetadata = () => {
      if (Number.isFinite(audio.duration) && audio.duration > 0) {
        setDuration(audio.duration);
      }
      if (pendingResumeSeekRef.current !== null) {
        const requested = pendingResumeSeekRef.current;
        pendingResumeSeekRef.current = null;
        const safeTarget =
          Number.isFinite(audio.duration) && audio.duration > 2
            ? Math.min(requested, audio.duration - 1)
            : requested;
        if (safeTarget > 0.5) {
          try {
            audio.currentTime = safeTarget;
          } catch {
            // ignore seek error on unseekable stream
          }
        }
        if (!audio.paused && !audio.seeking) {
          scheduleSafeUnmuteSync();
        }
      } else {
        applyVolumeToAudio(audio, volumeRef.current, {
          forceNudge: true,
          keepMuted: audio.paused,
        });
      }
    };
    const onVolumeChange = () => {
      if (syncingVolumeRef.current) return;
      const expected = sliderToGain(volumeRef.current);
      if (
        !audio.paused &&
        !audio.seeking &&
        pendingResumeSeekRef.current === null &&
        Math.abs(audio.volume - expected) > 0.005
      ) {
        applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: false });
      }
    };
    const onEnded = () => {
      pendingResumeSeekRef.current = null;
      consecutiveErrorsRef.current = 0;
      advanceToNextRef.current('ended', channelRef.current, true);
    };
    const onError = () => {
      const savedResumeTarget = pendingResumeSeekRef.current;
      pendingResumeSeekRef.current = null;
      if (!wantPlayRef.current) {
        setIsLoading(false);
        return;
      }

      const curTrack = currentTrackRef.current;
      const mediaErrCode = audio.error?.code;
      const isCodecDecodeErr =
        mediaErrCode === MediaError.MEDIA_ERR_DECODE ||
        mediaErrCode === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED;
      const vipHq = isVipRef.current && hqAudioEnabledRef.current;
      const currentTier = currentTrackMaxTierRef.current;

      // Stepped VIP runtime fallback: Dolby -> Hi-Res -> Standard AAC
      if (curTrack && vipHq && currentTier !== 'aac') {
        const failedQuality = activeQualityRef.current;
        const detected = detectedCapsRef.current ?? { flac: false, dolby: false };
        let nextTier: AudioQualityTier = 'aac';

        if (failedQuality === 'dolby' || (currentTier === 'dolby' && failedQuality !== 'hires')) {
          if (isCodecDecodeErr) {
            codecFailCountRef.current.dolby += 1;
            if (codecFailCountRef.current.dolby >= 2) {
              sessionDisabledCodecsRef.current.dolby = true;
            }
          }
          nextTier =
            detected.flac && !sessionDisabledCodecsRef.current.flac ? 'hires' : 'aac';
        } else {
          if (isCodecDecodeErr) {
            codecFailCountRef.current.flac += 1;
            if (codecFailCountRef.current.flac >= 2) {
              sessionDisabledCodecsRef.current.flac = true;
            }
          }
          nextTier = 'aac';
        }

        currentTrackMaxTierRef.current = nextTier;
        const resumeAt =
          savedResumeTarget ?? (currentTimeRef.current > 1 ? currentTimeRef.current : null);
        activeQualityRef.current = nextTier === 'aac' ? 'aac' : null;
        setActiveQuality(nextTier === 'aac' ? 'aac' : null);

        if (nextTier !== 'aac') {
          api
            .prefetchAudio(curTrack.bvid, curTrack.cid, getEffectiveCaps(), nextTier)
            .then((info) => {
              if (
                currentTrackRef.current?.id === curTrack.id &&
                currentTrackMaxTierRef.current === nextTier
              ) {
                activeQualityRef.current = info.quality;
                setActiveQuality(info.quality);
              }
            })
            .catch(() => {});
        }

        pendingResumeSeekRef.current = resumeAt;
        audio.muted = true;
        applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: true });
        audio.src = buildTrackStreamUrl(curTrack, nextTier);
        audio.load();
        audio
          .play()
          .then(() => {
            showNoticeRef.current(
              nextTier === 'hires'
                ? '杜比音轨当前设备无法解码，已回落至 Hi-Res / AAC'
                : '高阶音轨当前设备无法解码，已自动回落至标准 AAC',
              'info',
              3000,
            );
          })
          .catch(() => {});
        return;
      }

      consecutiveErrorsRef.current += 1;
      if (consecutiveErrorsRef.current <= MAX_CONSECUTIVE_ERRORS) {
        showNoticeRef.current('当前曲目无法播放，已自动切换下一首', 'info', 2500);
        advanceToNextRef.current('error', channelRef.current, true);
      } else {
        wantPlayRef.current = false;
        setIsPlaying(false);
        setIsLoading(false);
        showNoticeRef.current('连续 5 首无法播放，请检查网络或重新扫码登录', 'error', 5000);
      }
    };

    audio.addEventListener('play', onPlay);
    audio.addEventListener('playing', onPlaying);
    audio.addEventListener('seeked', onSeeked);
    audio.addEventListener('pause', onPause);
    audio.addEventListener('waiting', onWaiting);
    audio.addEventListener('timeupdate', onTimeUpdate);
    audio.addEventListener('loadedmetadata', onLoadedMetadata);
    audio.addEventListener('volumechange', onVolumeChange);
    audio.addEventListener('ended', onEnded);
    audio.addEventListener('error', onError);

    audioCleanupRef.current = () => {
      audio.pause();
      audio.removeEventListener('play', onPlay);
      audio.removeEventListener('playing', onPlaying);
      audio.removeEventListener('seeked', onSeeked);
      audio.removeEventListener('pause', onPause);
      audio.removeEventListener('waiting', onWaiting);
      audio.removeEventListener('timeupdate', onTimeUpdate);
      audio.removeEventListener('loadedmetadata', onLoadedMetadata);
      audio.removeEventListener('volumechange', onVolumeChange);
      audio.removeEventListener('ended', onEnded);
      audio.removeEventListener('error', onError);
      audio.removeAttribute('src');
      audio.load();
    };

    return audio;
  }, [applyVolumeToAudio, buildTrackStreamUrl, getEffectiveCaps]);

  const persistTrack = useCallback((track: Track | null) => {
    if (track) {
      localStorage.setItem(LS_LAST_TRACK, JSON.stringify(track));
    } else {
      localStorage.removeItem(LS_LAST_TRACK);
    }
  }, []);

  const prefetchNext = useCallback(
    async (ch: ChannelId, excludeId?: number) => {
      const seq = ++prefetchSeqRef.current;
      try {
        const candidate = await api.getNextTrack(ch, excludeId);
        if (seq !== prefetchSeqRef.current) return;
        if (!candidate) {
          nextTrackRef.current = null;
          return;
        }
        nextTrackRef.current = { channel: ch, track: candidate };
        // Warm 30-min backend audio URL cache without downloading audio bytes
        const initialTier: AudioQualityTier =
          isVipRef.current && hqAudioEnabledRef.current ? 'dolby' : 'aac';
        api
          .prefetchAudio(candidate.bvid, candidate.cid, getEffectiveCaps(), initialTier)
          .then((info) => {
            if (
              seq === prefetchSeqRef.current &&
              nextTrackRef.current?.track.id === candidate.id
            ) {
              nextTrackRef.current = {
                ...nextTrackRef.current,
                quality: info.quality,
              };
            }
          })
          .catch(() => {
            // Non-fatal: stream endpoint will resolve on demand
          });
      } catch {
        // Non-fatal
      }
    },
    [getEffectiveCaps],
  );

  const loadTrackIntoAudio = useCallback(
    (track: Track, autoPlay: boolean, knownQuality?: AudioQualityTier) => {
      let audio = audioRef.current;
      if (!audio || (autoPlay && needsRebuildRef.current)) {
        needsRebuildRef.current = false;
        audio = createAndBindAudio();
      }

      const initialTier: AudioQualityTier =
        isVipRef.current && hqAudioEnabledRef.current ? 'dolby' : 'aac';
      currentTrackMaxTierRef.current = initialTier;
      const caps = getEffectiveCaps();
      const targetSrc = buildTrackStreamUrl(track, initialTier);
      setCurrentTrack(track);
      persistTrack(track);
      pendingResumeSeekRef.current = null;
      currentTimeRef.current = 0;
      setCurrentTime(0);
      setDuration(track.duration > 0 ? track.duration : 0);
      startedTrackIdRef.current = null;

      if (knownQuality) {
        activeQualityRef.current = knownQuality;
        setActiveQuality(knownQuality);
      } else {
        activeQualityRef.current = null;
        setActiveQuality(null);
        // Query resolved quality (hits backend 30-min cache) for badge & fallback tracking
        api
          .prefetchAudio(track.bvid, track.cid, caps, initialTier)
          .then((info) => {
            if (
              currentTrackRef.current?.id === track.id &&
              currentTrackMaxTierRef.current === initialTier
            ) {
              activeQualityRef.current = info.quality;
              setActiveQuality(info.quality);
            }
          })
          .catch(() => {});
      }

      audio.muted = true;
      applyVolumeToAudio(audio, volumeRef.current, { forceNudge: true, keepMuted: true });
      audio.src = targetSrc;
      audio.load();

      if (autoPlay) {
        wantPlayRef.current = true;
        setIsLoading(true);
        const targetAudio = audio;
        targetAudio
          .play()
          .then(() => {
            if (
              audioRef.current === targetAudio &&
              !targetAudio.paused &&
              !targetAudio.seeking &&
              pendingResumeSeekRef.current === null
            ) {
              applyVolumeToAudio(targetAudio, volumeRef.current, {
                forceNudge: true,
                keepMuted: false,
              });
            }
            if (startedTrackIdRef.current !== track.id) {
              startedTrackIdRef.current = track.id;
              api.sendFeedback(track.id, 'start', 0).catch(() => {});
            }
          })
          .catch(() => {
            setIsPlaying(false);
            setIsLoading(false);
          });
      } else {
        wantPlayRef.current = false;
        pausedAtRef.current = Date.now();
        setIsPlaying(false);
        setIsLoading(false);
      }

      prefetchNext(channelRef.current, track.id);
    },
    [
      applyVolumeToAudio,
      buildTrackStreamUrl,
      createAndBindAudio,
      getEffectiveCaps,
      persistTrack,
      prefetchNext,
    ],
  );

  const advanceToNext = useCallback(
    async (
      reason: 'ended' | 'skip' | 'block' | 'error' | 'channel_switch',
      targetChannel?: ChannelId,
      autoPlay = true,
    ) => {
      const ch = targetChannel ?? channelRef.current;
      const prev = currentTrackRef.current;
      const audio = audioRef.current;
      const playedSec = Math.floor(audio?.currentTime ?? 0);

      // Report feedback for the outgoing track
      if (prev) {
        if (reason === 'ended') {
          api
            .sendFeedback(prev.id, 'complete', Math.max(playedSec, prev.duration))
            .then((res) => {
              if (prev.source === 'recommend' && res.track.source !== 'recommend') {
                onStatsMutatedRef.current?.();
                const shortTitle =
                  prev.title.length > 14 ? `${prev.title.slice(0, 14)}…` : prev.title;
                showNoticeRef.current(`已听完，「${shortTitle}」自动收入私人兆赫`, 'info', 2800);
              }
            })
            .catch(() => {});
        } else if (reason === 'skip') {
          api
            .sendFeedback(prev.id, 'skip', playedSec)
            .then(() => {
              if (prev.source === 'recommend') {
                onStatsMutatedRef.current?.();
              }
            })
            .catch(() => {});
        } else if (reason === 'block') {
          api.sendFeedback(prev.id, 'block', playedSec).catch(() => {});
        }
      }

      // Synchronous swap when 1-track lookahead matches target channel (zero-gap!)
      const buffered = nextTrackRef.current;
      if (buffered && buffered.channel === ch && buffered.track.id !== prev?.id) {
        nextTrackRef.current = null;
        loadTrackIntoAudio(buffered.track, autoPlay, buffered.quality);
        return;
      }

      nextTrackRef.current = null;
      setIsLoading(true);
      try {
        const next = await api.getNextTrack(ch, prev?.id);
        if (ch === 'discover') {
          onStatsMutatedRef.current?.();
        }
        if (!next) {
          if (audio) {
            audio.pause();
            audio.removeAttribute('src');
          }
          wantPlayRef.current = false;
          setIsPlaying(false);
          setIsLoading(false);
          setCurrentTrack(null);
          persistTrack(null);
          setCurrentTime(0);
          setDuration(0);
          return;
        }
        loadTrackIntoAudio(next, autoPlay);
      } catch (err) {
        setIsLoading(false);
        showNotice(err instanceof Error ? err.message : '获取下一首失败', 'error');
      }
    },
    [loadTrackIntoAudio, persistTrack, showNotice],
  );
  advanceToNextRef.current = advanceToNext;

  const togglePlay = useCallback(async () => {
    const existing = audioRef.current;
    if (!existing) return;

    if (!currentTrackRef.current) {
      await advanceToNext('channel_switch', channelRef.current, true);
      return;
    }

    if (existing.paused) {
      const track = currentTrackRef.current;
      const pausedForMs = pausedAtRef.current > 0 ? Date.now() - pausedAtRef.current : 0;
      const shouldRebuild = needsRebuildRef.current || pausedForMs >= LONG_PAUSE_REBUILD_MS;

      wantPlayRef.current = true;
      setIsLoading(true);

      let activeAudio = existing;
      if (shouldRebuild) {
        // Long pause or macOS sleep: rebuild a fresh HTMLAudioElement so WebKit.GPU creates a clean AVPlayer
        const savedTime =
          existing.currentTime > 0.5 ? existing.currentTime : currentTimeRef.current;
        needsRebuildRef.current = false;
        activeAudio = createAndBindAudio();
        pendingResumeSeekRef.current = savedTime > 1 ? savedTime : null;
        activeAudio.src = buildTrackStreamUrl(track, currentTrackMaxTierRef.current);
        activeAudio.load();
      } else {
        pendingResumeSeekRef.current = null;
        activeAudio.muted = true;
        applyVolumeToAudio(activeAudio, volumeRef.current, { forceNudge: true, keepMuted: true });
        if (!activeAudio.src) {
          activeAudio.src = buildTrackStreamUrl(track, currentTrackMaxTierRef.current);
        }
      }

      try {
        await activeAudio.play();
        if (
          audioRef.current === activeAudio &&
          !activeAudio.paused &&
          !activeAudio.seeking &&
          pendingResumeSeekRef.current === null
        ) {
          applyVolumeToAudio(activeAudio, volumeRef.current, {
            forceNudge: true,
            keepMuted: false,
          });
        }
        const t = currentTrackRef.current;
        if (t && startedTrackIdRef.current !== t.id) {
          startedTrackIdRef.current = t.id;
          api.sendFeedback(t.id, 'start', 0).catch(() => {});
        }
      } catch {
        setIsLoading(false);
        setIsPlaying(false);
      }
    } else {
      wantPlayRef.current = false;
      pausedAtRef.current = Date.now();
      existing.pause();
    }
  }, [advanceToNext, applyVolumeToAudio, buildTrackStreamUrl, createAndBindAudio]);

  const skipNext = useCallback(() => {
    consecutiveErrorsRef.current = 0;
    advanceToNext('skip', channelRef.current, true);
  }, [advanceToNext]);

  const toggleLike = useCallback(async () => {
    const track = currentTrackRef.current;
    if (!track) return;
    const nextLiked = !track.is_liked;
    const wasRecommend = track.source === 'recommend';
    setCurrentTrack((prev) => (prev && prev.id === track.id ? { ...prev, is_liked: nextLiked } : prev));
    try {
      const res = await api.sendFeedback(track.id, nextLiked ? 'like' : 'unlike', 0);
      setCurrentTrack(res.track);
      persistTrack(res.track);
      onStatsMutatedRef.current?.();
      if (nextLiked && wasRecommend && res.track.source !== 'recommend') {
        showNotice('已红心并自动收入私人兆赫', 'info', 2600);
      }
    } catch {
      setCurrentTrack((prev) => (prev && prev.id === track.id ? { ...prev, is_liked: !nextLiked } : prev));
    }
  }, [persistTrack, showNotice]);

  const blockCurrentTrack = useCallback(() => {
    const track = currentTrackRef.current;
    if (!track) return;

    setUndoToast({ track });
    if (undoTimerRef.current) window.clearTimeout(undoTimerRef.current);
    undoTimerRef.current = window.setTimeout(() => {
      setUndoToast(null);
    }, 4000);

    consecutiveErrorsRef.current = 0;
    advanceToNext('block', channelRef.current, true).then(() => {
      onStatsMutatedRef.current?.();
    });
  }, [advanceToNext]);

  const undoBlock = useCallback(async () => {
    if (!undoToast) return;
    const track = undoToast.track;
    setUndoToast(null);
    if (undoTimerRef.current) window.clearTimeout(undoTimerRef.current);

    try {
      const res = await api.sendFeedback(track.id, 'unblock', 0);
      loadTrackIntoAudio(res.track, true);
      onStatsMutatedRef.current?.();
      showNotice('已撤销拉黑');
    } catch {
      showNotice('撤销失败', 'error');
    }
  }, [loadTrackIntoAudio, showNotice, undoToast]);

  const blockAuthorFromToast = useCallback(async () => {
    if (!undoToast) return;
    const track = undoToast.track;
    setUndoToast(null);
    if (undoTimerRef.current) window.clearTimeout(undoTimerRef.current);

    try {
      const res = await api.blockAuthor(track.author_mid, track.author_name);
      if (nextTrackRef.current?.track.author_mid === track.author_mid) {
        nextTrackRef.current = null;
        prefetchNext(channelRef.current, currentTrackRef.current?.id);
      }
      onStatsMutatedRef.current?.();
      showNotice(`已拉黑 UP 主「${track.author_name}」（屏蔽 ${res.blocked_tracks} 首）`);
    } catch {
      showNotice('拉黑 UP 主失败', 'error');
    }
  }, [prefetchNext, showNotice, undoToast]);

  const expandPages = useCallback(async () => {
    const track = currentTrackRef.current;
    if (!track || expandingPages) return;
    setExpandingPages(true);
    try {
      const res = await api.expandTrackPages(track.id);
      onStatsMutatedRef.current?.();
      showNotice(
        res.imported > 0
          ? `已展开导入 ${res.imported} 个分 P`
          : '该稿件全部分 P 已在曲库中',
      );
    } catch (err) {
      showNotice(err instanceof Error ? err.message : '展开分 P 失败', 'error');
    } finally {
      setExpandingPages(false);
    }
  }, [expandingPages, showNotice]);

  const switchChannel = useCallback(
    (nextCh: ChannelId) => {
      if (nextCh === channelRef.current && currentTrackRef.current) return;
      channelRef.current = nextCh;
      setChannelState(nextCh);
      localStorage.setItem(LS_CHANNEL, nextCh);
      nextTrackRef.current = null;
      consecutiveErrorsRef.current = 0;
      advanceToNext('channel_switch', nextCh, true);
    },
    [advanceToNext],
  );

  const seekTo = useCallback((sec: number) => {
    const audio = audioRef.current;
    if (!audio || !Number.isFinite(sec)) return;
    const clamped = Math.max(0, sec);
    audio.currentTime = clamped;
    currentTimeRef.current = clamped;
    setCurrentTime(audio.currentTime);
  }, []);

  const setVolume = useCallback(
    (v: number) => {
      const clamped = Math.min(1, Math.max(0, v));
      volumeRef.current = clamped;
      setVolumeState(clamped);
      localStorage.setItem(LS_VOLUME, String(clamped));
      if (audioRef.current) {
        applyVolumeToAudio(audioRef.current, clamped, {
          forceNudge: false,
          keepMuted: audioRef.current.paused || pendingResumeSeekRef.current !== null,
        });
      }
    },
    [applyVolumeToAudio],
  );

  // Create & bind initial HTML5 Audio element + macOS sleep/wake watchdog
  useEffect(() => {
    const audio = createAndBindAudio();
    pausedAtRef.current = Date.now();

    // Restore last track into paused state (never auto-play on startup)
    const saved = loadStoredTrack();
    if (saved) {
      audio.src = buildTrackStreamUrl(saved, 'dolby');
      setDuration(saved.duration > 0 ? saved.duration : 0);
    }

    // Detect macOS sleep / wake via wall-clock jump (visibilitychange alone doesn't always fire for desktop widgets)
    let lastTick = Date.now();
    const wakeTimer = window.setInterval(() => {
      const now = Date.now();
      const gap = now - lastTick;
      lastTick = now;
      if (gap > 15_000) {
        needsRebuildRef.current = true;
        const cur = audioRef.current;
        if (cur && !cur.paused && pendingResumeSeekRef.current === null) {
          applyVolumeToAudio(cur, volumeRef.current, { forceNudge: true, keepMuted: false });
        }
      }
    }, 5_000);

    const onVisibilityChange = () => {
      if (document.hidden) return;
      const cur = audioRef.current;
      if (!cur) return;
      if (cur.paused) {
        if (Date.now() - pausedAtRef.current >= LONG_PAUSE_REBUILD_MS) {
          needsRebuildRef.current = true;
        }
      } else if (pendingResumeSeekRef.current === null) {
        applyVolumeToAudio(cur, volumeRef.current, { forceNudge: true, keepMuted: false });
      }
    };
    document.addEventListener('visibilitychange', onVisibilityChange);

    return () => {
      window.clearInterval(wakeTimer);
      document.removeEventListener('visibilitychange', onVisibilityChange);
      if (volumeSyncTimerRef.current) {
        window.clearTimeout(volumeSyncTimerRef.current);
        volumeSyncTimerRef.current = null;
      }
      audioCleanupRef.current?.();
      audioCleanupRef.current = null;
      audioRef.current = null;
    };
  }, [applyVolumeToAudio, buildTrackStreamUrl, createAndBindAudio]);

  // Initial load when unlocked/ready: sync persisted HQ toggle + ensure a track is primed
  useEffect(() => {
    if (!enabled) return;
    api
      .getSettings()
      .then((s) => {
        hqAudioEnabledRef.current = Boolean(s.hq_audio_enabled);
        localStorage.setItem(LS_HQ_AUDIO, String(Boolean(s.hq_audio_enabled)));
      })
      .catch(() => {})
      .finally(() => {
        const cur = currentTrackRef.current;
        const initialTier: AudioQualityTier =
          isVipRef.current && hqAudioEnabledRef.current ? 'dolby' : 'aac';
        currentTrackMaxTierRef.current = initialTier;
        if (cur) {
          const audio = audioRef.current;
          if (audio && audio.paused) {
            audio.src = buildTrackStreamUrl(cur, initialTier);
          }
          api
            .prefetchAudio(cur.bvid, cur.cid, getEffectiveCaps(), initialTier)
            .then((info) => {
              if (
                currentTrackRef.current?.id === cur.id &&
                currentTrackMaxTierRef.current === initialTier
              ) {
                activeQualityRef.current = info.quality;
                setActiveQuality(info.quality);
              }
            })
            .catch(() => {});
          prefetchNext(channelRef.current, cur.id);
        } else {
          api
            .getNextTrack(channelRef.current)
            .then((track) => {
              if (track && !currentTrackRef.current) {
                loadTrackIntoAudio(track, false);
              }
            })
            .catch(() => {});
        }
      });
  }, [buildTrackStreamUrl, enabled, getEffectiveCaps, loadTrackIntoAudio, prefetchNext]);

  // Register Media Session + HarmonyOS AVSession action handlers ONCE (via refs) to avoid per-second XPC churn
  const mediaActionsRef = useRef({ togglePlay, skipNext, seekTo, toggleLike });
  mediaActionsRef.current = { togglePlay, skipNext, seekTo, toggleLike };

  useEffect(() => {
    const unregisterHarmony = registerHarmonyControls({
      play: () => {
        if (audioRef.current?.paused) mediaActionsRef.current.togglePlay();
      },
      pause: () => {
        if (audioRef.current && !audioRef.current.paused) mediaActionsRef.current.togglePlay();
      },
      togglePlay: () => mediaActionsRef.current.togglePlay(),
      next: () => mediaActionsRef.current.skipNext(),
      seekTo: (sec: number) => {
        if (Number.isFinite(sec)) mediaActionsRef.current.seekTo(sec);
      },
      toggleLike: () => mediaActionsRef.current.toggleLike(),
    });

    if (!('mediaSession' in navigator)) return unregisterHarmony;
    const safeSetHandler = (
      action: MediaSessionAction,
      handler: MediaSessionActionHandler | null,
    ) => {
      try {
        navigator.mediaSession.setActionHandler(action, handler);
      } catch {
        // ignore unsupported action
      }
    };
    safeSetHandler('play', () => {
      if (audioRef.current?.paused) mediaActionsRef.current.togglePlay();
    });
    safeSetHandler('pause', () => {
      if (audioRef.current && !audioRef.current.paused) mediaActionsRef.current.togglePlay();
    });
    safeSetHandler('nexttrack', () => {
      mediaActionsRef.current.skipNext();
    });
    safeSetHandler('seekto', (details) => {
      if (typeof details.seekTime === 'number') {
        mediaActionsRef.current.seekTo(details.seekTime);
      }
    });
    return unregisterHarmony;
  }, []);

  // Update Media Session + HarmonyOS AVSession metadata ONLY when track or channel actually changes
  useEffect(() => {
    if (!currentTrack) return;
    const artSrc = currentTrack.cover_url
      ? `${window.location.origin}${coverUrl(currentTrack.cover_url)}`
      : '';
    const displayTitle =
      currentTrack.page_count > 1 && currentTrack.part_title
        ? `${currentTrack.title} · P${currentTrack.page_num} ${currentTrack.part_title}`
        : currentTrack.title;
    const albumName = `BiliFM · ${channelLabel(channel)}`;

    updateHarmonyMetadata({
      assetId: `${currentTrack.bvid}_${currentTrack.cid}`,
      title: displayTitle,
      artist: currentTrack.author_name,
      album: albumName,
      coverUrl: artSrc,
      durationMs: Math.round((duration || currentTrack.duration || 0) * 1000),
      isLiked: Boolean(currentTrack.is_liked),
    });

    if ('mediaSession' in navigator) {
      try {
        navigator.mediaSession.metadata = new MediaMetadata({
          title: displayTitle,
          artist: currentTrack.author_name,
          album: albumName,
          artwork: artSrc ? [{ src: artSrc, sizes: '512x512', type: 'image/jpeg' }] : [],
        });
      } catch {
        // ignore unsupported browser metadata shape
      }
    }
    lastPosSyncAtRef.current = 0;
  }, [
    channel,
    duration,
    currentTrack?.id,
    currentTrack?.bvid,
    currentTrack?.cid,
    currentTrack?.title,
    currentTrack?.author_name,
    currentTrack?.cover_url,
    currentTrack?.duration,
    currentTrack?.is_liked,
    currentTrack?.page_num,
    currentTrack?.page_count,
    currentTrack?.part_title,
  ]);

  // Update Media Session + HarmonyOS AVSession playbackState ONLY when playing state toggles
  useEffect(() => {
    updateHarmonyPlaybackState(isPlaying, currentTimeRef.current * 1000, duration * 1000);
    if (!('mediaSession' in navigator)) return;
    try {
      navigator.mediaSession.playbackState = isPlaying ? 'playing' : 'paused';
    } catch {
      // ignore
    }
    lastPosSyncAtRef.current = 0;
  }, [isPlaying, duration]);

  // Keep Media Session + HarmonyOS AVSession position state in sync (throttled to <= 1 update / 2s)
  useEffect(() => {
    if (duration <= 0 || !Number.isFinite(currentTime)) return;
    const now = Date.now();
    if (now - lastPosSyncAtRef.current < 2000 && currentTime > 1) return;
    lastPosSyncAtRef.current = now;
    const clampedPos = Math.min(currentTime, duration);
    updateHarmonyPlaybackState(isPlaying, clampedPos * 1000, duration * 1000);
    if (!('mediaSession' in navigator) || !navigator.mediaSession.setPositionState) return;
    try {
      navigator.mediaSession.setPositionState({
        duration,
        playbackRate: 1,
        position: clampedPos,
      });
    } catch {
      // ignore invalid state errors while seeking
    }
  }, [currentTime, duration, isPlaying]);

  const reloadIfEmpty = useCallback(async () => {
    if (!currentTrackRef.current) {
      const track = await api.getNextTrack(channelRef.current).catch(() => null);
      if (track) {
        loadTrackIntoAudio(track, false);
      }
    } else if (!nextTrackRef.current) {
      prefetchNext(channelRef.current, currentTrackRef.current.id);
    }
  }, [loadTrackIntoAudio, prefetchNext]);

  const refreshLookahead = useCallback(() => {
    nextTrackRef.current = null;
    if (currentTrackRef.current) {
      prefetchNext(channelRef.current, currentTrackRef.current.id);
    }
  }, [prefetchNext]);

  const setHqAudioEnabled = useCallback(
    (enabledVal: boolean) => {
      hqAudioEnabledRef.current = enabledVal;
      localStorage.setItem(LS_HQ_AUDIO, String(enabledVal));
      sessionDisabledCodecsRef.current = { flac: false, dolby: false };
      codecFailCountRef.current = { flac: 0, dolby: 0 };
      nextTrackRef.current = null;
      if (currentTrackRef.current) {
        prefetchNext(channelRef.current, currentTrackRef.current.id);
      }
    },
    [prefetchNext],
  );

  return {
    channel,
    currentTrack,
    activeQuality,
    isPlaying,
    isLoading,
    currentTime,
    duration,
    volume,
    undoToast,
    notice,
    expandingPages,
    togglePlay,
    skipNext,
    toggleLike,
    blockCurrentTrack,
    undoBlock,
    blockAuthorFromToast,
    dismissUndoToast: () => setUndoToast(null),
    expandPages,
    switchChannel,
    seekTo,
    setVolume,
    reloadIfEmpty,
    refreshLookahead,
    setHqAudioEnabled,
    showNotice,
  };
}
