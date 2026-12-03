use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc::UnboundedSender;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Running,
    WaitingApproval,
    WaitingQuestion,
    Completed,
    Error,
    Idle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePreview {
    pub id: String,
    pub role: String, // "user" | "assistant" | "tool"
    pub text: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPermission {
    pub request_id: String,
    pub session_id: String,
    pub permission_type: String,
    pub title: String,
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOptionItem {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingQuestion {
    pub request_id: String,
    pub session_id: String,
    pub header: String,
    pub question: String,
    pub options: Vec<QuestionOptionItem>,
    pub multiple: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSession {
    pub window_id: String,
    pub source: String, // "kilo-vscode" | "kilo-cli" | "demo"
    pub project_name: String,
    pub directory: String,
    pub parent_pid: Option<u32>,
    pub session_id: Option<String>,
    pub session_title: String,
    pub status: AgentStatus,
    pub unread_completed: bool,
    pub current_activity: Option<String>,
    pub active_file: Option<String>,
    pub recent_messages: Vec<MessagePreview>,
    pub pending_permission: Option<PendingPermission>,
    pub pending_question: Option<PendingQuestion>,
    pub connected_at: u64,
    pub updated_at: u64,
    pub is_demo: bool,
}

/// Outbound command sent from Dynamic Island -> connected Kilo plugin over WebSocket
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeCommand {
    ReplyPermission {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        reply: String, // "once" | "always" | "reject"
        message: Option<String>,
    },
    ReplyQuestion {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        answers: Vec<Vec<String>>,
    },
    RejectQuestion {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    SendPrompt {
        #[serde(rename = "sessionId")]
        session_id: Option<String>,
        text: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandSnapshot {
    pub windows: Vec<WindowSession>,
    pub demo_mode: bool,
    pub ws_port: u16,
}

pub struct AppRegistry {
    pub windows: HashMap<String, WindowSession>,
    pub senders: HashMap<String, UnboundedSender<String>>,
    pub demo_mode: bool,
    pub ws_port: u16,
}

impl AppRegistry {
    pub fn new(ws_port: u16) -> Self {
        let mut reg = Self {
            windows: HashMap::new(),
            senders: HashMap::new(),
            demo_mode: true, // Start with demo sessions when no real VS Code windows connected yet
            ws_port,
        };
        reg.populate_demo_sessions();
        reg
    }

    pub fn snapshot(&self) -> IslandSnapshot {
        let has_real = self.windows.values().any(|w| !w.is_demo);
        let mut list: Vec<WindowSession> = self
            .windows
            .values()
            .filter(|w| {
                if w.is_demo {
                    self.demo_mode && !has_real
                } else {
                    true
                }
            })
            .cloned()
            .collect();

        // Keep stable ordering by connected_at so Alt+1/2/3 shortcuts don't jump around!
        list.sort_by_key(|w| (w.is_demo, w.connected_at, w.window_id.clone()));

        IslandSnapshot {
            windows: list,
            demo_mode: self.demo_mode && !has_real,
            ws_port: self.ws_port,
        }
    }

    pub fn populate_demo_sessions(&mut self) {
        let base = now_ms();
        let demo1 = WindowSession {
            window_id: "demo-auth-api".to_string(),
            source: "demo".to_string(),
            project_name: "payment-service".to_string(),
            directory: "D:\\code\\payment-service".to_string(),
            parent_pid: None,
            session_id: Some("ses_demo_01".to_string()),
            session_title: "接入微信支付回调验签与幂等锁".to_string(),
            status: AgentStatus::WaitingApproval,
            unread_completed: false,
            current_activity: Some("等待确认：请求执行外部目录读取与集成测试".to_string()),
            active_file: Some("src/webhook/verify.ts".to_string()),
            recent_messages: vec![
                MessagePreview {
                    id: "m1".to_string(),
                    role: "user".to_string(),
                    text: "帮我把支付回调加上 Redis 分布式幂等锁并跑一下测试".to_string(),
                    timestamp: base.saturating_sub(45_000),
                },
                MessagePreview {
                    id: "m2".to_string(),
                    role: "assistant".to_string(),
                    text: "已完成 src/webhook/verify.ts 的幂等校验重构，现在准备运行集成测试验证并发回调。".to_string(),
                    timestamp: base.saturating_sub(8_000),
                },
            ],
            pending_permission: Some(PendingPermission {
                request_id: "perm_demo_1".to_string(),
                session_id: "ses_demo_01".to_string(),
                permission_type: "bash".to_string(),
                title: "执行测试命令".to_string(),
                patterns: vec!["npm run test:webhook -- --watch=false".to_string()],
            }),
            pending_question: None,
            connected_at: base.saturating_sub(120_000),
            updated_at: base,
            is_demo: true,
        };

        let demo2 = WindowSession {
            window_id: "demo-web-console".to_string(),
            source: "demo".to_string(),
            project_name: "admin-dashboard".to_string(),
            directory: "D:\\code\\admin-dashboard".to_string(),
            parent_pid: None,
            session_id: Some("ses_demo_02".to_string()),
            session_title: "优化实时监控图表虚拟滚动性能".to_string(),
            status: AgentStatus::Running,
            unread_completed: false,
            current_activity: Some("正在修改 src/components/MetricsChart.tsx".to_string()),
            active_file: Some("src/components/MetricsChart.tsx".to_string()),
            recent_messages: vec![
                MessagePreview {
                    id: "m3".to_string(),
                    role: "user".to_string(),
                    text: "10万条日志渲染还是有点卡，用虚拟列表重构一下".to_string(),
                    timestamp: base.saturating_sub(60_000),
                },
                MessagePreview {
                    id: "m4".to_string(),
                    role: "tool".to_string(),
                    text: "edit → src/components/MetricsChart.tsx (+84 -39)".to_string(),
                    timestamp: base.saturating_sub(3_000),
                },
            ],
            pending_permission: None,
            pending_question: None,
            connected_at: base.saturating_sub(90_000),
            updated_at: base,
            is_demo: true,
        };

        let demo3 = WindowSession {
            window_id: "demo-rust-core".to_string(),
            source: "demo".to_string(),
            project_name: "search-indexer".to_string(),
            directory: "D:\\code\\search-indexer".to_string(),
            parent_pid: None,
            session_id: Some("ses_demo_03".to_string()),
            session_title: "修复分词器中文标点边界 panic".to_string(),
            status: AgentStatus::Completed,
            unread_completed: true,
            current_activity: Some("任务已完成 · 14 个单元测试全部通过".to_string()),
            active_file: Some("crates/tokenizer/src/segment.rs".to_string()),
            recent_messages: vec![MessagePreview {
                id: "m5".to_string(),
                role: "assistant".to_string(),
                text: "已修复 UTF-8 字符切片越界问题，并补充了 4 组中文全角标点回归测试，cargo test 全部通过。".to_string(),
                timestamp: base.saturating_sub(15_000),
            }],
            pending_permission: None,
            pending_question: None,
            connected_at: base.saturating_sub(60_000),
            updated_at: base,
            is_demo: true,
        };

        self.windows.insert(demo1.window_id.clone(), demo1);
        self.windows.insert(demo2.window_id.clone(), demo2);
        self.windows.insert(demo3.window_id.clone(), demo3);
    }

    pub fn remove_demos(&mut self) {
        self.windows.retain(|_, w| !w.is_demo);
    }
}

pub type SharedRegistry = Arc<Mutex<AppRegistry>>;
