import assert from "node:assert/strict";
import { test } from "node:test";
import { AgentIslandPlugin } from "./agent-island.js";

test("same workspace keeps separate conversations and routes prompts to the selected session", async () => {
  const sockets = [];
  const requests = [];
  const original = globalThis.WebSocket;
  const originalForce = process.env.AGENT_ISLAND_FORCE;
  process.env.AGENT_ISLAND_FORCE = '1';
  class FakeSocket extends EventTarget {
    static OPEN = 1;
    readyState = 1;
    snapshots = [];
    constructor() {
      super();
      sockets.push(this);
      queueMicrotask(() => this.dispatchEvent(new Event("open")));
    }
    send(data) { this.snapshots.push(JSON.parse(data)); }
    close() { this.readyState = 3; this.dispatchEvent(new Event("close")); }
  }
  globalThis.WebSocket = FakeSocket;
  try {
    const hooks = await AgentIslandPlugin({
      directory: process.cwd(),
      client: { _client: {
        get: async () => ({ data: [] }),
        post: async (request) => { requests.push(request); return { data: {} }; },
      } },
    });
    const event = (type, properties) => hooks.event({ event: { type, properties } });
    const message = (id, text) => hooks["chat.message"](
      { sessionID: id, messageID: "msg-" + id }, { parts: [{ type: "text", text }] },
    );
    await message("first", "first prompt");
    await message("second", "second prompt");
    await event("permission.asked", { id: "permission-first", sessionID: "first" });
    await event("message.part.updated", {
      part: { sessionID: "second", messageID: "reply", id: "part", type: "text", text: "second answer" },
    });
    await new Promise((resolve) => setTimeout(resolve, 90));
    const active = sockets.filter((socket) => socket.readyState === 1);
    assert.equal(active.length, 2);
    const first = active.find((socket) => socket.snapshots.at(-1).sessionId === "first");
    const second = active.find((socket) => socket.snapshots.at(-1).sessionId === "second");
    assert.ok(first && second);
    assert.notEqual(first.snapshots.at(-1).windowId, second.snapshots.at(-1).windowId);
    assert.deepEqual(first.snapshots.at(-1).recentMessages.map((message) => message.text), ["first prompt"]);
    assert.deepEqual(second.snapshots.at(-1).recentMessages.map((message) => message.text), ["second prompt", "second answer"]);
    assert.equal(first.snapshots.at(-1).pendingPermission.requestId, "permission-first");
    assert.equal(second.snapshots.at(-1).pendingPermission, null);
    first.dispatchEvent(new MessageEvent("message", {
      data: JSON.stringify({ type: "send_prompt", sessionId: "first", text: "follow-up" }),
    }));
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(requests.at(-1).path.id, "first");
    second.dispatchEvent(new MessageEvent("message", {
      data: JSON.stringify({ type: "send_prompt", sessionId: "first", text: "wrong connection" }),
    }));
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(requests.length, 1);

    const firstWindow = first.snapshots.at(-1).windowId;
    first.close();
    await new Promise((resolve) => setTimeout(resolve, 2600));
    const reconnected = sockets.find((socket) =>
      socket !== first && socket.readyState === 1 && socket.snapshots.at(-1).windowId === firstWindow
    );
    assert.ok(reconnected);
    assert.deepEqual(reconnected.snapshots.at(-1).recentMessages.map((message) => message.text),
      ["first prompt", "follow-up"]);
    assert.equal(second.snapshots.at(-1).sessionId, "second");

    await event("session.deleted", { info: { id: "first" } });
    assert.equal(reconnected.readyState, 3);
    assert.equal(second.readyState, 1);
    await event("server.instance.disposed", {});
    assert.equal(second.readyState, 3);
  } finally {
    globalThis.WebSocket = original;
    if (originalForce === undefined) delete process.env.AGENT_ISLAND_FORCE;
    else process.env.AGENT_ISLAND_FORCE = originalForce;
  }
});
