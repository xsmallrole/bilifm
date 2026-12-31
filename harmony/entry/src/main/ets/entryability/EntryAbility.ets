import { AbilityConstant, UIAbility, Want } from '@kit.AbilityKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { window } from '@kit.ArkUI';
import { hilog } from '@kit.PerformanceAnalysisKit';
import bilifmNative from 'libbilifm_ohos.so';

const LOG_DOMAIN: number = 0x3200;
const LOG_TAG: string = 'BiliFMAbility';

export default class EntryAbility extends UIAbility {
  private startEmbeddedServer(): void {
    const dbPath: string = `${this.context.filesDir}/bilifm.db`;
    try {
      const port: number = bilifmNative.startServer(dbPath);
      hilog.info(LOG_DOMAIN, LOG_TAG, 'BiliFM embedded server ready on port %{public}d', port);
      AppStorage.setOrCreate<number>('bilifmServerPort', port);
      AppStorage.setOrCreate<string>('bilifmServerError', '');
    } catch (err) {
      const message: string = err instanceof Error ? err.message : String(err);
      hilog.error(LOG_DOMAIN, LOG_TAG, 'Failed to start BiliFM server: %{public}s', message);
      AppStorage.setOrCreate<number>('bilifmServerPort', 0);
      AppStorage.setOrCreate<string>('bilifmServerError', message);
    }
  }

  onCreate(_want: Want, _launchParam: AbilityConstant.LaunchParam): void {
    hilog.info(LOG_DOMAIN, LOG_TAG, 'EntryAbility onCreate');
    this.startEmbeddedServer();
  }

  onDestroy(): void {
    hilog.info(LOG_DOMAIN, LOG_TAG, 'EntryAbility onDestroy');
    try {
      bilifmNative.stopServer();
    } catch (err) {
      const message: string = err instanceof Error ? err.message : String(err);
      hilog.warn(LOG_DOMAIN, LOG_TAG, 'stopServer warning: %{public}s', message);
    }
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    hilog.info(LOG_DOMAIN, LOG_TAG, 'EntryAbility onWindowStageCreate');

    windowStage.loadContent('pages/Index', (err: BusinessError) => {
      if (err && err.code) {
        hilog.error(
          LOG_DOMAIN,
          LOG_TAG,
          'Failed to load Index page. Code: %{public}d, message: %{public}s',
          err.code,
          err.message
        );
        return;
      }
      hilog.info(LOG_DOMAIN, LOG_TAG, 'Index page loaded');
    });

    windowStage.getMainWindow()
      .then((mainWindow: window.Window) => {
        const barProps: window.SystemBarProperties = {
          statusBarColor: '#0F172A',
          statusBarContentColor: '#FFFFFF',
          navigationBarColor: '#0F172A',
          navigationBarContentColor: '#FFFFFF'
        };
        mainWindow.setWindowSystemBarProperties(barProps).catch((barErr: BusinessError) => {
          hilog.debug(
            LOG_DOMAIN,
            LOG_TAG,
            'setWindowSystemBarProperties skipped: %{public}d %{public}s',
            barErr.code,
            barErr.message
          );
        });
      })
      .catch((winErr: BusinessError) => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'getMainWindow failed: %{public}s', winErr.message);
      });
  }

  onWindowStageDestroy(): void {
    hilog.info(LOG_DOMAIN, LOG_TAG, 'EntryAbility onWindowStageDestroy');
  }

  onForeground(): void {
    const port: number = AppStorage.get<number>('bilifmServerPort') ?? 0;
    if (port <= 0) {
      this.startEmbeddedServer();
    }
  }

  onBackground(): void {
    hilog.info(LOG_DOMAIN, LOG_TAG, 'EntryAbility onBackground');
  }
}
