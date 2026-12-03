pub mod state;
pub mod win32;
pub mod ws_server;

use state::{
    now_ms, AgentStatus, AppRegistry, BridgeCommand, IslandSnapshot, MessagePreview, SharedRegistry,
};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use win32::{
    begin_horizontal_drag, configure_island_window, focus_vscode_window, reset_top_center,
    restore_previous_external_focus, spawn_hit_test_loop, InteractiveRect, OverlayController,
};

pub const DEFAULT_WS_PORT: u16 = 17380;

pub struct ManagedOverlay(pub Arc<OverlayController>);

#[tauri::command]
fn get_island_snapshot(registry: State<'_, SharedRegistry>) -> IslandSnapshot {
    registry.lock().unwrap().snapshot()
}

#[tauri::command]
fn update_interactive_rect(rect: InteractiveRect, overlay: State<'_, ManagedOverlay>) {
    let mut guard = overlay.0.rect.lock().unwrap();
    *guard = rect;
}

#[tauri::command]
fn set_locked_interactive(locked: bool, overlay: State<'_, ManagedOverlay>) {
    overlay.0.locked_interactive.store(locked, Ordering::Relaxed);
}

#[tauri::command]
fn start_island_drag(app: AppHandle, overlay: State<'_, ManagedOverlay>) {
    if let Some(win) = app.get_webview_window("main") {
        begin_horizontal_drag(win, overlay.0.clone());
    }
}

#[tauri::command]
fn reset_island_position(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        reset_top_center(&win);
    }
}

#[tauri::command]
fn mark_window_read(
    window_id: String,
    app: AppHandle,
    registry: State<'_, SharedRegistry>,
) -> IslandSnapshot {
    let snap = {
        let mut reg = registry.lock().unwrap();
        if let Some(w) = reg.windows.get_mut(&window_id) {
            w.unread_completed = false;
        }
        reg.snapshot()
    };
    let _ = app.emit("island-state-updated", snap.clone());
    snap
}

#[tauri::command]
fn activate_window(
    window_id: String,
    app: AppHandle,
    registry: State<'_, SharedRegistry>,
    overlay: State<'_, ManagedOverlay>,
) -> Result<String, String> {
    let target = {
        let mut reg = registry.lock().unwrap();
        if let Some(w) = reg.windows.get_mut(&window_id) {
            w.unread_completed = false;
            if w.status == AgentStatus::Completed {
                w.status = AgentStatus::Idle;
            }
            Some(w.clone())
        } else {
            None
        }
    };

    let snap = registry.lock().unwrap().snapshot();
    let _ = app.emit("island-state-updated", snap);

    let w = target.ok_or_else(|| "窗口会话不存在".to_string())?;
    if w.is_demo {
        return Ok(format!(
            "演练模式：模拟切换到 VS Code 窗口 [{}]",
            w.project_name
        ));
    }

    focus_vscode_window(
        &w.directory,
        &w.project_name,
        w.active_file.as_deref(),
        overlay.0.island_hwnd,
    )
}

#[tauri::command]
fn reply_permission(
    window_id: String,
    request_id: String,
    session_id: String,
    reply: String,
    message: Option<String>,
    restore_focus: bool,
    app: AppHandle,
    registry: State<'_, SharedRegistry>,
    overlay: State<'_, ManagedOverlay>,
) -> Result<(), String> {
    let is_demo = {
        let reg = registry.lock().unwrap();
        reg.windows.get(&window_id).map(|w| w.is_demo).unwrap_or(false)
    };

    if is_demo {
        let snap = {
            let mut reg = registry.lock().unwrap();
            if let Some(w) = reg.windows.get_mut(&window_id) {
                w.pending_permission = None;
                if reply == "reject" {
                    w.status = AgentStatus::Idle;
                    w.current_activity = Some("已拒绝执行命令，等待新指令".to_string());
                } else {
                    w.status = AgentStatus::Running;
                    w.current_activity = Some("已允许 · 正在运行 npm run test:webhook...".to_string());
                }
                w.updated_at = now_ms();
            }
            reg.snapshot()
        };
        let _ = app.emit("island-state-updated", snap);

        if reply != "reject" {
            let reg_bg = registry.inner().clone();
            let app_bg = app.clone();
            let wid_bg = window_id.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let snap_done = {
                    let mut reg = reg_bg.lock().unwrap();
                    if let Some(w) = reg.windows.get_mut(&wid_bg) {
                        w.status = AgentStatus::Completed;
                        w.unread_completed = true;
                        w.current_activity = Some("集成测试通过 (8/8 passed)".to_string());
                        w.recent_messages.push(MessagePreview {
                            id: format!("m_{}", now_ms()),
                            role: "assistant".to_string(),
                            text: "并发回调测试全部通过！分布式幂等锁工作正常。".to_string(),
                            timestamp: now_ms(),
                        });
                    }
                    reg.snapshot()
                };
                let _ = app_bg.emit("island-state-updated", snap_done);
            });
        }

        if restore_focus {
            restore_previous_external_focus(&overlay.0);
        }
        return Ok(());
    }

    let cmd = BridgeCommand::ReplyPermission {
        request_id,
        session_id,
        reply: reply.clone(),
        message,
    };
    let json = serde_json::to_string(&cmd).map_err(|e| e.to_string())?;

    let snap = {
        let mut reg = registry.lock().unwrap();
        let sender = reg
            .senders
            .get(&window_id)
            .ok_or_else(|| "与该 VS Code 窗口的连接已断开".to_string())?;
        sender.send(json).map_err(|e| e.to_string())?;

        if let Some(w) = reg.windows.get_mut(&window_id) {
            w.pending_permission = None;
            w.status = if reply == "reject" {
                AgentStatus::Idle
            } else {
                AgentStatus::Running
            };
        }
        reg.snapshot()
    };
    let _ = app.emit("island-state-updated", snap);

    if restore_focus {
        restore_previous_external_focus(&overlay.0);
    }
    Ok(())
}

#[tauri::command]
fn reply_question(
    window_id: String,
    request_id: String,
    session_id: String,
    answers: Vec<Vec<String>>,
    reject: bool,
    restore_focus: bool,
    app: AppHandle,
    registry: State<'_, SharedRegistry>,
    overlay: State<'_, ManagedOverlay>,
) -> Result<(), String> {
    let cmd = if reject {
        BridgeCommand::RejectQuestion {
            request_id,
            session_id,
        }
    } else {
        BridgeCommand::ReplyQuestion {
            request_id,
            session_id,
            answers,
        }
    };
    let json = serde_json::to_string(&cmd).map_err(|e| e.to_string())?;

    let snap = {
        let mut reg = registry.lock().unwrap();
        if let Some(sender) = reg.senders.get(&window_id) {
            sender.send(json).map_err(|e| e.to_string())?;
        }
        if let Some(w) = reg.windows.get_mut(&window_id) {
            w.pending_question = None;
            w.status = if reject {
                AgentStatus::Idle
            } else {
                AgentStatus::Running
            };
        }
        reg.snapshot()
    };
    let _ = app.emit("island-state-updated", snap);

    if restore_focus {
        restore_previous_external_focus(&overlay.0);
    }
    Ok(())
}

#[tauri::command]
fn send_quick_prompt(
    window_id: String,
    text: String,
    restore_focus: bool,
    app: AppHandle,
    registry: State<'_, SharedRegistry>,
    overlay: State<'_, ManagedOverlay>,
) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Ok(());
    }

    let is_demo = {
        let reg = registry.lock().unwrap();
        reg.windows.get(&window_id).map(|w| w.is_demo).unwrap_or(false)
    };

    if is_demo {
        let snap = {
            let mut reg = registry.lock().unwrap();
            if let Some(w) = reg.windows.get_mut(&window_id) {
                w.status = AgentStatus::Running;
                w.unread_completed = false;
                w.pending_permission = None;
                w.current_activity = Some(format!("正在处理快捷指令：{}", trimmed));
                w.recent_messages.push(MessagePreview {
                    id: format!("u_{}", now_ms()),
                    role: "user".to_string(),
                    text: trimmed.clone(),
                    timestamp: now_ms(),
                });
                if w.recent_messages.len() > 5 {
                    let drain_n = w.recent_messages.len() - 5;
                    w.recent_messages.drain(0..drain_n);
                }
            }
            reg.snapshot()
        };
        let _ = app.emit("island-state-updated", snap);

        let reg_bg = registry.inner().clone();
        let app_bg = app.clone();
        let wid_bg = window_id;
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let snap_done = {
                let mut reg = reg_bg.lock().unwrap();
                if let Some(w) = reg.windows.get_mut(&wid_bg) {
                    w.status = AgentStatus::Completed;
                    w.unread_completed = true;
                    w.current_activity = Some("已完成快捷回复任务".to_string());
                    w.recent_messages.push(MessagePreview {
                        id: format!("a_{}", now_ms()),
                        role: "assistant".to_string(),
                        text: format!("收到：「{}」，代码已按要求更新完毕。", trimmed),
                        timestamp: now_ms(),
                    });
                }
                reg.snapshot()
            };
            let _ = app_bg.emit("island-state-updated", snap_done);
        });

        if restore_focus {
            restore_previous_external_focus(&overlay.0);
        }
        return Ok(());
    }

    let snap = {
        let mut reg = registry.lock().unwrap();
        let session_id = reg
            .windows
            .get(&window_id)
            .and_then(|w| w.session_id.clone());
        let cmd = BridgeCommand::SendPrompt {
            session_id,
            text: trimmed.clone(),
        };
        let json = serde_json::to_string(&cmd).map_err(|e| e.to_string())?;
        let sender = reg
            .senders
            .get(&window_id)
            .ok_or_else(|| "与该 VS Code 窗口的连接已断开".to_string())?;
        sender.send(json).map_err(|e| e.to_string())?;

        if let Some(w) = reg.windows.get_mut(&window_id) {
            w.status = AgentStatus::Running;
            w.unread_completed = false;
            w.current_activity = Some("正在处理新发送的消息...".to_string());
            w.recent_messages.push(MessagePreview {
                id: format!("u_{}", now_ms()),
                role: "user".to_string(),
                text: trimmed,
                timestamp: now_ms(),
            });
            if w.recent_messages.len() > 5 {
                let drain_n = w.recent_messages.len() - 5;
                w.recent_messages.drain(0..drain_n);
            }
        }
        reg.snapshot()
    };
    let _ = app.emit("island-state-updated", snap);

    if restore_focus {
        restore_previous_external_focus(&overlay.0);
    }
    Ok(())
}

#[tauri::command]
fn toggle_demo_mode(
    enabled: Option<bool>,
    app: AppHandle,
    registry: State<'_, SharedRegistry>,
) -> IslandSnapshot {
    let snap = {
        let mut reg = registry.lock().unwrap();
        let next = enabled.unwrap_or(!reg.demo_mode);
        reg.demo_mode = next;
        if next {
            let has_demos = reg.windows.values().any(|w| w.is_demo);
            if !has_demos {
                reg.populate_demo_sessions();
            }
        } else {
            reg.remove_demos();
        }
        reg.snapshot()
    };
    let _ = app.emit("island-state-updated", snap.clone());
    snap
}

fn activate_by_index(app: &AppHandle, registry: &SharedRegistry, overlay: &OverlayController, idx: usize) {
    let target = {
        let mut reg = registry.lock().unwrap();
        let snap = reg.snapshot();
        if let Some(win_item) = snap.windows.get(idx) {
            let wid = win_item.window_id.clone();
            if let Some(w) = reg.windows.get_mut(&wid) {
                w.unread_completed = false;
                if w.status == AgentStatus::Completed {
                    w.status = AgentStatus::Idle;
                }
            }
            Some(win_item.clone())
        } else {
            None
        }
    };

    if let Some(w) = target {
        let snap = registry.lock().unwrap().snapshot();
        let _ = app.emit("island-state-updated", snap);
        let _ = app.emit("island-hotkey-switched", &w.window_id);
        if !w.is_demo {
            let _ = focus_vscode_window(
                &w.directory,
                &w.project_name,
                w.active_file.as_deref(),
                overlay.island_hwnd,
            );
        }
    }
}

fn setup_shortcuts(app: &AppHandle, registry: SharedRegistry, overlay: Arc<OverlayController>) {
    let toggle_shortcut = Shortcut::new(Some(Modifiers::ALT), Code::KeyI);
    let digit_codes = [
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];

    let mut shortcuts = vec![toggle_shortcut];
    for code in digit_codes {
        shortcuts.push(Shortcut::new(Some(Modifiers::ALT), code));
    }

    let reg_hk = registry.clone();
    let ov_hk = overlay.clone();
    let _ = app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app_handle, shortcut, event| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                if shortcut == &toggle_shortcut {
                    let _ = app_handle.emit("island-toggle-pin", ());
                    return;
                }
                for (i, code) in digit_codes.iter().enumerate() {
                    if shortcut.key == *code && shortcut.mods == Modifiers::ALT {
                        activate_by_index(app_handle, &reg_hk, &ov_hk, i);
                        break;
                    }
                }
            })
            .build(),
    );

    for sc in shortcuts {
        let _ = app.global_shortcut().register(sc);
    }
}

fn setup_tray(app: &AppHandle, registry: SharedRegistry) -> tauri::Result<()> {
    let toggle_pin = MenuItem::with_id(app, "toggle_pin", "展开 / 收起灵动岛 (Alt+I)", true, None::<&str>)?;
    let reset_pos = MenuItem::with_id(app, "reset_pos", "重置位置到屏幕顶部居中", true, None::<&str>)?;
    let toggle_demo = MenuItem::with_id(app, "toggle_demo", "切换演练会话 (Demo)", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出 Agent Island", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&toggle_pin, &reset_pos, &toggle_demo, &sep, &quit])?;

    let icon = app.default_window_icon().cloned().unwrap();
    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("Agent Island · Windows 开发者灵动岛")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app_handle, event| match event.id.as_ref() {
            "toggle_pin" => {
                let _ = app_handle.emit("island-toggle-pin", ());
            }
            "reset_pos" => {
                if let Some(win) = app_handle.get_webview_window("main") {
                    reset_top_center(&win);
                }
            }
            "toggle_demo" => {
                let snap = {
                    let mut reg = registry.lock().unwrap();
                    reg.demo_mode = !reg.demo_mode;
                    if reg.demo_mode {
                        reg.populate_demo_sessions();
                    } else {
                        reg.remove_demos();
                    }
                    reg.snapshot()
                };
                let _ = app_handle.emit("island-state-updated", snap);
            }
            "quit" => {
                app_handle.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tray.app_handle().emit("island-toggle-pin", ());
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let registry: SharedRegistry = Arc::new(Mutex::new(AppRegistry::new(DEFAULT_WS_PORT)));

    tauri::Builder::default()
        .manage(registry.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            let main_win = app
                .get_webview_window("main")
                .expect("main window must exist");

            let overlay = configure_island_window(&main_win)
                .expect("failed to configure Win32 overlay window");
            app.manage(ManagedOverlay(overlay.clone()));

            spawn_hit_test_loop(handle.clone(), overlay.clone());
            ws_server::start_ws_bridge(handle.clone(), registry.clone(), DEFAULT_WS_PORT);
            setup_shortcuts(&handle, registry.clone(), overlay.clone());
            let _ = setup_tray(&handle, registry.clone());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_island_snapshot,
            update_interactive_rect,
            set_locked_interactive,
            start_island_drag,
            reset_island_position,
            mark_window_read,
            activate_window,
            reply_permission,
            reply_question,
            send_quick_prompt,
            toggle_demo_mode,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Agent Island");
}
