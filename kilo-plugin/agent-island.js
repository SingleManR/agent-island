import path from "node:path";

const ISLAND_WS_URL = process.env.AGENT_ISLAND_WS || "ws://127.0.0.1:17380";

/**
 * Official @kilocode/plugin bridge for Agent Dynamic Island.
 * IMPORTANT: Export ONLY ONE plugin function (no `export default` alongside named export),
 * because Kilo/OpenCode iterates `Object.entries(mod)` and invokes every exported function!
 */
export const AgentIslandPlugin = async (ctx) => {
  const { client, directory, worktree } = ctx;

  // Skip one-shot non-interactive CLI subcommands
  const argvStr = (process.argv || []).join(" ");
  const isOneShotCli =
    /\b(debug|help|completion|models|stats|export|import|upgrade|uninstall|plugin|auth|session)\b/.test(
      argvStr
    ) && process.env.AGENT_ISLAND_FORCE !== "1";
  if (isOneShotCli) {
    return {};
  }

  const directoryForPlugin =
    directory && !directory.includes("globalStorage")
      ? directory
      : worktree && worktree !== "/" && !worktree.includes("globalStorage")
      ? worktree
      : directory || process.cwd();

  // Per-process + directory singleton guard so the same workspace never double-connects
  const guardKey = `${process.pid}::${String(directoryForPlugin).toLowerCase()}`;
  if (!globalThis.__AGENT_ISLAND_INSTANCES__) {
    globalThis.__AGENT_ISLAND_INSTANCES__ = new Set();
  }
  if (globalThis.__AGENT_ISLAND_INSTANCES__.has(guardKey)) {
    return {};
  }
  globalThis.__AGENT_ISLAND_INSTANCES__.add(guardKey);

  const rawClient = client?._client;
  const parentPid = process.env.KILO_PARENT_PID
    ? Number.parseInt(process.env.KILO_PARENT_PID, 10)
    : process.ppid || process.pid;
  const source =
    process.env.KILO_CLIENT === "vscode" ? "kilo-vscode" : "kilo-cli";

  // The desktop bridge keeps one entry per WebSocket. Give every session its own connection.
  const windowKey = `${source}-${process.pid}-${encodeURIComponent(directoryForPlugin)}`;
  const sessions = new Map();
  const childSessions = new Set();
  let idle;
  let disposed = false;

  function getSession(id, info) {
    if (disposed || !id || childSessions.has(id)) return;
    if (sessions.has(id)) return sessions.get(id);
    idle?.close();
    idle = undefined;
    const session = createSessionBridge({
      id, info, rawClient, client, source, parentPid, windowKey,
      directory: directoryForPlugin, getSession,
    });
    sessions.set(id, session);
    return session;
  }

  function forgetSession(id) {
    sessions.get(id)?.close();
    sessions.delete(id);
    if (!disposed && sessions.size === 0 && !idle) createIdle();
  }

  function createIdle() {
    idle = createSessionBridge({
      id: null, rawClient, client, source, parentPid, windowKey,
      directory: directoryForPlugin, getSession,
    });
  }

  createIdle();
  const initialTimer = setTimeout(async () => {
    if (!rawClient || directoryForPlugin.includes("globalStorage")) return;
    try {
      const result = await rawClient.get({
        url: "/session",
        query: { directory: directoryForPlugin },
      });
      if (disposed || sessions.size > 0 || !Array.isArray(result?.data)) return;
      const latest = result.data
        .filter((session) => !session.parentID)
        .sort((a, b) => (b.time?.updated || 0) - (a.time?.updated || 0))[0];
      if (latest) getSession(latest.id, latest);
    } catch {}
  }, 600);

  return {
    "chat.message": (input, output) => getSession(input?.sessionID)?.hooks["chat.message"](input, output),
    "tool.execute.before": (input, output) => getSession(input?.sessionID)?.hooks["tool.execute.before"](input, output),
    event: async ({ event }) => {
      const props = event?.properties || {};
      if (event?.type === "server.instance.disposed") {
        disposed = true;
        clearTimeout(initialTimer);
        idle?.close();
        for (const session of sessions.values()) session.close();
        sessions.clear();
        childSessions.clear();
        globalThis.__AGENT_ISLAND_INSTANCES__.delete(guardKey);
        return;
      }

      const isSessionInfo = ["session.created", "session.updated", "session.deleted"].includes(event?.type);
      const info = isSessionInfo ? props.info || props : undefined;
      const id = info?.id || props.sessionID || props.info?.sessionID || props.part?.sessionID;
      if (event?.type === "session.deleted") {
        if (id) forgetSession(id);
        childSessions.delete(id);
        return;
      }
      if (info?.parentID && id) {
        childSessions.add(id);
        forgetSession(id);
        return;
      }
      if (id) return getSession(id, info)?.hooks.event({ event });

      // Some Kilo versions emit replies with only a permission or question request ID.
      const requestId = props.requestID || props.requestId || props.id;
      if (requestId) {
        for (const session of sessions.values()) {
          if (session.hasRequest(requestId)) return session.hooks.event({ event });
        }
      }
      if (event?.type === "file.edited" && sessions.size === 1) {
        return sessions.values().next().value.hooks.event({ event });
      }
    },
  };
};

function createSessionBridge({ id, info, rawClient, client, source, parentPid, windowKey, directory, getSession }) {
  let activeDir = info?.directory && !info.directory.includes("globalStorage") ? info.directory : directory;
  const windowId = `${windowKey}:${id ?? "idle"}`;
  let stopped = false;

  const state = {
    sessionId: id,
    sessionTitle: "Kilo Code 待命",
    status: "idle",
    currentActivity: "已连接灵动岛 · 随时开始任务",
    activeFile: null,
    recentMessages: [], // [{ id, role, text, timestamp }]
    messageRoles: new Map(), // messageID -> "user" | "assistant"
    textBuffers: new Map(), // partID -> accumulated text
    pendingPermission: null,
    pendingQuestion: null,
    lastModel: null, // { providerID, modelID }
    lastAgent: null, // e.g. "code"
  };

  function getProjectName(dir) {
    if (!dir || dir.includes("globalStorage")) {
      return "VS Code (未打开目录)";
    }
    const base = path.basename(dir.replace(/[\\/]+$/, ""));
    return base || dir;
  }

  function relativeFile(filePath) {
    if (!filePath || typeof filePath !== "string") return null;
    try {
      if (activeDir && filePath.toLowerCase().startsWith(activeDir.toLowerCase())) {
        const rel = path.relative(activeDir, filePath).replace(/\\/g, "/");
        if (rel && !rel.startsWith("..")) return rel;
      }
    } catch {}
    return filePath.replace(/\\/g, "/");
  }

  function rememberRole(messageId, role) {
    if (!messageId || !role) return;
    state.messageRoles.set(messageId, role);
    if (state.messageRoles.size > 60) {
      const oldest = state.messageRoles.keys().next().value;
      state.messageRoles.delete(oldest);
    }
  }

  function upsertMessage(id, role, text) {
    const clean = String(text || "").replace(/\s+/g, " ").trim();
    if (!clean) return;
    const clipped = clean.length > 180 ? clean.slice(0, 180) + "…" : clean;
    const now = Date.now();

    // 1. Exact ID match -> update in place
    const idx = id ? state.recentMessages.findIndex((m) => m.id === id) : -1;
    if (idx >= 0) {
      state.recentMessages[idx].role = role;
      state.recentMessages[idx].text = clipped;
      state.recentMessages[idx].timestamp = now;
      return;
    }

    // 2. Deduplicate if an optimistic placeholder or identical recent message of the same role just arrived
    const last = state.recentMessages[state.recentMessages.length - 1];
    if (
      last &&
      last.role === role &&
      (last.id.startsWith("opt_") ||
        (last.text === clipped && now - last.timestamp < 4000))
    ) {
      last.id = id || last.id;
      last.text = clipped;
      last.timestamp = now;
      return;
    }

    state.recentMessages.push({
      id: id || `m_${now}`,
      role,
      text: clipped,
      timestamp: now,
    });
    if (state.recentMessages.length > 5) {
      state.recentMessages.shift();
    }
  }

  async function hydrateModelFromSession(sessionId, dir) {
    try {
      const msgRes = await rawClient.get({
        url: "/session/{id}/message",
        path: { id: sessionId },
        ...(dir ? { query: { directory: dir } } : {}),
      });
      if (state.lastModel) return;
      const msgs = Array.isArray(msgRes?.data) ? msgRes.data : [];
      for (let i = msgs.length - 1; i >= 0; i--) {
        const info = msgs[i]?.info;
        if (
          info?.role === "user" &&
          info?.model?.providerID &&
          info?.model?.modelID &&
          info.model.providerID !== "openai-compatible"
        ) {
          state.lastModel = {
            providerID: info.model.providerID,
            modelID: info.model.modelID,
          };
          if (info.agent) state.lastAgent = info.agent;
          return;
        }
        if (
          info?.role === "assistant" &&
          info?.providerID &&
          info?.modelID &&
          info.providerID !== "openai-compatible"
        ) {
          state.lastModel = {
            providerID: info.providerID,
            modelID: info.modelID,
          };
          if (info.agent) state.lastAgent = info.agent;
          return;
        }
      }
    } catch {}
  }

  let ws = null;
  let reconnectTimer = null;
  let heartbeatTimer = null;
  let syncDebounce = null;

  function buildSyncPayload() {
    return JSON.stringify({
      type: "sync_window",
      windowId,
      source,
      projectName: getProjectName(activeDir),
      directory: activeDir,
      parentPid: Number.isFinite(parentPid) ? parentPid : null,
      sessionId: state.sessionId,
      sessionTitle: state.sessionTitle,
      status: state.status,
      currentActivity: state.currentActivity,
      activeFile: state.activeFile,
      recentMessages: state.recentMessages,
      pendingPermission: state.pendingPermission,
      pendingQuestion: state.pendingQuestion,
    });
  }

  function pushSync(immediate = false) {
    if (syncDebounce) {
      clearTimeout(syncDebounce);
      syncDebounce = null;
    }
    const sendNow = () => {
      if (ws && ws.readyState === WebSocket.OPEN) {
        try {
          ws.send(buildSyncPayload());
        } catch {}
      }
    };
    if (immediate) {
      sendNow();
    } else {
      syncDebounce = setTimeout(sendNow, 60);
    }
  }

  async function handleBridgeCommand(cmd) {
    if (stopped || !cmd || !rawClient || (cmd.sessionId && cmd.sessionId !== id)) return;

    try {
      if (cmd.type === "reply_permission") {
        const res = await rawClient.post({
          url: "/permission/{requestId}/reply",
          path: { requestId: cmd.requestId },
          query: { directory: activeDir },
          body: {
            reply: cmd.reply,
            ...(cmd.message ? { message: cmd.message } : {}),
          },
          headers: { "Content-Type": "application/json" },
        });
        if (res?.error && cmd.sessionId) {
          await client.postSessionIdPermissionsPermissionId({
            path: { id: cmd.sessionId, permissionID: cmd.requestId },
            query: { directory: activeDir },
            body: { response: cmd.reply },
          });
        }
        state.pendingPermission = null;
        state.status = cmd.reply === "reject" ? "idle" : "running";
        pushSync(true);
      } else if (cmd.type === "reply_question") {
        await rawClient.post({
          url: "/question/{requestId}/reply",
          path: { requestId: cmd.requestId },
          query: { directory: activeDir },
          body: { answers: cmd.answers || [] },
          headers: { "Content-Type": "application/json" },
        });
        state.pendingQuestion = null;
        state.status = "running";
        pushSync(true);
      } else if (cmd.type === "reject_question") {
        await rawClient.post({
          url: "/question/{requestId}/reject",
          path: { requestId: cmd.requestId },
          query: { directory: activeDir },
        });
        state.pendingQuestion = null;
        state.status = "idle";
        pushSync(true);
      } else if (cmd.type === "send_prompt") {
        let targetSessionId = cmd.sessionId || state.sessionId;
        if (!targetSessionId) {
          const created = await rawClient.post({
            url: "/session",
            query: { directory: activeDir },
            body: {},
            headers: { "Content-Type": "application/json" },
          });
          targetSessionId = created?.data?.id;
          if (targetSessionId) {
            await getSession(targetSessionId, created.data)?.handleCommand({ ...cmd, sessionId: targetSessionId });
          }
          return;
        }
        if (targetSessionId) {
          // Use `opt_` prefix so when `chat.message` / `message.part.updated` fires milliseconds later,
          // it updates this exact row in-place instead of adding a second duplicate bubble!
          upsertMessage(`opt_${Date.now()}`, "user", cmd.text);
          state.status = "running";
          state.currentActivity = "正在处理灵动岛发送的消息…";
          pushSync(true);

          await rawClient.post({
            url: "/session/{id}/prompt_async",
            path: { id: targetSessionId },
            query: { directory: activeDir },
            body: {
              ...(state.lastModel ? { model: state.lastModel } : {}),
              ...(state.lastAgent ? { agent: state.lastAgent } : {}),
              parts: [{ type: "text", text: cmd.text }],
            },
            headers: { "Content-Type": "application/json" },
          });
        }
      }
    } catch {}
  }

  function connect() {
    if (stopped) return;
    if (reconnectTimer) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    try {
      const sock = new WebSocket(ISLAND_WS_URL);
      ws = sock;

      sock.addEventListener("open", () => {
        if (stopped || ws !== sock) return;
        pushSync(true);
        if (heartbeatTimer) clearInterval(heartbeatTimer);
        heartbeatTimer = setInterval(() => {
          if (ws && ws.readyState === WebSocket.OPEN) {
            try {
              ws.send(JSON.stringify({ type: "heartbeat", windowId }));
            } catch {}
          }
        }, 10000);
      });

      sock.addEventListener("message", (ev) => {
        try {
          const cmd = JSON.parse(String(ev.data));
          handleBridgeCommand(cmd);
        } catch {}
      });

      const scheduleReconnect = () => {
        if (stopped || ws !== sock) return;
        if (heartbeatTimer) {
          clearInterval(heartbeatTimer);
          heartbeatTimer = null;
        }
        if (!reconnectTimer) {
          reconnectTimer = setTimeout(connect, 2500);
        }
      };

      sock.addEventListener("close", scheduleReconnect);
      sock.addEventListener("error", () => {
        try {
          sock.close();
        } catch {}
        scheduleReconnect();
      });
    } catch {
      reconnectTimer = setTimeout(connect, 2500);
    }
  }

  connect();
  if (id && rawClient) void hydrateModelFromSession(id, activeDir);

  const hooks = {
    "chat.message": async (input, output) => {
      if (input?.model?.providerID && input?.model?.modelID) {
        state.lastModel = {
          providerID: input.model.providerID,
          modelID: input.model.modelID,
        };
      }
      if (input?.agent) {
        state.lastAgent = input.agent;
      }

      const msgId = output?.message?.id || input?.messageID;
      if (msgId) {
        rememberRole(msgId, "user");
      }

      const textPart = (output?.parts || []).find(
        (p) => p?.type === "text" && !p?.synthetic
      );
      if (textPart?.text) {
        upsertMessage(msgId || `u_${Date.now()}`, "user", textPart.text);
        if (
          !state.sessionTitle ||
          state.sessionTitle === "Kilo Code 待命" ||
          state.sessionTitle === "Kilo Code 对话" ||
          /^New session/i.test(state.sessionTitle)
        ) {
          state.sessionTitle = textPart.text
            .replace(/\s+/g, " ")
            .trim()
            .slice(0, 42);
        }
      }
      state.status = "running";
      state.currentActivity = "正在思考与规划…";
      pushSync(true);
    },

    "tool.execute.before": async (input, output) => {
      const toolName = input?.tool || "tool";
      const args = output?.args || {};
      const candidateFile =
        args.filePath || args.path || args.file || args.target_file || null;
      if (candidateFile) {
        state.activeFile = relativeFile(candidateFile);
      }
      if (toolName === "bash" && args.command) {
        state.currentActivity = `执行命令: ${String(args.command).slice(0, 60)}`;
        upsertMessage(
          input.callID || `t_${Date.now()}`,
          "tool",
          `$ ${args.command}`
        );
      } else if (candidateFile) {
        state.currentActivity = `${toolName}: ${relativeFile(candidateFile)}`;
      } else {
        state.currentActivity = `正在调用工具: ${toolName}`;
      }
      if (
        state.status !== "waiting_approval" &&
        state.status !== "waiting_question"
      ) {
        state.status = "running";
      }
      pushSync(false);
    },

    event: async ({ event }) => {
      if (!event || !event.type) return;
      const props = event.properties || {};

      switch (event.type) {
        case "session.created":
        case "session.updated": {
          const info = props.info || props;
          if (info?.id && !info?.parentID) {
            if (info.directory && !info.directory.includes("globalStorage")) {
              activeDir = info.directory;
            }
            if (info.title && !/^New session/i.test(info.title)) {
              state.sessionTitle = info.title;
            } else if (!state.sessionTitle) {
              state.sessionTitle = info.title || "Kilo Code 对话";
            }
            pushSync(false);
          }
          break;
        }

        case "message.updated": {
          const info = props.info;
          if (info?.id && info?.role) {
            rememberRole(info.id, info.role);
            if (
              info.role === "user" &&
              info.model?.providerID &&
              info.model?.modelID
            ) {
              state.lastModel = {
                providerID: info.model.providerID,
                modelID: info.model.modelID,
              };
            }
          }
          break;
        }

        case "file.edited": {
          if (props.file) {
            state.activeFile = relativeFile(props.file);
            state.currentActivity = `已修改 ${state.activeFile}`;
            pushSync(false);
          }
          break;
        }

        case "permission.asked":
        case "permission.updated": {
          const reqId = props.id;
          const sid = props.sessionID || state.sessionId || "";
          const permType = props.permission || props.type || "permission";
          const rawPatterns = Array.isArray(props.patterns)
            ? props.patterns
            : props.pattern
            ? [String(props.pattern)]
            : [];
          state.pendingPermission = {
            requestId: reqId,
            sessionId: sid,
            permissionType: permType,
            title: props.title || "需要你的授权确认",
            patterns: rawPatterns.map(String),
          };
          state.status = "waiting_approval";
          state.currentActivity = `等待确认: ${permType}`;
          pushSync(true);
          break;
        }

        case "permission.replied": {
          state.pendingPermission = null;
          const replyVal = props.reply || props.response;
          state.status = replyVal === "reject" ? "idle" : "running";
          state.currentActivity =
            replyVal === "reject" ? "已拒绝权限请求" : "已授权，继续执行中…";
          pushSync(true);
          break;
        }

        case "question.asked": {
          const firstQ = Array.isArray(props.questions)
            ? props.questions[0]
            : null;
          if (firstQ) {
            state.pendingQuestion = {
              requestId: props.id,
              sessionId: props.sessionID || state.sessionId || "",
              header: firstQ.header || "Kilo 提问",
              question: firstQ.question || "",
              options: Array.isArray(firstQ.options)
                ? firstQ.options.map((o) => ({
                    label: o.label || String(o),
                    description: o.description || null,
                  }))
                : [],
              multiple: Boolean(firstQ.multiple),
            };
            state.status = "waiting_question";
            state.currentActivity = `等待回答: ${
              firstQ.header || firstQ.question
            }`;
            pushSync(true);
          }
          break;
        }

        case "question.replied":
        case "question.rejected": {
          state.pendingQuestion = null;
          state.status = event.type === "question.rejected" ? "idle" : "running";
          pushSync(true);
          break;
        }

        case "message.part.updated": {
          const part = props.part;
          if (part?.type === "text" && !part?.synthetic && part?.text) {
            const msgId = part.messageID || part.id;
            const role = state.messageRoles.get(part.messageID) || "assistant";
            // User messages are already handled by `chat.message`; updating with same msgId + role merges in-place!
            state.textBuffers.set(part.id, part.text);
            upsertMessage(msgId, role, part.text);
            pushSync(false);
          } else if (part?.type === "tool" && part?.tool) {
            state.currentActivity = `执行工具: ${part.tool}`;
            pushSync(false);
          }
          break;
        }

        case "message.part.delta": {
          if (props.field === "text" && props.partID && props.delta) {
            const prev = state.textBuffers.get(props.partID) || "";
            const next = prev + props.delta;
            state.textBuffers.set(props.partID, next);
            if (state.textBuffers.size > 20) {
              const firstKey = state.textBuffers.keys().next().value;
              state.textBuffers.delete(firstKey);
            }
            const role =
              state.messageRoles.get(props.messageID) || "assistant";
            upsertMessage(props.messageID || props.partID, role, next);
            pushSync(false);
          }
          break;
        }

        case "session.status": {
          const st = props.status?.type;
          if (st === "busy" || st === "retry") {
            if (
              state.status !== "waiting_approval" &&
              state.status !== "waiting_question"
            ) {
              state.status = "running";
            }
            if (st === "retry" && props.status?.message) {
              state.currentActivity = `重试中: ${props.status.message}`;
            }
            pushSync(false);
          } else if (st === "idle") {
            if (state.status === "running") {
              state.status = "completed";
              state.currentActivity = "本轮任务已完成";
              pushSync(true);
            }
          }
          break;
        }

        case "session.turn.close":
        case "session.idle": {
          if (!state.pendingPermission && !state.pendingQuestion) {
            if (props.reason === "error") {
              state.status = "error";
              state.currentActivity = "任务执行出错";
            } else if (state.status === "running") {
              state.status = "completed";
              state.currentActivity = "本轮对话已完成";
            }
            pushSync(true);
          }
          break;
        }

        case "session.error": {
          state.status = "error";
          const errMsg =
            props.error?.data?.message || props.message || "对话执行异常";
          state.currentActivity = `异常: ${String(errMsg).slice(0, 60)}`;
          pushSync(true);
          break;
        }
      }
    },
  };

  return {
    hooks,
    handleCommand: handleBridgeCommand,
    hasRequest: (requestId) =>
      state.pendingPermission?.requestId === requestId || state.pendingQuestion?.requestId === requestId,
    close: () => {
      stopped = true;
      clearTimeout(reconnectTimer);
      clearTimeout(syncDebounce);
      clearInterval(heartbeatTimer);
      ws?.close();
    },
  };
}
