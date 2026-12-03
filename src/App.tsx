import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IslandCapsule } from "./components/IslandCapsule";
import { SessionDetailCard } from "./components/SessionDetailCard";
import { IslandSnapshot } from "./types";

const isTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const App: React.FC = () => {
  const [snapshot, setSnapshot] = useState<IslandSnapshot>({
    windows: [],
    demoMode: false,
    wsPort: 17380,
  });
  const [hoveredWindowId, setHoveredWindowId] = useState<string | null>(null);
  const [isHovered, setIsHovered] = useState(false);
  const [isPinned, setIsPinned] = useState(false);
  const [inputFocused, setInputFocused] = useState(false);
  const [flashedWindowId, setFlashedWindowId] = useState<string | null>(null);
  const [toastText, setToastText] = useState<string | null>(null);

  const interactiveRef = useRef<HTMLDivElement | null>(null);
  const collapseTimerRef = useRef<number | null>(null);

  const showToast = useCallback((msg: string) => {
    setToastText(msg);
    window.setTimeout(() => {
      setToastText((prev) => (prev === msg ? null : prev));
    }, 1800);
  }, []);

  // Active window shown in expanded card
  const activeSession = useMemo(() => {
    if (snapshot.windows.length === 0) return null;
    if (hoveredWindowId) {
      const found = snapshot.windows.find((w) => w.windowId === hoveredWindowId);
      if (found) return found;
    }
    // Prioritize waiting approval session if pinned open without specific hover
    const waiting = snapshot.windows.find(
      (w) => w.status === "waiting_approval" || w.status === "waiting_question"
    );
    return waiting || snapshot.windows[0];
  }, [snapshot.windows, hoveredWindowId]);

  const isExpanded =
    Boolean(activeSession) && (isHovered || isPinned || inputFocused);

  // Sync interactive lock state to Rust so typing in input or pinned view stays clickable
  useEffect(() => {
    if (!isTauri()) return;
    invoke("set_locked_interactive", {
      locked: isPinned || inputFocused,
    }).catch(() => {});
  }, [isPinned, inputFocused]);

  // Report exact bounding rect of #island-interactive to Win32 hit-test loop
  const syncBounds = useCallback(() => {
    if (!isTauri() || !interactiveRef.current) return;
    const rect = interactiveRef.current.getBoundingClientRect();
    invoke("update_interactive_rect", {
      rect: {
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
        scaleFactor: window.devicePixelRatio || 1,
      },
    }).catch(() => {});
  }, []);

  useEffect(() => {
    const el = interactiveRef.current;
    if (!el) return;
    syncBounds();
    const ro = new ResizeObserver(() => {
      requestAnimationFrame(syncBounds);
    });
    ro.observe(el);
    window.addEventListener("resize", syncBounds);
    return () => {
      ro.disconnect();
      window.removeEventListener("resize", syncBounds);
    };
  }, [syncBounds, isExpanded, snapshot.windows.length, toastText]);

  // Initial snapshot + Tauri event listeners
  useEffect(() => {
    if (!isTauri()) return;

    invoke<IslandSnapshot>("get_island_snapshot")
      .then((snap) => setSnapshot(snap))
      .catch(console.error);

    const unlistenPromises = [
      listen<IslandSnapshot>("island-state-updated", (ev) => {
        setSnapshot(ev.payload);
      }),
      listen<boolean>("island-cursor-inside", (ev) => {
        const inside = ev.payload;
        if (inside) {
          if (collapseTimerRef.current) {
            window.clearTimeout(collapseTimerRef.current);
            collapseTimerRef.current = null;
          }
          setIsHovered(true);
        } else {
          if (collapseTimerRef.current) {
            window.clearTimeout(collapseTimerRef.current);
          }
          collapseTimerRef.current = window.setTimeout(() => {
            setIsHovered(false);
          }, 140);
        }
      }),
      listen("island-toggle-pin", () => {
        setIsPinned((prev) => !prev);
      }),
      listen<string>("island-hotkey-switched", (ev) => {
        const wid = ev.payload;
        setFlashedWindowId(wid);
        setHoveredWindowId(wid);
        window.setTimeout(() => {
          setFlashedWindowId((cur) => (cur === wid ? null : cur));
        }, 900);
      }),
    ];

    return () => {
      unlistenPromises.forEach((p) => p.then((un) => un()));
    };
  }, []);

  const handleHoverWindow = useCallback((windowId: string) => {
    if (collapseTimerRef.current) {
      window.clearTimeout(collapseTimerRef.current);
      collapseTimerRef.current = null;
    }
    setIsHovered(true);
    if (windowId) {
      setHoveredWindowId(windowId);
      if (isTauri()) {
        invoke("mark_window_read", { windowId }).catch(() => {});
      }
    }
  }, []);

  const handleSwitchWindow = useCallback(
    async (windowId: string) => {
      if (!isTauri()) return;
      try {
        const res = await invoke<string>("activate_window", { windowId });
        if (res.startsWith("演练模式")) {
          showToast(res);
        } else {
          setIsHovered(false);
          setIsPinned(false);
        }
      } catch (err) {
        showToast(String(err));
      }
    },
    [showToast]
  );

  const handleReplyPermission = useCallback(
    async (
      windowId: string,
      requestId: string,
      sessionId: string,
      reply: "once" | "always" | "reject"
    ) => {
      if (!isTauri()) return;
      try {
        await invoke("reply_permission", {
          windowId,
          requestId,
          sessionId,
          reply,
          message: null,
          restoreFocus: true,
        });
        showToast(
          reply === "reject"
            ? "已在后台拒绝执行"
            : "已在后台放行，Kilo 继续运行中"
        );
      } catch (err) {
        showToast(String(err));
      }
    },
    [showToast]
  );

  const handleReplyQuestion = useCallback(
    async (
      windowId: string,
      requestId: string,
      sessionId: string,
      answers: string[][],
      reject = false
    ) => {
      if (!isTauri()) return;
      try {
        await invoke("reply_question", {
          windowId,
          requestId,
          sessionId,
          answers,
          reject,
          restoreFocus: true,
        });
        showToast(reject ? "已跳过提问" : "已发送选项回复");
      } catch (err) {
        showToast(String(err));
      }
    },
    [showToast]
  );

  const handleSendQuickPrompt = useCallback(
    async (windowId: string, text: string) => {
      if (!isTauri()) return;
      try {
        await invoke("send_quick_prompt", {
          windowId,
          text,
          restoreFocus: true,
        });
        setInputFocused(false);
        showToast("已后台发送给 Kilo Code");
      } catch (err) {
        showToast(String(err));
      }
    },
    [showToast]
  );

  const handleStartDrag = useCallback((e: React.MouseEvent) => {
    if (e.button !== 0 || !isTauri()) return;
    e.preventDefault();
    invoke("start_island_drag").catch(() => {});
  }, []);

  const handleResetPosition = useCallback(() => {
    if (!isTauri()) return;
    invoke("reset_island_position").catch(() => {});
  }, []);

  const handleToggleDemo = useCallback(async () => {
    if (!isTauri()) return;
    try {
      const next = await invoke<IslandSnapshot>("toggle_demo_mode", {
        enabled: null,
      });
      setSnapshot(next);
    } catch (err) {
      console.error(err);
    }
  }, []);

  const activeIndex = useMemo(() => {
    if (!activeSession) return -1;
    return snapshot.windows.findIndex(
      (w) => w.windowId === activeSession.windowId
    );
  }, [snapshot.windows, activeSession]);

  return (
    <div className="island-stage">
      <div
        id="island-interactive"
        ref={interactiveRef}
        className={`dynamic-island ${isExpanded ? "island-open" : "island-collapsed"}`}
        onMouseEnter={() => {
          if (collapseTimerRef.current) {
            window.clearTimeout(collapseTimerRef.current);
            collapseTimerRef.current = null;
          }
          setIsHovered(true);
        }}
        onMouseLeave={() => {
          if (!isPinned && !inputFocused) {
            collapseTimerRef.current = window.setTimeout(() => {
              setIsHovered(false);
            }, 140);
          }
        }}
      >
        <IslandCapsule
          windows={snapshot.windows}
          activeWindowId={activeSession?.windowId ?? null}
          flashedWindowId={flashedWindowId}
          isExpanded={isExpanded}
          isPinned={isPinned}
          demoMode={snapshot.demoMode}
          onHoverWindow={handleHoverWindow}
          onClickWindow={handleSwitchWindow}
          onStartDrag={handleStartDrag}
          onResetPosition={handleResetPosition}
          onTogglePin={() => setIsPinned((p) => !p)}
          onToggleDemo={handleToggleDemo}
        />

        <div className={`island-drawer ${isExpanded ? "drawer-open" : ""}`}>
          {activeSession && (
            <SessionDetailCard
              session={activeSession}
              hotkeyIndex={activeIndex}
              onSwitchWindow={handleSwitchWindow}
              onReplyPermission={handleReplyPermission}
              onReplyQuestion={handleReplyQuestion}
              onSendQuickPrompt={handleSendQuickPrompt}
              onInputFocusChange={setInputFocused}
            />
          )}
        </div>

        {toastText && <div className="island-toast">{toastText}</div>}
      </div>
    </div>
  );
};
export default App;
