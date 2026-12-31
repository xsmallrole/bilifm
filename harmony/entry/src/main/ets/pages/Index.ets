import { webview } from '@kit.ArkWeb';
import { common, Want } from '@kit.AbilityKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import bilifmNative from 'libbilifm_ohos.so';
import { MediaSessionController } from '../media/MediaSessionController';

const LOG_DOMAIN: number = 0x3200;
const LOG_TAG: string = 'BiliFMIndex';

class BiliFmJsBridge {
  private media: MediaSessionController;
  private openUrlHandler: (url: string) => void;

  constructor(media: MediaSessionController, openUrlHandler: (url: string) => void) {
    this.media = media;
    this.openUrlHandler = openUrlHandler;
  }

  updateMetadata(payloadJson: string): void {
    this.media.updateMetadata(payloadJson);
  }

  updatePlaybackState(isPlaying: boolean, positionMs: number, durationMs: number): void {
    this.media.updatePlaybackState(isPlaying, positionMs, durationMs);
  }

  openExternalUrl(url: string): void {
    this.openUrlHandler(url);
  }
}

@Entry
@Component
struct Index {
  @StorageProp('bilifmServerPort') serverPort: number = 0;
  @StorageProp('bilifmServerError') serverError: string = '';
  @State webLoading: boolean = true;

  private webController: webview.WebviewController = new webview.WebviewController();
  private mediaController: MediaSessionController = new MediaSessionController();
  private jsBridge: BiliFmJsBridge = new BiliFmJsBridge(
    this.mediaController,
    (url: string) => {
      this.openExternalUrl(url);
    }
  );

  private getAbilityContext(): common.UIAbilityContext | null {
    const hostContext = this.getUIContext().getHostContext();
    if (hostContext) {
      return hostContext as common.UIAbilityContext;
    }
    return null;
  }

  private runPlayerJs(expr: string): void {
    try {
      this.webController.runJavaScript(expr).catch((err: BusinessError) => {
        hilog.debug(LOG_DOMAIN, LOG_TAG, 'runJavaScript warning: %{public}s', err.message);
      });
    } catch (err) {
      hilog.debug(LOG_DOMAIN, LOG_TAG, 'runJavaScript exception: %{public}s', String(err));
    }
  }

  private isLocalServerUrl(url: string): boolean {
    return url.startsWith('http://127.0.0.1:') || url.startsWith('http://localhost:');
  }

  private openExternalUrl(url: string): void {
    if (!url || (!url.startsWith('http://') && !url.startsWith('https://'))) {
      return;
    }
    const ctx: common.UIAbilityContext | null = this.getAbilityContext();
    if (ctx === null) {
      return;
    }
    const want: Want = {
      action: 'ohos.want.action.viewData',
      entities: ['entity.system.browsable'],
      uri: url
    };
    ctx.startAbility(want).catch((err: BusinessError) => {
      hilog.warn(
        LOG_DOMAIN,
        LOG_TAG,
        'Failed to open external URL %{public}s: %{public}d %{public}s',
        url,
        err.code,
        err.message
      );
    });
  }

  private retryStartServer(): void {
    const ctx: common.UIAbilityContext | null = this.getAbilityContext();
    if (ctx === null) {
      return;
    }
    const dbPath: string = `${ctx.filesDir}/bilifm.db`;
    try {
      const port: number = bilifmNative.startServer(dbPath);
      AppStorage.setOrCreate<number>('bilifmServerPort', port);
      AppStorage.setOrCreate<string>('bilifmServerError', '');
    } catch (err) {
      const message: string = err instanceof Error ? err.message : String(err);
      AppStorage.setOrCreate<string>('bilifmServerError', message);
    }
  }

  aboutToAppear(): void {
    const ctx: common.UIAbilityContext | null = this.getAbilityContext();
    if (ctx !== null) {
      this.mediaController.init(ctx, {
        onPlay: () => {
          this.runPlayerJs('window.__bilifmHarmonyControl && window.__bilifmHarmonyControl.play()');
        },
        onPause: () => {
          this.runPlayerJs('window.__bilifmHarmonyControl && window.__bilifmHarmonyControl.pause()');
        },
        onNext: () => {
          this.runPlayerJs('window.__bilifmHarmonyControl && window.__bilifmHarmonyControl.next()');
        },
        onSeek: (seconds: number) => {
          const safeSec: number = Number.isFinite(seconds) ? Math.max(0, seconds) : 0;
          this.runPlayerJs(
            `window.__bilifmHarmonyControl && window.__bilifmHarmonyControl.seekTo(${safeSec})`
          );
        }
      });
    }
  }

  aboutToDisappear(): void {
    this.mediaController.destroy();
  }

  onBackPress(): boolean {
    try {
      if (this.serverPort > 0 && this.webController.accessBackward()) {
        this.webController.backward();
        return true;
      }
    } catch {
      // ignore if WebView not attached
    }
    return false;
  }

  build() {
    Stack() {
      if (this.serverPort > 0) {
        Web({
          src: `http://127.0.0.1:${this.serverPort}/`,
          controller: this.webController
        })
          .width('100%')
          .height('100%')
          .backgroundColor('#0F172A')
          .javaScriptAccess(true)
          .domStorageAccess(true)
          .databaseAccess(true)
          .onlineImageAccess(true)
          .mixedMode(MixedMode.All)
          .mediaPlayGestureAccess(false)
          .multiWindowAccess(true)
          .javaScriptProxy({
            object: this.jsBridge,
            name: 'bilifmHarmony',
            methodList: ['updateMetadata', 'updatePlaybackState', 'openExternalUrl'],
            controller: this.webController
          })
          .onPageEnd(() => {
            this.webLoading = false;
          })
          .onLoadIntercept((event) => {
            const url: string = event.data.getRequestUrl();
            if (
              (url.startsWith('http://') || url.startsWith('https://')) &&
              !this.isLocalServerUrl(url)
            ) {
              this.openExternalUrl(url);
              return true;
            }
            return false;
          })
          .onWindowNew((event) => {
            const url: string = event.targetUrl;
            if (url && !this.isLocalServerUrl(url)) {
              this.openExternalUrl(url);
            }
            event.handler.setWebController(null);
          })

        if (this.webLoading) {
          Column({ space: 12 }) {
            LoadingProgress()
              .width(36)
              .height(36)
              .color('#34D399')
            Text('正在启动 BiliFM 电台…')
              .fontSize(14)
              .fontColor('#CBD5E1')
          }
          .width('100%')
          .height('100%')
          .justifyContent(FlexAlign.Center)
          .backgroundColor('#0F172A')
        }
      } else {
        Column({ space: 16 }) {
          Text('BiliFM 本地引擎启动失败')
            .fontSize(18)
            .fontWeight(FontWeight.Medium)
            .fontColor('#F8FAFC')
          if (this.serverError.length > 0) {
            Text(this.serverError)
              .fontSize(13)
              .fontColor('#94A3B8')
              .textAlign(TextAlign.Center)
              .padding({ left: 24, right: 24 })
          }
          Button('重试启动')
            .backgroundColor('#10B981')
            .fontColor('#FFFFFF')
            .onClick(() => {
              this.retryStartServer();
            })
        }
        .width('100%')
        .height('100%')
        .justifyContent(FlexAlign.Center)
        .backgroundColor('#0F172A')
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#0F172A')
  }
}
