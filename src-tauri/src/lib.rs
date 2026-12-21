mod config;
mod solar;

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconEvent};
use tauri::{
    Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindowBuilder, WindowEvent,
};
#[cfg(desktop)]
use tauri_plugin_autostart::ManagerExt;

use config::{apply_installer_autostart, load_config, Config};

const NOTIFICATION_MIN_WIDTH: u32 = 240;
const NOTIFICATION_MAX_WIDTH: u32 = 350;
const NOTIFICATION_MIN_HEIGHT: u32 = 80;
const NOTIFICATION_MAX_HEIGHT: u32 = 260;
const ATHKAR_NOTIFICATION_MIN_WIDTH: u32 = 180;
const ATHKAR_NOTIFICATION_MAX_WIDTH: u32 = 280;
const ATHKAR_NOTIFICATION_MIN_HEIGHT: u32 = 56;
const ATHKAR_NOTIFICATION_MAX_HEIGHT: u32 = 88;

#[derive(Clone)]
struct AppState {
    config: Arc<RwLock<Config>>,
    snoozed_until: Arc<RwLock<Option<Instant>>>,
    dismiss_requested: Arc<AtomicBool>,
    athkar_active_mode: Arc<RwLock<String>>,
    last_athkar_event: Arc<RwLock<Option<String>>>,
    next_text_index: Arc<RwLock<usize>>,
}

fn open_configured_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        let _ = app.emit("window-shown", label.to_string());
        return;
    }

    let window_config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == label)
        .cloned();

    if let Some(window_config) = window_config {
        if let Ok(window) = WebviewWindowBuilder::from_config(app, &window_config).and_then(|builder| builder.build()) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            let _ = app.emit("window-shown", label.to_string());
        }
    }
}

fn notification_origin(
    position: &str,
    monitor: &tauri::Monitor,
    width: i32,
    height: i32,
) -> (i32, i32) {
    let size = monitor.size();
    let base = monitor.position();
    let margin = 24_i32;

    let x = match position {
        "top_left" | "middle_left" | "bottom_left" => base.x + margin,
        "top_center" | "middle_center" | "bottom_center" => {
            base.x + (size.width as i32 - width) / 2
        }
        _ => base.x + size.width as i32 - width - margin,
    };
    let y = match position {
        "top_left" | "top_center" | "top_right" => base.y + margin,
        "middle_left" | "middle_center" | "middle_right" => {
            base.y + (size.height as i32 - height) / 2
        }
        _ => base.y + size.height as i32 - height - margin,
    };

    let min_x = base.x + margin;
    let min_y = base.y + margin;
    let max_x = (base.x + size.width as i32 - width - margin).max(min_x);
    let max_y = (base.y + size.height as i32 - height - margin).max(min_y);

    (x.max(min_x).min(max_x), y.max(min_y).min(max_y))
}

fn hide_notification_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("notification") {
        let _ = window.hide();
    }
}

fn hide_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.hide();
        let _ = app.emit("window-hidden", label.to_string());
    }
}

fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn athkar_position(position: &str) -> String {
    if let Some(suffix) = position.strip_prefix("top_") {
        format!("bottom_{suffix}")
    } else if let Some(suffix) = position.strip_prefix("bottom_") {
        format!("top_{suffix}")
    } else {
        format!("top_{}", position.strip_prefix("middle_").unwrap_or("center"))
    }
}

fn hide_athkar_notification_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("athkar_notification") {
        let _ = window.hide();
    }
}

fn show_athkar_notification_window<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &AppState,
    mode: &str,
    at_ms: i64,
) {
    let config = match state.config.read() {
        Ok(config) => config,
        Err(_) => return,
    };
    if !config.athkar_notifications_enabled {
        return;
    }
    let theme = config.theme.clone();
    let language = config.language.clone();
    let position = athkar_position(&config.position);
    drop(config);

    if let Ok(mut active_mode) = state.athkar_active_mode.write() {
        *active_mode = mode.to_string();
    }

    let Some(window) = app.get_webview_window("athkar_notification") else {
        return;
    };

    let _ = window.set_focusable(false);
    let _ = window.set_size(PhysicalSize::new(260, 64));
    if let Ok(Some(monitor)) = window.current_monitor() {
        let (x, y) = notification_origin(&position, &monitor, 260, 64);
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }

    let _ = app.emit(
        "show-athkar-notification",
        json!({
            "mode": mode,
            "theme": theme,
            "language": language,
            "at_ms": at_ms,
            "key": format!("{}:{}", mode, at_ms),
        }),
    );
    let _ = window.show();
}

fn open_athkar_list_window<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &AppState,
    mode: &str,
) {
    let mode = if mode == "evening" { "evening" } else { "morning" };
    if let Ok(mut active_mode) = state.athkar_active_mode.write() {
        *active_mode = mode.to_string();
    }
    hide_athkar_notification_window(app);

    let (theme, language, key) = match state.config.read() {
        Ok(config) => {
            let event = solar::last_event(
                unix_now_ms(),
                mode,
                config.athkar_location.latitude,
                config.athkar_location.longitude,
            );
            (
                config.theme.clone(),
                config.language.clone(),
                format!("{}:{}", mode, event.at_ms),
            )
        }
        Err(_) => ("dark".to_string(), "en".to_string(), format!("{}:0", mode)),
    };

    open_configured_window(app, "athkar");
    let _ = app.emit(
        "show-athkar-window",
        json!({ "mode": mode, "theme": theme, "language": language, "key": key }),
    );
}

fn sync_autostart<R: tauri::Runtime>(app: &tauri::AppHandle<R>, enabled: bool) {
    #[cfg(desktop)]
    {
        let manager = app.autolaunch();
        let current = manager.is_enabled().unwrap_or(false);
        if current != enabled {
            let result = if enabled {
                manager.enable()
            } else {
                manager.disable()
            };
            if let Err(error) = result {
                eprintln!("autostart sync failed: {error}");
            }
        }
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, enabled);
    }
}

fn hide_main_and_pool<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    for label in ["main", "pool"] {
        hide_window(app, label);
    }
}

fn show_notification_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>, state: &AppState) {
    let config = match state.config.read() {
        Ok(config) => config,
        Err(_) => return,
    };
    if config.texts.is_empty() {
        return;
    }

    let text = {
        let mut index = match state.next_text_index.write() {
            Ok(index) => index,
            Err(_) => return,
        };
        if *index >= config.texts.len() {
            *index = 0;
        }
        let text = config.texts[*index].clone();
        *index = (*index + 1) % config.texts.len();
        text
    };
    let duration_ms = config.display_seconds * 1000;
    let language = config.language.clone();
    let position = config.position.clone();
    let theme = config.theme.clone();
    drop(config);

    let window = match app.get_webview_window("notification") {
        Some(window) => window,
        None => return,
    };

    let _ = window.set_focusable(false);

    if let Ok(Some(monitor)) = window.current_monitor() {
        let (x, y) = notification_origin(
            &position,
            &monitor,
            NOTIFICATION_MAX_WIDTH as i32,
            NOTIFICATION_MIN_HEIGHT as i32,
        );
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }

    let _ = app.emit(
        "show-notification",
        json!({ "text": text, "duration_ms": duration_ms, "language": language, "theme": theme }),
    );
    let _ = window.show();
}

fn start_timer<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: AppState) {
    thread::spawn(move || {
        let mut next_due = Instant::now();
        let mut hide_at: Option<Instant> = None;
        loop {
            thread::sleep(Duration::from_millis(100));
            let now = Instant::now();

            {
                let mut snoozed = state.snoozed_until.write().unwrap();
                if let Some(until) = *snoozed {
                    if now < until {
                        if hide_at.take().is_some() {
                            hide_notification_window(&app);
                            state.dismiss_requested.store(false, Ordering::SeqCst);
                        }
                        continue;
                    }
                    *snoozed = None;
                }
            }

            if let Some(until) = hide_at {
                if state.dismiss_requested.load(Ordering::SeqCst) || now >= until {
                    hide_notification_window(&app);
                    hide_at = None;
                    state.dismiss_requested.store(false, Ordering::SeqCst);
                }
            }

            if now < next_due {
                continue;
            }

            let (interval, display) = {
                let config = state.config.read().unwrap();
                (
                    Duration::from_secs(config.interval_minutes * 60),
                    Duration::from_secs(config.display_seconds),
                )
            };
            next_due = now + interval;
            state.dismiss_requested.store(false, Ordering::SeqCst);

            if hide_at.take().is_some() {
                hide_notification_window(&app);
            }

            show_notification_window(&app, &state);
            hide_at = Some(now + display);
        }
    });
}

fn start_athkar_scheduler<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: AppState) {
    thread::spawn(move || {
        let initial = {
            let config = state.config.read().unwrap();
            let now = unix_now_ms().saturating_sub(60_000);
            solar::schedule(
                now,
                config.athkar_location.latitude,
                config.athkar_location.longitude,
            )
        };
        let mut next_morning = initial.morning;
        let mut next_evening = initial.evening;

        loop {
            thread::sleep(Duration::from_millis(250));
            let now = unix_now_ms();
            let (latitude, longitude) = {
                let config = state.config.read().unwrap();
                (
                    config.athkar_location.latitude,
                    config.athkar_location.longitude,
                )
            };
            let fresh = solar::schedule(now.saturating_sub(60_000), latitude, longitude);
            if next_morning.at_ms > fresh.morning.at_ms {
                next_morning = fresh.morning.clone();
            }
            if next_evening.at_ms > fresh.evening.at_ms {
                next_evening = fresh.evening.clone();
            }

            for event in [next_morning.clone(), next_evening.clone()] {
                if now < event.at_ms {
                    continue;
                }

                let key = format!("{}:{}", event.mode, event.at_ms);
                let should_fire = match state.last_athkar_event.read() {
                    Ok(last) => last.as_deref() != Some(key.as_str()),
                    Err(_) => false,
                };

                if should_fire {
                    if let Ok(mut last) = state.last_athkar_event.write() {
                        *last = Some(key.clone());
                    }
                    let _ = app.emit(
                        "athkar-period",
                        json!({
                            "mode": event.mode,
                            "at_ms": event.at_ms,
                            "key": key,
                            "approximate": event.approximate,
                        }),
                    );
                    show_athkar_notification_window(&app, &state, &event.mode, event.at_ms);
                }

                let future = solar::schedule(now.saturating_sub(60_000), latitude, longitude);
                if event.mode == "morning" {
                    next_morning = future.morning;
                } else {
                    next_evening = future.evening;
                }
            }
        }
    });
}

fn asset_json<R: tauri::Runtime>(app: &tauri::AppHandle<R>, path: &str) -> Value {
    app.asset_resolver()
        .get(path.to_string())
        .and_then(|asset| serde_json::from_slice(&asset.bytes).ok())
        .unwrap_or_default()
}

fn locale_json<R: tauri::Runtime>(app: &tauri::AppHandle<R>, language: &str) -> Value {
    let manifest = asset_json(app, "locales/index.json");
    let file = manifest
        .get("languages")
        .and_then(|value| value.as_array())
        .and_then(|languages| {
            languages.iter().find(|entry| {
                entry.get("code").and_then(|code| code.as_str()) == Some(language)
            })
        })
        .and_then(|entry| entry.get("file").and_then(|file| file.as_str()))
        .unwrap_or("en.json");
    asset_json(app, &format!("locales/{}", file))
}

fn locale_text(locale: &Value, key: &str) -> String {
    let mut value = locale;
    for part in key.split('.') {
        match value.get(part) {
            Some(next) => value = next,
            None => return key.to_string(),
        }
    }
    value.as_str().unwrap_or(key).to_string()
}

fn build_tray_menu<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    language: &str,
) -> tauri::Result<Menu<R>> {
    let locale = locale_json(app, language);
    let settings_item = MenuItem::with_id(
        app,
        "settings",
        locale_text(&locale, "tray.settings"),
        true,
        None::<&str>,
    )?;
    let pool_item = MenuItem::with_id(
        app,
        "pool",
        locale_text(&locale, "actions.managePool"),
        true,
        None::<&str>,
    )?;
    let snooze_15_item = MenuItem::with_id(
        app,
        "snooze_15",
        locale_text(&locale, "tray.snooze15"),
        true,
        None::<&str>,
    )?;
    let snooze_60_item = MenuItem::with_id(
        app,
        "snooze_60",
        locale_text(&locale, "tray.snooze60"),
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(
        app,
        "quit",
        locale_text(&locale, "actions.quit"),
        true,
        None::<&str>,
    )?;

    Menu::with_items(
        app,
        &[
            &settings_item,
            &pool_item,
            &snooze_15_item,
            &snooze_60_item,
            &quit_item,
        ],
    )
}

fn refresh_tray<R: tauri::Runtime>(app: &tauri::AppHandle<R>, language: &str) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        if let Ok(menu) = build_tray_menu(app, language) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

fn setup_tray<R: tauri::Runtime>(app: &tauri::AppHandle<R>, language: &str) -> tauri::Result<()> {
    let menu = build_tray_menu(app, language)?;
    let icon = app.default_window_icon().cloned().unwrap();

    tauri::tray::TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                open_configured_window(tray.app_handle(), "main");
            }
        })
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "settings" => open_configured_window(app, "main"),
            "pool" => open_configured_window(app, "pool"),
            "snooze_15" => {
                let state = app.state::<AppState>();
                let mut snoozed = state.snoozed_until.write().unwrap();
                *snoozed = Some(Instant::now() + Duration::from_secs(15 * 60));
            }
            "snooze_60" => {
                let state = app.state::<AppState>();
                let mut snoozed = state.snoozed_until.write().unwrap();
                *snoozed = Some(Instant::now() + Duration::from_secs(60 * 60));
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    Ok(())
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> Result<Config, String> {
    let config = state.config.read().map_err(|_| "lock error".to_string())?;
    Ok(config.clone())
}

fn reposition_visible_notification<R: tauri::Runtime>(app: &tauri::AppHandle<R>, state: &AppState) {
    let Some(window) = app.get_webview_window("notification") else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let Ok(size) = window.outer_size() else {
        return;
    };
    let Ok(config) = state.config.read() else {
        return;
    };
    if let Ok(Some(monitor)) = window.current_monitor() {
        let (x, y) = notification_origin(
            &config.position,
            &monitor,
            size.width as i32,
            size.height as i32,
        );
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

fn reposition_visible_athkar_notification<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &AppState,
) {
    let Some(window) = app.get_webview_window("athkar_notification") else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let Ok(config) = state.config.read() else {
        return;
    };
    let position = athkar_position(&config.position);
    drop(config);

    let Ok(size) = window.outer_size() else {
        return;
    };
    if let Ok(Some(monitor)) = window.current_monitor() {
        let (x, y) = notification_origin(
            &position,
            &monitor,
            size.width as i32,
            size.height as i32,
        );
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

#[tauri::command]
fn save_config<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    config: Config,
) -> Result<(), String> {
    let language = {
        let mut current = state.config.write().map_err(|_| "lock error".to_string())?;
        *current = config;
        current.clamp();
        config::save_config(&app, &current).map_err(|error| error.to_string())?;
        current.language.clone()
    };
    refresh_tray(&app, &language);
    reposition_visible_notification(&app, &state);
    reposition_visible_athkar_notification(&app, &state);
    app.emit("pool-changed", ()).map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn snooze(state: State<'_, AppState>, minutes: u64) -> Result<(), String> {
    let minutes = minutes.clamp(1, 1440);
    let mut snoozed = state
        .snoozed_until
        .write()
        .map_err(|_| "lock error".to_string())?;
    *snoozed = Some(Instant::now() + Duration::from_secs(minutes * 60));
    Ok(())
}

#[tauri::command]
fn cancel_snooze(state: State<'_, AppState>) -> Result<(), String> {
    let mut snoozed = state
        .snoozed_until
        .write()
        .map_err(|_| "lock error".to_string())?;
    *snoozed = None;
    Ok(())
}

#[tauri::command]
fn get_snooze(state: State<'_, AppState>) -> Result<Option<u64>, String> {
    let snoozed = state
        .snoozed_until
        .read()
        .map_err(|_| "lock error".to_string())?;
    Ok(snoozed.map(|until| {
        let now = Instant::now();
        if now >= until {
            0
        } else {
            until.duration_since(now).as_secs()
        }
    }))
}

#[tauri::command]
fn hide_notification(state: State<'_, AppState>) {
    state.dismiss_requested.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn resize_notification<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    width: u32,
    height: u32,
) {
    let width = width.clamp(NOTIFICATION_MIN_WIDTH, NOTIFICATION_MAX_WIDTH);
    let height = height.clamp(NOTIFICATION_MIN_HEIGHT, NOTIFICATION_MAX_HEIGHT);
    let Some(window) = app.get_webview_window("notification") else {
        return;
    };
    if window.set_size(PhysicalSize::new(width, height)).is_err() {
        return;
    }

    let position = match state.config.read() {
        Ok(config) => config.position.clone(),
        Err(_) => return,
    };
    if let Ok(Some(monitor)) = window.current_monitor() {
        let (x, y) = notification_origin(&position, &monitor, width as i32, height as i32);
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

#[tauri::command]
fn get_athkar_schedule(state: State<'_, AppState>) -> Result<solar::AthkarSchedule, String> {
    let config = state.config.read().map_err(|_| "lock error".to_string())?;
    Ok(solar::schedule(
        unix_now_ms(),
        config.athkar_location.latitude,
        config.athkar_location.longitude,
    ))
}

#[tauri::command]
fn get_athkar_window(state: State<'_, AppState>) -> Result<Value, String> {
    let config = state.config.read().map_err(|_| "lock error".to_string())?;
    let mode = state
        .athkar_active_mode
        .read()
        .map_err(|_| "lock error".to_string())?
        .clone();
    let mode = if mode == "evening" { "evening" } else { "morning" };
    let event = solar::last_event(
        unix_now_ms(),
        mode,
        config.athkar_location.latitude,
        config.athkar_location.longitude,
    );
    Ok(json!({
        "mode": mode,
        "theme": config.theme,
        "language": config.language,
        "at_ms": event.at_ms,
        "key": format!("{}:{}", mode, event.at_ms),
    }))
}

#[tauri::command]
fn open_athkar_window<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    mode: String,
) {
    open_athkar_list_window(&app, &state, &mode);
}

#[tauri::command]
fn test_athkar_notification<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    mode: String,
) {
    let mode = if mode == "evening" { "evening" } else { "morning" };
    let (latitude, longitude) = match state.config.read() {
        Ok(config) => (config.athkar_location.latitude, config.athkar_location.longitude),
        Err(_) => return,
    };
    let event = solar::last_event(unix_now_ms(), mode, latitude, longitude);
    show_athkar_notification_window(&app, &state, mode, event.at_ms);
}

#[tauri::command]
fn hide_athkar_notification<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    hide_athkar_notification_window(&app);
}

#[tauri::command]
fn resize_athkar_notification<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    width: u32,
    height: u32,
) {
    let width = width.clamp(ATHKAR_NOTIFICATION_MIN_WIDTH, ATHKAR_NOTIFICATION_MAX_WIDTH);
    let height = height.clamp(
        ATHKAR_NOTIFICATION_MIN_HEIGHT,
        ATHKAR_NOTIFICATION_MAX_HEIGHT,
    );
    let Some(window) = app.get_webview_window("athkar_notification") else {
        return;
    };
    if window.set_size(PhysicalSize::new(width, height)).is_err() {
        return;
    }

    let position = match state.config.read() {
        Ok(config) => athkar_position(&config.position),
        Err(_) => return,
    };
    if let Ok(Some(monitor)) = window.current_monitor() {
        let (x, y) = notification_origin(&position, &monitor, width as i32, height as i32);
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

#[tauri::command]
fn show_settings<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    open_configured_window(&app, "main");
}

#[tauri::command]
fn show_pool<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    let main_visible = app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    if !main_visible {
        open_configured_window(&app, "main");
        return;
    }
    open_configured_window(&app, "pool");
}

#[tauri::command]
fn hide_main<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    hide_main_and_pool(&app);
}

#[tauri::command]
fn hide_pool<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    hide_window(&app, "pool");
}

#[tauri::command]
fn hide_athkar_window<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    hide_window(&app, "athkar");
}

#[tauri::command]
fn set_autostart<R: tauri::Runtime>(app: tauri::AppHandle<R>, enabled: bool) -> Result<(), String> {
    #[cfg(desktop)]
    {
        let manager = app.autolaunch();
        if enabled {
            manager.enable().map_err(|error| error.to_string())
        } else {
            manager.disable().map_err(|error| error.to_string())
        }
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, enabled);
        Ok(())
    }
}

#[tauri::command]
fn get_autostart<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        app.autolaunch().is_enabled().map_err(|error| error.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Ok(false)
    }
}

#[tauri::command]
fn quit_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.exit(0);
}

#[cfg(target_os = "linux")]
fn prefer_xwayland_for_wayland_session() {
    // Wayland compositors own window placement and may ignore focus hints for
    // normal top-level windows. Running through XWayland keeps the notification
    // card positioned and unfocused exactly like it is on X11 and Windows.
    // An explicit GDK_BACKEND always wins.
    if std::env::var_os("GDK_BACKEND").is_some() {
        return;
    }

    let wayland_session = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|value| value.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false);

    if wayland_session && std::env::var_os("DISPLAY").is_some() {
        std::env::set_var("GDK_BACKEND", "x11");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    prefer_xwayland_for_wayland_session();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_configured_window(app, "main");
        }))
        .on_window_event(|window, event| {
            if matches!(
                window.label(),
                "main" | "pool" | "athkar" | "athkar_notification"
            ) {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    match window.label() {
                        "main" => hide_main_and_pool(window.app_handle()),
                        "pool" => hide_window(window.app_handle(), "pool"),
                        "athkar_notification" => {
                            hide_athkar_notification_window(window.app_handle())
                        }
                        _ => hide_window(window.app_handle(), "athkar"),
                    }
                }
            }
        })
        .setup(|app| {
            let mut config = load_config(app.handle())?;
            apply_installer_autostart(app.handle(), &mut config);
            let language = config.language.clone();
            let launch_on_startup = config.launch_on_startup;

            #[cfg(desktop)]
            app.handle().plugin(
                tauri_plugin_autostart::Builder::new()
                    .app_name("Tathkira")
                    .build(),
            )?;

            sync_autostart(app.handle(), launch_on_startup);

            let state = AppState {
                config: Arc::new(RwLock::new(config)),
                snoozed_until: Arc::new(RwLock::new(None)),
                dismiss_requested: Arc::new(AtomicBool::new(false)),
                athkar_active_mode: Arc::new(RwLock::new("morning".to_string())),
                last_athkar_event: Arc::new(RwLock::new(None)),
                next_text_index: Arc::new(RwLock::new(0)),
            };
            app.manage(state.clone());

            setup_tray(app.handle(), &language)?;
            start_timer(app.handle().clone(), state.clone());
            start_athkar_scheduler(app.handle().clone(), state);

            let _ = app.get_webview_window("main").map(|window| window.hide());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            snooze,
            cancel_snooze,
            get_snooze,
            hide_notification,
            resize_notification,
            get_athkar_schedule,
            get_athkar_window,
            open_athkar_window,
            test_athkar_notification,
            hide_athkar_notification,
            hide_athkar_window,
            resize_athkar_notification,
            show_settings,
            show_pool,
            hide_main,
            hide_pool,
            set_autostart,
            get_autostart,
            quit_app
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tathkira");
}
