import React, { useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCheck,
  ExternalLink,
  FileCode2,
  HelpCircle,
  Send,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import { AgentStatus, WindowSession } from "../types";

interface SessionDetailCardProps {
  session: WindowSession;
  hotkeyIndex: number;
  onSwitchWindow: (windowId: string) => void;
  onReplyPermission: (
    windowId: string,
    requestId: string,
    sessionId: string,
    reply: "once" | "always" | "reject"
  ) => void;
  onReplyQuestion: (
    windowId: string,
    requestId: string,
    sessionId: string,
    answers: string[][],
    reject?: boolean
  ) => void;
  onSendQuickPrompt: (windowId: string, text: string) => Promise<void>;
  onInputFocusChange: (focused: boolean) => void;
}

function statusMeta(status: AgentStatus, unread: boolean) {
  switch (status) {
    case "waiting_approval":
      return { label: "等待审批", cls: "badge-waiting" };
    case "waiting_question":
      return { label: "等待回答", cls: "badge-waiting" };
    case "running":
      return { label: "正在执行", cls: "badge-running" };
    case "error":
      return { label: "执行异常", cls: "badge-error" };
    case "completed":
      return { label: unread ? "刚完成" : "已完成", cls: "badge-completed" };
    default:
      return { label: "空闲待命", cls: "badge-idle" };
  }
}

export const SessionDetailCard: React.FC<SessionDetailCardProps> = ({
  session,
  hotkeyIndex,
  onSwitchWindow,
  onReplyPermission,
  onReplyQuestion,
  onSendQuickPrompt,
  onInputFocusChange,
}) => {
  const [replyText, setReplyText] = useState("");
  const [sending, setSending] = useState(false);
  const sendingLockRef = React.useRef(false);
  const composingRef = React.useRef(false);

  const meta = statusMeta(session.status, session.unreadCompleted);
  const perm = session.pendingPermission;
  const question = session.pendingQuestion;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = replyText.trim();
    if (!trimmed || sending || sendingLockRef.current || composingRef.current) {
      return;
    }
    sendingLockRef.current = true;
    setSending(true);
    try {
      await onSendQuickPrompt(session.windowId, trimmed);
      setReplyText("");
    } finally {
      sendingLockRef.current = false;
      setSending(false);
    }
  };

  return (
    <div className="detail-card">
      {/* Header: Project + Session Title + Switch Button */}
      <div className="detail-header">
        <div
          className="detail-title-group"
          onClick={() => onSwitchWindow(session.windowId)}
          title={`点击切换到 ${session.directory}`}
        >
          <div className="detail-top-row">
            <span className="detail-project">{session.projectName}</span>
            <span className={`detail-status-badge ${meta.cls}`}>
              <span className="badge-dot" />
              {meta.label}
            </span>
            {hotkeyIndex >= 0 && hotkeyIndex < 9 && (
              <span className="detail-shortcut">Alt+{hotkeyIndex + 1}</span>
            )}
          </div>
          <div className="detail-session-title">{session.sessionTitle}</div>
        </div>

        <button
          type="button"
          className="switch-win-btn"
          onClick={() => onSwitchWindow(session.windowId)}
          title="将该 VS Code 窗口置顶唤醒"
        >
          <span>切到窗口</span>
          <ExternalLink size={13} />
        </button>
      </div>

      {/* Live Activity / Active File Strip */}
      {(session.currentActivity || session.activeFile) && (
        <div className="activity-strip">
          {session.activeFile && (
            <span className="file-chip" title={session.activeFile}>
              <FileCode2 size={12} />
              <span>{session.activeFile}</span>
            </span>
          )}
          {session.currentActivity && (
            <span className="activity-text">{session.currentActivity}</span>
          )}
        </div>
      )}

      {/* Priority Approval Box (No window switch required!) */}
      {perm && (
        <div className="approval-box">
          <div className="approval-header">
            <AlertTriangle size={14} className="amber-icon" />
            <span className="approval-title">
              请求权限：<code>{perm.permissionType}</code>
              {perm.title ? ` · ${perm.title}` : ""}
            </span>
          </div>
          {perm.patterns.length > 0 && (
            <div className="approval-command">
              <Terminal size={12} />
              <code>{perm.patterns.join(" , ")}</code>
            </div>
          )}
          <div className="approval-actions">
            <button
              type="button"
              className="act-btn act-approve"
              onClick={() =>
                onReplyPermission(
                  session.windowId,
                  perm.requestId,
                  perm.sessionId,
                  "once"
                )
              }
            >
              <Check size={13} />
              <span>允许一次</span>
            </button>
            <button
              type="button"
              className="act-btn act-always"
              onClick={() =>
                onReplyPermission(
                  session.windowId,
                  perm.requestId,
                  perm.sessionId,
                  "always"
                )
              }
            >
              <CheckCheck size={13} />
              <span>始终允许</span>
            </button>
            <button
              type="button"
              className="act-btn act-reject"
              onClick={() =>
                onReplyPermission(
                  session.windowId,
                  perm.requestId,
                  perm.sessionId,
                  "reject"
                )
              }
            >
              <X size={13} />
              <span>拒绝</span>
            </button>
          </div>
        </div>
      )}

      {/* Question Prompt Box */}
      {question && (
        <div className="approval-box question-box">
          <div className="approval-header">
            <HelpCircle size={14} className="amber-icon" />
            <span className="approval-title">
              {question.header ? `${question.header}：` : ""}
              {question.question}
            </span>
          </div>
          <div className="question-options">
            {question.options.map((opt) => (
              <button
                key={opt.label}
                type="button"
                className="q-option-btn"
                onClick={() =>
                  onReplyQuestion(
                    session.windowId,
                    question.requestId,
                    question.sessionId,
                    [[opt.label]],
                    false
                  )
                }
                title={opt.description || opt.label}
              >
                {opt.label}
              </button>
            ))}
            <button
              type="button"
              className="q-option-btn q-skip"
              onClick={() =>
                onReplyQuestion(
                  session.windowId,
                  question.requestId,
                  question.sessionId,
                  [],
                  true
                )
              }
            >
              跳过
            </button>
          </div>
        </div>
      )}

      {/* Recent Message Stream Preview */}
      <div className="messages-preview">
        {session.recentMessages.length === 0 ? (
          <div className="messages-empty">
            <Sparkles size={13} />
            <span>暂无最近消息，可在下方直接发送指令开始任务</span>
          </div>
        ) : (
          session.recentMessages.slice(-3).map((msg) => (
            <div key={msg.id} className={`msg-row msg-${msg.role}`}>
              <span className="msg-role">
                {msg.role === "user"
                  ? "你"
                  : msg.role === "tool"
                  ? "工具"
                  : "Kilo"}
              </span>
              <span className="msg-text">{msg.text}</span>
            </div>
          ))
        )}
      </div>

      {/* Quick Reply Bar (Sends directly in background without switching windows) */}
      <form className="quick-reply-bar" onSubmit={handleSubmit}>
        <input
          type="text"
          className="quick-reply-input"
          placeholder={`免切窗回复 ${session.projectName}，回车直接发送…`}
          value={replyText}
          onChange={(e) => setReplyText(e.target.value)}
          onFocus={() => onInputFocusChange(true)}
          onBlur={() => onInputFocusChange(false)}
          onCompositionStart={() => {
            composingRef.current = true;
          }}
          onCompositionEnd={() => {
            composingRef.current = false;
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && e.nativeEvent.isComposing) {
              e.preventDefault();
              return;
            }
            if (e.key === "Escape") {
              (e.target as HTMLInputElement).blur();
            }
          }}
        />
        <button
          type="submit"
          className="quick-reply-send"
          disabled={!replyText.trim() || sending}
          title="后台发送给该窗口的 Kilo Code"
        >
          <Send size={13} />
        </button>
      </form>
    </div>
  );
};
