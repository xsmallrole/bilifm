use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Position, RunEvent, Size, State,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use tokio::sync::watch;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::bili::api::BiliClient;
use crate::db::Database;
use crate::server::{bind_with_fallback, run_server_supervisor_with_initial, AppState};
use crate::sync::{spawn_periodic_sync, SyncManager};

const KV_DESKTOP_PREFS: &str = "desktop_window_prefs";

const NORMAL_W: f64 = 520.0;
const NORMAL_H: f64 = 240.0;
const EXPANDED_H: f64 = 540.0;
const MINI_W: f64 = 340.0;
const MINI_H: f64 = 68.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPos {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopPrefs {
    #[serde(default)]
    pub mini_mode: bool,
    /// "normal" | "top" | "desktop"
    #[serde(default = "default_layer")]
    pub window_layer: String,
    #[serde(default)]
    pub pos_normal: Option<SavedPos>,
    #[serde(default)]
    pub pos_mini: Option<SavedPos>,
}

fn default_layer() -> String {
    "normal".to_string()
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            mini_mode: false,
            window_layer: default_layer(),
            pos_normal: None,
            pos_mini: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct DesktopPrefsResponse {
    mini_mode: bool,
    window_layer: String,
}

struct DesktopState {
    db: Arc<Database>,
    prefs: Mutex<DesktopPrefs>,
    title_item: MenuItem<Wry>,
    play_item: MenuItem<Wry>,
    like_item: MenuItem<Wry>,
    mini_item: MenuItem<Wry>,
    shutdown_tx: watch::Sender<bool>,
}

impl DesktopState {
    fn save_prefs(&self, prefs: &DesktopPrefs) {
        if let Ok(raw) = serde_json::to_string(prefs) {
            let _ = self.db.kv_set(KV_DESKTOP_PREFS, &raw);
        }
    }
}

fn load_prefs(db: &Database) -> DesktopPrefs {
    db.kv_get(KV_DESKTOP_PREFS)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<DesktopPrefs>(&raw).ok())
        .unwrap_or_default()
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return "BiliFM 就绪".to_string();
    }
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

fn is_pos_visible(window: &WebviewWindow, pos: &SavedPos) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return true;
    };
    if monitors.is_empty() {
        return true;
    }
    monitors.iter().any(|m| {
        let mp = m.position();
        let ms = m.size();
        let min_x = mp.x - 160;
        let max_x = mp.x + ms.width as i32 - 40;
        let min_y = mp.y;
        let max_y = mp.y + ms.height as i32 - 40;
        pos.x >= min_x && pos.x <= max_x && pos.y >= min_y && pos.y <= max_y
    })
}

fn apply_layer(window: &WebviewWindow, layer: &str) -> Result<(), String> {
    match layer {
        "top" => {
            let _ = window.set_always_on_bottom(false);
            window.set_always_on_top(true).map_err(|e| e.to_string())?;
            let _ = window.set_visible_on_all_workspaces(true);
        }
        "desktop" => {
            let _ = window.set_always_on_top(false);
            window
                .set_always_on_bottom(true)
                .map_err(|e| e.to_string())?;
            let _ = window.set_visible_on_all_workspaces(true);
        }
        _ => {
            let _ = window.set_always_on_top(false);
            let _ = window.set_always_on_bottom(false);
            let _ = window.set_visible_on_all_workspaces(false);
        }
    }
    Ok(())
}

fn glass_effects(radius: f64) -> tauri::utils::config::WindowEffectsConfig {
    // Use battle-tested NSVisualEffectView (HudWindow) on macOS so WKWebView is never reparented,
    // keeping native frosted glass + rounded corners with 100% reliable pointer/slider interaction.
    EffectsBuilder::new()
        .effects([Effect::HudWindow, Effect::Acrylic])
        .state(EffectState::Active)
        .radius(radius)
        .build()
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[tauri::command]
fn get_desktop_prefs(state: State<'_, DesktopState>) -> DesktopPrefsResponse {
    let prefs = state.prefs.lock().expect("prefs mutex");
    DesktopPrefsResponse {
        mini_mode: prefs.mini_mode,
        window_layer: prefs.window_layer.clone(),
    }
}

#[tauri::command]
fn set_drawer_expanded(
    window: WebviewWindow,
    state: State<'_, DesktopState>,
    expanded: bool,
) -> Result<(), String> {
    let is_mini = state.prefs.lock().expect("prefs mutex").mini_mode;
    if is_mini {
        return Ok(());
    }
    let height = if expanded { EXPANDED_H } else { NORMAL_H };
    window
        .set_size(Size::Logical(LogicalSize::new(NORMAL_W, height)))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_mini_mode(
    window: WebviewWindow,
    state: State<'_, DesktopState>,
    mini: bool,
) -> Result<(), String> {
    let current_pos = window
        .outer_position()
        .ok()
        .map(|p| SavedPos { x: p.x, y: p.y });

    let target_pos = {
        let mut prefs = state.prefs.lock().expect("prefs mutex");
        if let Some(pos) = current_pos {
            if prefs.mini_mode {
                prefs.pos_mini = Some(pos);
            } else {
                prefs.pos_normal = Some(pos);
            }
        }
        prefs.mini_mode = mini;
        state.save_prefs(&prefs);
        if mini {
            prefs.pos_mini.clone()
        } else {
            prefs.pos_normal.clone()
        }
    };

    let (w, h, radius) = if mini {
        (MINI_W, MINI_H, 18.0)
    } else {
        (NORMAL_W, NORMAL_H, 22.0)
    };
    window
        .set_size(Size::Logical(LogicalSize::new(w, h)))
        .map_err(|e| e.to_string())?;
    let _ = window.set_effects(glass_effects(radius));

    if let Some(pos) = target_pos {
        if is_pos_visible(&window, &pos) {
            let _ = window.set_position(Position::Physical(PhysicalPosition::new(pos.x, pos.y)));
        }
    }

    let _ = state.mini_item.set_text(if mini {
        "切换完整卡片"
    } else {
        "迷你桌面挂件"
    });
    Ok(())
}

#[tauri::command]
fn set_window_layer(
    window: WebviewWindow,
    state: State<'_, DesktopState>,
    layer: String,
) -> Result<(), String> {
    let normalized = match layer.as_str() {
        "top" => "top",
        "desktop" => "desktop",
        _ => "normal",
    };
    apply_layer(&window, normalized)?;

    let mut prefs = state.prefs.lock().expect("prefs mutex");
    prefs.window_layer = normalized.to_string();
    state.save_prefs(&prefs);
    Ok(())
}

#[tauri::command]
fn hide_to_tray(window: WebviewWindow, state: State<'_, DesktopState>) -> Result<(), String> {
    if let Ok(pos) = window.outer_position() {
        let mut prefs = state.prefs.lock().expect("prefs mutex");
        let saved = SavedPos { x: pos.x, y: pos.y };
        if prefs.mini_mode {
            prefs.pos_mini = Some(saved);
        } else {
            prefs.pos_normal = Some(saved);
        }
        state.save_prefs(&prefs);
    }
    window.hide().map_err(|e| e.to_string())
}

#[tauri::command]
fn update_tray_state(
    state: State<'_, DesktopState>,
    title: String,
    is_playing: bool,
    is_liked: bool,
) -> Result<(), String> {
    let title_label = format!("♪ {}", truncate_chars(&title, 20));
    let _ = state.title_item.set_text(title_label);
    let _ = state
        .play_item
        .set_text(if is_playing { "暂停" } else { "播放" });
    let _ = state
        .like_item
        .set_text(if is_liked { "♥ 取消红心" } else { "♡ 红心收藏" });
    Ok(())
}

pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,bilifm=debug,bilifm_lib=debug")),
        )
        .try_init();

    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_desktop_prefs,
            set_drawer_expanded,
            set_mini_mode,
            set_window_layer,
            hide_to_tray,
            update_tray_state,
        ])
        .setup(|app| {
            // Resolve SQLite database path via Tauri app_data_dir() (cross-platform macOS/Windows)
            let db_path = if let Ok(custom) = std::env::var("BILIFM_DB_PATH") {
                PathBuf::from(custom)
            } else {
                let data_dir = app.path().app_data_dir()?;
                data_dir.join("bilifm.db")
            };

            info!("BiliFM desktop opening SQLite at {}", db_path.display());
            let db = Arc::new(
                Database::open(&db_path)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?,
            );
            let bili = BiliClient::new();
            let sync = Arc::new(SyncManager::new());

            let initial_prefs = load_prefs(&db);

            // Pre-bind embedded Axum HTTP server synchronously so we know actual_port before opening WebView
            let settings = db.get_settings().unwrap_or_default();
            let (listener, actual_port) = tauri::async_runtime::block_on(bind_with_fallback(
                settings.lan_enabled,
                settings.preferred_port,
            ))?;

            let state = AppState::new(db.clone(), bili.clone(), sync.clone());
            let (shutdown_tx, shutdown_rx) = watch::channel(false);

            {
                let db_c = db.clone();
                let bili_c = bili.clone();
                let sync_c = sync.clone();
                tauri::async_runtime::spawn(async move {
                    sync_c.ensure_buvid(&db_c, &bili_c).await;
                });
            }

            {
                let db_c = db.clone();
                tauri::async_runtime::spawn(async move {
                    spawn_periodic_sync(db_c, bili, sync);
                    if let Err(e) = run_server_supervisor_with_initial(
                        state,
                        Some((listener, actual_port, settings.lan_enabled)),
                        shutdown_rx,
                    )
                    .await
                    {
                        error!("embedded HTTP server exited with error: {e}");
                    }
                });
            }

            // Build system tray menu
            let title_item =
                MenuItem::with_id(app, "tray_title", "♪ BiliFM 就绪", false, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let play_item = MenuItem::with_id(app, "tray_play_pause", "播放", true, None::<&str>)?;
            let next_item = MenuItem::with_id(app, "tray_next", "下一首", true, None::<&str>)?;
            let like_item =
                MenuItem::with_id(app, "tray_like", "♡ 红心收藏", true, None::<&str>)?;
            let sync_item =
                MenuItem::with_id(app, "tray_sync", "立即同步历史", true, None::<&str>)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let mini_label = if initial_prefs.mini_mode {
                "切换完整卡片"
            } else {
                "迷你桌面挂件"
            };
            let mini_item = MenuItem::with_id(app, "tray_mini", mini_label, true, None::<&str>)?;
            let show_item =
                MenuItem::with_id(app, "tray_show", "显示主窗口", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "tray_quit", "彻底退出", true, None::<&str>)?;

            let tray_menu = Menu::with_items(
                app,
                &[
                    &title_item,
                    &sep1,
                    &play_item,
                    &next_item,
                    &like_item,
                    &sync_item,
                    &sep2,
                    &mini_item,
                    &show_item,
                    &quit_item,
                ],
            )?;

            app.manage(DesktopState {
                db,
                prefs: Mutex::new(initial_prefs.clone()),
                title_item,
                play_item,
                like_item,
                mini_item,
                shutdown_tx,
            });

            let mut tray_builder = TrayIconBuilder::with_id("bilifm-tray")
                .menu(&tray_menu)
                .tooltip("BiliFM 音乐电台")
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "tray_play_pause" => {
                        let _ = app.emit("tray://toggle-play", ());
                    }
                    "tray_next" => {
                        let _ = app.emit("tray://next", ());
                    }
                    "tray_like" => {
                        let _ = app.emit("tray://toggle-like", ());
                    }
                    "tray_sync" => {
                        let _ = app.emit("tray://sync", ());
                    }
                    "tray_mini" => {
                        show_main_window(app);
                        let _ = app.emit("tray://toggle-mini", ());
                    }
                    "tray_show" => {
                        show_main_window(app);
                    }
                    "tray_quit" => {
                        if let (Some(win), Some(ds)) = (
                            app.get_webview_window("main"),
                            app.try_state::<DesktopState>(),
                        ) {
                            if let Ok(pos) = win.outer_position() {
                                let mut prefs = ds.prefs.lock().expect("prefs mutex");
                                let saved = SavedPos { x: pos.x, y: pos.y };
                                if prefs.mini_mode {
                                    prefs.pos_mini = Some(saved);
                                } else {
                                    prefs.pos_normal = Some(saved);
                                }
                                ds.save_prefs(&prefs);
                            }
                            let _ = ds.shutdown_tx.send(true);
                        }
                        app.exit(0);
                    }
                    _ => {}
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;

            // Create frameless window with restored mode, size, position, and layer
            let target_url: url::Url = format!("http://127.0.0.1:{actual_port}")
                .parse()
                .expect("valid local server URL");

            let (init_w, init_h, init_radius) = if initial_prefs.mini_mode {
                (MINI_W, MINI_H, 18.0)
            } else {
                (NORMAL_W, NORMAL_H, 22.0)
            };

            let main_window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::External(target_url))
                    .title("BiliFM")
                    .inner_size(init_w, init_h)
                    .decorations(false)
                    .transparent(true)
                    .shadow(true)
                    .effects(glass_effects(init_radius))
                    .resizable(false)
                    .center()
                    .build()?;

            let saved_pos = if initial_prefs.mini_mode {
                initial_prefs.pos_mini.as_ref()
            } else {
                initial_prefs.pos_normal.as_ref()
            };
            if let Some(pos) = saved_pos {
                if is_pos_visible(&main_window, pos) {
                    let _ = main_window
                        .set_position(Position::Physical(PhysicalPosition::new(pos.x, pos.y)));
                }
            }
            let _ = apply_layer(&main_window, &initial_prefs.window_layer);

            // Intercept close -> hide to tray; persist window position when window loses focus
            let win_clone = main_window.clone();
            let app_handle = app.handle().clone();
            main_window.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    if let Some(ds) = app_handle.try_state::<DesktopState>() {
                        if let Ok(pos) = win_clone.outer_position() {
                            let mut prefs = ds.prefs.lock().expect("prefs mutex");
                            let saved = SavedPos { x: pos.x, y: pos.y };
                            if prefs.mini_mode {
                                prefs.pos_mini = Some(saved);
                            } else {
                                prefs.pos_normal = Some(saved);
                            }
                            ds.save_prefs(&prefs);
                        }
                    }
                    let _ = win_clone.hide();
                }
                WindowEvent::Focused(false) => {
                    if let Some(ds) = app_handle.try_state::<DesktopState>() {
                        if let Ok(pos) = win_clone.outer_position() {
                            let mut prefs = ds.prefs.lock().expect("prefs mutex");
                            let saved = SavedPos { x: pos.x, y: pos.y };
                            if prefs.mini_mode {
                                prefs.pos_mini = Some(saved);
                            } else {
                                prefs.pos_normal = Some(saved);
                            }
                            ds.save_prefs(&prefs);
                        }
                    }
                }
                _ => {}
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building BiliFM desktop application");

    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen {
            has_visible_windows,
            ..
        } = event
        {
            if !has_visible_windows {
                show_main_window(app_handle);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
}
