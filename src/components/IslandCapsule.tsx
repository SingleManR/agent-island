import React from "react";
import { GripVertical, Pin, Sparkles } from "lucide-react";
import { AgentStatus, WindowSession } from "../types";

interface IslandCapsuleProps {
  windows: WindowSession[];
  activeWindowId: string | null;
  flashedWindowId: string | null;
  isExpanded: boolean;
  isPinned: boolean;
  demoMode: boolean;
  onHoverWindow: (windowId: string) => void;
  onClickWindow: (windowId: string) => void;
  onStartDrag: (e: React.MouseEvent) => void;
  onResetPosition: () => void;
  onTogglePin: () => void;
  onToggleDemo: () => void;
}

function getMonogram(name: string): string {
  const clean = name.trim();
  if (!clean) return "KC";
  const parts = clean.split(/[-_.\s]+/).filter(Boolean);
  if (parts.length >= 2) {
    return (parts[0][0] + parts[1][0]).toUpperCase();
  }
  return clean.slice(0, 2).toUpperCase();
}

function getStatusClass(status: AgentStatus, unreadCompleted: boolean): string {
  switch (status) {
    case "waiting_approval":
    case "waiting_question":
      return "status-waiting";
    case "running":
      return "status-running";
    case "error":
      return "status-error";
    case "completed":
      return unreadCompleted ? "status-completed" : "status-idle";
    default:
      return unreadCompleted ? "status-completed" : "status-idle";
  }
}

export const IslandCapsule: React.FC<IslandCapsuleProps> = ({
  windows,
  activeWindowId,
  flashedWindowId,
  isExpanded,
  isPinned,
  demoMode,
  onHoverWindow,
  onClickWindow,
  onStartDrag,
  onResetPosition,
  onTogglePin,
  onToggleDemo,
}) => {
  const waitingCount = windows.filter(
    (w) => w.status === "waiting_approval" || w.status === "waiting_question"
  ).length;

  return (
    <div className={`capsule-bar ${isExpanded ? "capsule-expanded" : ""}`}>
      {/* Left Drag Handle (Horizontal drag along y=0, double click resets center) */}
      <div
        className="capsule-grip"
        onMouseDown={onStartDrag}
        onDoubleClick={onResetPosition}
        title="按住左右拖动调整位置 · 双击回到顶部正中"
      >
        <GripVertical size={13} />
      </div>

      {/* Session Icons: 1 Window = 1 Icon */}
      <div className="capsule-sessions">
        {windows.length === 0 ? (
          <div className="capsule-empty" onMouseEnter={() => onHoverWindow("")}>
            <span className="idle-dot" />
            <span className="empty-label">等待 Kilo 窗口连接…</span>
            <button
              type="button"
              className="mini-demo-btn"
              onClick={(e) => {
                e.stopPropagation();
                onToggleDemo();
              }}
              title="开启演练会话预览效果"
            >
              演练
            </button>
          </div>
        ) : (
          windows.map((win, idx) => {
            const isSelected = isExpanded && activeWindowId === win.windowId;
            const isFlashed = flashedWindowId === win.windowId;
            const statusCls = getStatusClass(win.status, win.unreadCompleted);

            return (
              <button
                key={win.windowId}
                type="button"
                className={`session-orb ${statusCls} ${
                  isSelected ? "orb-selected" : ""
                } ${isFlashed ? "orb-flashed" : ""}`}
                onMouseEnter={() => onHoverWindow(win.windowId)}
                onClick={() => onClickWindow(win.windowId)}
                title={`${win.projectName} — 点击切换窗口 (Alt+${idx + 1})`}
              >
                <span className="orb-ring" />
                <span className="orb-monogram">{getMonogram(win.projectName)}</span>
                <span className="orb-name">{win.projectName}</span>
                {idx < 9 && <span className="orb-hotkey">{idx + 1}</span>}
                {(win.status === "waiting_approval" ||
                  win.status === "waiting_question") && (
                  <span className="orb-alert-dot" />
                )}
              </button>
            );
          })
        )}
      </div>

      {/* Right Quick Controls */}
      <div className="capsule-actions">
        {waitingCount > 0 && !isExpanded && (
          <span className="waiting-pill">{waitingCount} 待确认</span>
        )}

        {demoMode && (
          <button
            type="button"
            className="capsule-tag-btn demo-tag"
            onClick={onToggleDemo}
            title="当前为演练数据（打开任意 VS Code Kilo 窗口会自动切换为真实窗口，点击可关闭演练）"
          >
            <Sparkles size={11} />
            <span>DEMO</span>
          </button>
        )}

        <button
          type="button"
          className={`capsule-icon-btn ${isPinned ? "btn-pinned" : ""}`}
          onClick={onTogglePin}
          title={isPinned ? "取消固定展开 (Alt+I)" : "固定展开灵动岛 (Alt+I)"}
        >
          <Pin size={12} />
        </button>
      </div>
    </div>
  );
};
