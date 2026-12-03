export type AgentStatus =
  | "running"
  | "waiting_approval"
  | "waiting_question"
  | "completed"
  | "error"
  | "idle";

export interface MessagePreview {
  id: string;
  role: "user" | "assistant" | "tool" | string;
  text: string;
  timestamp: number;
}

export interface PendingPermission {
  requestId: string;
  sessionId: string;
  permissionType: string;
  title: string;
  patterns: string[];
}

export interface QuestionOptionItem {
  label: string;
  description?: string | null;
}

export interface PendingQuestion {
  requestId: string;
  sessionId: string;
  header: string;
  question: string;
  options: QuestionOptionItem[];
  multiple: boolean;
}

export interface WindowSession {
  windowId: string;
  source: string;
  projectName: string;
  directory: string;
  parentPid?: number | null;
  sessionId?: string | null;
  sessionTitle: string;
  status: AgentStatus;
  unreadCompleted: boolean;
  currentActivity?: string | null;
  activeFile?: string | null;
  recentMessages: MessagePreview[];
  pendingPermission?: PendingPermission | null;
  pendingQuestion?: PendingQuestion | null;
  connectedAt: number;
  updatedAt: number;
  isDemo: boolean;
}

export interface IslandSnapshot {
  windows: WindowSession[];
  demoMode: boolean;
  wsPort: number;
}
