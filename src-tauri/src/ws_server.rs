use crate::state::{
    now_ms, AgentStatus, MessagePreview, PendingPermission, PendingQuestion, SharedRegistry,
    WindowSession,
};
use crate::win32::is_pid_alive;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::{accept_async, tungstenite::Message};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum InboundMessage {
    #[serde(rename_all = "camelCase")]
    SyncWindow {
        window_id: String,
        source: Option<String>,
        project_name: String,
        directory: String,
        parent_pid: Option<u32>,
        session_id: Option<String>,
        session_title: Option<String>,
        status: AgentStatus,
        unread_completed: Option<bool>,
        current_activity: Option<String>,
        active_file: Option<String>,
        #[serde(default)]
        recent_messages: Vec<MessagePreview>,
        pending_permission: Option<PendingPermission>,
        pending_question: Option<PendingQuestion>,
    },
    #[serde(rename_all = "camelCase")]
    Heartbeat { window_id: String },
}

pub fn start_ws_bridge(app: AppHandle, registry: SharedRegistry, port: u16) {
    // Reap stale windows whose parent VS Code process exited abruptly
    let app_reaper = app.clone();
    let reg_reaper = registry.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let mut changed = false;
            let snap = {
                let mut reg = reg_reaper.lock().unwrap();
                let dead_ids: Vec<String> = reg
                    .windows
                    .iter()
                    .filter_map(|(id, w)| {
                        if w.is_demo {
                            return None;
                        }
                        if let Some(pid) = w.parent_pid {
                            if !is_pid_alive(pid) {
                                return Some(id.clone());
                            }
                        }
                        None
                    })
                    .collect();

                for id in dead_ids {
                    reg.windows.remove(&id);
                    reg.senders.remove(&id);
                    changed = true;
                }
                if changed {
                    Some(reg.snapshot())
                } else {
                    None
                }
            };
            if let Some(s) = snap {
                let _ = app_reaper.emit("island-state-updated", s);
            }
        }
    });

    // Start WebSocket server on 127.0.0.1:<port>
    tauri::async_runtime::spawn(async move {
        let addr = format!("127.0.0.1:{}", port);
        let listener = match TcpListener::bind(&addr).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[AgentIsland] Failed to bind WS bridge on {}: {}", addr, e);
                return;
            }
        };
        println!("[AgentIsland] Local WS bridge listening on ws://{}", addr);

        while let Ok((stream, _peer)) = listener.accept().await {
            let app_clone = app.clone();
            let reg_clone = registry.clone();
            tauri::async_runtime::spawn(handle_connection(stream, app_clone, reg_clone));
        }
    });
}

async fn handle_connection(stream: TcpStream, app: AppHandle, registry: SharedRegistry) {
    let ws_stream = match accept_async(stream).await {
        Ok(ws) => ws,
        Err(_) => return,
    };

    let (mut ws_write, mut ws_read) = ws_stream.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    // Forward outbound commands to plugin
    let write_task = tauri::async_runtime::spawn(async move {
        while let Some(payload) = rx.recv().await {
            if ws_write.send(Message::Text(payload)).await.is_err() {
                break;
            }
        }
    });

    let mut bound_window_id: Option<String> = None;

    while let Some(Ok(msg)) = ws_read.next().await {
        if let Message::Text(text) = msg {
            if let Ok(parsed) = serde_json::from_str::<InboundMessage>(&text) {
                match parsed {
                    InboundMessage::SyncWindow {
                        window_id,
                        source,
                        project_name,
                        directory,
                        parent_pid,
                        session_id,
                        session_title,
                        status,
                        unread_completed,
                        current_activity,
                        active_file,
                        recent_messages,
                        pending_permission,
                        pending_question,
                    } => {
                        bound_window_id = Some(window_id.clone());
                        let ts = now_ms();
                        let snap = {
                            let mut reg = registry.lock().unwrap();
                            reg.senders.insert(window_id.clone(), tx.clone());

                            let existing = reg.windows.get(&window_id);
                            let connected_at = existing.map(|w| w.connected_at).unwrap_or(ts);
                            let prev_status = existing.map(|w| w.status.clone());
                            let prev_unread = existing.map(|w| w.unread_completed).unwrap_or(false);

                            let computed_unread = match unread_completed {
                                Some(u) => u,
                                None => {
                                    if status == AgentStatus::Completed
                                        && prev_status != Some(AgentStatus::Completed)
                                    {
                                        true
                                    } else if status == AgentStatus::Running
                                        || status == AgentStatus::WaitingApproval
                                        || status == AgentStatus::WaitingQuestion
                                    {
                                        false
                                    } else {
                                        prev_unread
                                    }
                                }
                            };

                            let title = session_title
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| existing.map(|w| w.session_title.clone()))
                                .unwrap_or_else(|| "Kilo Code 对话".to_string());

                            let entry = WindowSession {
                                window_id: window_id.clone(),
                                source: source.unwrap_or_else(|| "kilo-vscode".to_string()),
                                project_name,
                                directory,
                                parent_pid,
                                session_id,
                                session_title: title,
                                status,
                                unread_completed: computed_unread,
                                current_activity,
                                active_file,
                                recent_messages,
                                pending_permission,
                                pending_question,
                                connected_at,
                                updated_at: ts,
                                is_demo: false,
                            };

                            reg.windows.insert(window_id, entry);
                            reg.snapshot()
                        };
                        let _ = app.emit("island-state-updated", snap);
                    }
                    InboundMessage::Heartbeat { window_id } => {
                        if bound_window_id.is_none() {
                            bound_window_id = Some(window_id.clone());
                        }
                        let mut reg = registry.lock().unwrap();
                        if let Some(w) = reg.windows.get_mut(&window_id) {
                            w.updated_at = now_ms();
                        }
                    }
                }
            }
        } else if let Message::Close(_) = msg {
            break;
        }
    }

    write_task.abort();

    if let Some(wid) = bound_window_id {
        let snap = {
            let mut reg = registry.lock().unwrap();
            reg.windows.remove(&wid);
            reg.senders.remove(&wid);
            reg.snapshot()
        };
        let _ = app.emit("island-state-updated", snap);
    }
}
