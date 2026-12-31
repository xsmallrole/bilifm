import { avSession } from '@kit.AVSessionKit';
import { backgroundTaskManager } from '@kit.BackgroundTasksKit';
import { common, wantAgent, WantAgent } from '@kit.AbilityKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { hilog } from '@kit.PerformanceAnalysisKit';

const LOG_DOMAIN: number = 0x3200;
const LOG_TAG: string = 'BiliFMMedia';

export interface MediaControlCallbacks {
  onPlay: () => void;
  onPause: () => void;
  onNext: () => void;
  onSeek: (seconds: number) => void;
}

interface ParsedMetadata {
  assetId?: string;
  title?: string;
  artist?: string;
  album?: string;
  coverUrl?: string;
  durationMs?: number;
  isLiked?: boolean;
}

export class MediaSessionController {
  private context: common.UIAbilityContext | null = null;
  private session: avSession.AVSession | null = null;
  private bgRunning: boolean = false;
  private stopBgTimer: number = -1;
  private lastLiked: boolean = false;

  async init(context: common.UIAbilityContext, callbacks: MediaControlCallbacks): Promise<void> {
    this.context = context;
    if (this.session !== null) {
      return;
    }

    try {
      const created: avSession.AVSession = await avSession.createAVSession(context, 'BiliFM', 'audio');
      this.session = created;

      created.on('play', () => {
        callbacks.onPlay();
      });
      created.on('pause', () => {
        callbacks.onPause();
      });
      created.on('playNext', () => {
        callbacks.onNext();
      });
      created.on('seek', (timeMs: number) => {
        callbacks.onSeek(Math.max(0, timeMs / 1000));
      });

      await created.activate();
      hilog.info(LOG_DOMAIN, LOG_TAG, 'AVSession created and activated');
    } catch (err) {
      const bizErr = err as BusinessError;
      hilog.warn(
        LOG_DOMAIN,
        LOG_TAG,
        'AVSession init failed: %{public}d %{public}s',
        bizErr.code ?? -1,
        bizErr.message ?? String(err)
      );
    }
  }

  updateMetadata(payloadJson: string): void {
    if (this.session === null) {
      return;
    }
    try {
      const parsed: ParsedMetadata = JSON.parse(payloadJson) as ParsedMetadata;
      this.lastLiked = Boolean(parsed.isLiked);
      const metadata: avSession.AVMetadata = {
        assetId: parsed.assetId && parsed.assetId.length > 0 ? parsed.assetId : 'bilifm-track',
        title: parsed.title ?? 'BiliFM',
        artist: parsed.artist ?? '',
        album: parsed.album ?? 'BiliFM',
        duration: typeof parsed.durationMs === 'number' && parsed.durationMs > 0 ? parsed.durationMs : undefined,
        mediaImage: parsed.coverUrl && parsed.coverUrl.length > 0 ? parsed.coverUrl : undefined
      };
      this.session.setAVMetadata(metadata).catch((err: BusinessError) => {
        hilog.debug(LOG_DOMAIN, LOG_TAG, 'setAVMetadata error: %{public}s', err.message);
      });
    } catch (err) {
      hilog.warn(LOG_DOMAIN, LOG_TAG, 'updateMetadata parse failed: %{public}s', String(err));
    }
  }

  updatePlaybackState(isPlaying: boolean, positionMs: number, durationMs: number): void {
    if (isPlaying) {
      this.cancelPendingStopBg();
      this.startBackgroundTask();
    } else {
      this.scheduleStopBackgroundTask();
    }

    if (this.session === null) {
      return;
    }

    const playbackState: avSession.AVPlaybackState = {
      state: isPlaying
        ? avSession.PlaybackState.PLAYBACK_STATE_PLAY
        : avSession.PlaybackState.PLAYBACK_STATE_PAUSE,
      speed: isPlaying ? 1.0 : 0.0,
      position: {
        elapsedTime: Math.max(0, Math.round(positionMs)),
        updateTime: Date.now()
      },
      duration: durationMs > 0 ? Math.round(durationMs) : undefined,
      isFavorite: this.lastLiked
    };

    this.session.setAVPlaybackState(playbackState).catch((err: BusinessError) => {
      hilog.debug(LOG_DOMAIN, LOG_TAG, 'setAVPlaybackState error: %{public}s', err.message);
    });
  }

  private cancelPendingStopBg(): void {
    if (this.stopBgTimer !== -1) {
      clearTimeout(this.stopBgTimer);
      this.stopBgTimer = -1;
    }
  }

  private scheduleStopBackgroundTask(): void {
    this.cancelPendingStopBg();
    if (!this.bgRunning) {
      return;
    }
    this.stopBgTimer = setTimeout(() => {
      this.stopBgTimer = -1;
      this.stopBackgroundTask();
    }, 30000);
  }

  private startBackgroundTask(): void {
    if (this.bgRunning || this.context === null) {
      return;
    }
    const ctx: common.UIAbilityContext = this.context;
    const bundleName: string = ctx.abilityInfo.bundleName;
    const abilityName: string = ctx.abilityInfo.name;

    const wantAgentInfo: wantAgent.WantAgentInfo = {
      wants: [
        {
          bundleName: bundleName,
          abilityName: abilityName
        }
      ],
      actionType: wantAgent.OperationType.START_ABILITY,
      requestCode: 0,
      actionFlags: [wantAgent.WantAgentFlags.UPDATE_PRESENT_FLAG]
    };

    wantAgent.getWantAgent(wantAgentInfo)
      .then((agent: WantAgent) => {
        backgroundTaskManager.startBackgroundRunning(
          ctx,
          backgroundTaskManager.BackgroundMode.AUDIO_PLAYBACK,
          agent
        ).then(() => {
          this.bgRunning = true;
          hilog.info(LOG_DOMAIN, LOG_TAG, 'AUDIO_PLAYBACK background running started');
        }).catch((err: BusinessError) => {
          hilog.warn(
            LOG_DOMAIN,
            LOG_TAG,
            'startBackgroundRunning failed: %{public}d %{public}s',
            err.code,
            err.message
          );
        });
      })
      .catch((err: BusinessError) => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'getWantAgent failed: %{public}s', err.message);
      });
  }

  private stopBackgroundTask(): void {
    if (!this.bgRunning || this.context === null) {
      return;
    }
    this.bgRunning = false;
    backgroundTaskManager.stopBackgroundRunning(this.context).catch((err: BusinessError) => {
      hilog.debug(LOG_DOMAIN, LOG_TAG, 'stopBackgroundRunning error: %{public}s', err.message);
    });
  }

  async destroy(): Promise<void> {
    this.cancelPendingStopBg();
    this.stopBackgroundTask();
    if (this.session !== null) {
      const target: avSession.AVSession = this.session;
      this.session = null;
      try {
        await target.deactivate();
        await target.destroy();
      } catch (err) {
        hilog.debug(LOG_DOMAIN, LOG_TAG, 'AVSession destroy warning: %{public}s', String(err));
      }
    }
  }
}
