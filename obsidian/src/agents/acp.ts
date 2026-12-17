// The Agent Client Protocol (agentclientprotocol.com), as much of it as talking needs: JSON-RPC, a message per line.
import { tr } from "../i18n.ts";
import { environment, Program } from "./process.ts";
import type { Chat, Event, Models } from "./types.ts";

type Waiting = { done: (result: any) => void; failed: (why: Error) => void };

/** What changes between two texts, with the line before and after. */
export function difference(before: string, after: string): string {
  const [a, b] = [before, after].map((t) => (t ? t.split("\n") : [])) as [string[], string[]];
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < Math.min(a.length, b.length) - head && a.at(-1 - tail) === b.at(-1 - tail)) tail++;
  const signed = (sign: string, lines: string[]) => lines.map((l) => `${sign} ${l}`);
  return [
    ...signed(" ", a.slice(Math.max(0, head - 1), head)),
    ...signed("-", a.slice(head, a.length - tail)),
    ...signed("+", b.slice(head, b.length - tail)),
    ...signed(" ", a.slice(a.length - tail, a.length - tail + 1)),
  ].join("\n");
}

/** What a tool would change or run, to decide on it. */
function detail(call: any): string {
  const parts = (call?.content ?? []).flatMap((c: any) =>
    c.type === "diff" ? [difference(String(c.oldText ?? ""), String(c.newText ?? ""))] : c.content?.text ? [c.content.text] : []);
  const command = call?.rawInput?.command;
  return [...(command ? [String(command)] : []), ...parts].join("\n").slice(0, 4000);
}

export class AcpChat implements Chat {
  readonly #program: Program;
  readonly #waiting = new Map<number, Waiting>();
  /** Questions of the agent's that the user hasn't answered. */
  readonly #permissions = new Set<(id: string | null) => void>();
  #last = 0;
  #session = "";
  #models: Models = { current: "", options: [] };
  #on: ((e: Event) => void) | null = null;

  static async start(path: string, args: string[], folder: string): Promise<AcpChat> {
    const chat = new AcpChat(path, args, folder);
    try {
      await chat.#ask("initialize", { protocolVersion: 1, clientCapabilities: {}, clientInfo: { name: "transcriber-obsidian", version: "0.1.1" } });
      const session = await chat.#ask("session/new", { cwd: folder, mcpServers: [] });
      chat.#session = session.sessionId;
      const all = session.models?.availableModels ?? [];
      chat.#models = {
        current: session.models?.currentModelId ?? "",
        options: all.map((m: any) => ({ id: m.modelId, name: m.name ?? m.modelId })),
      };
      return chat;
    } catch (e) {
      chat.close();
      throw e;
    }
  }

  private constructor(path: string, args: string[], folder: string) {
    this.#program = new Program(path, args, { cwd: folder, env: environment(path) }, {
      line: (m) => this.#hear(m),
      end: (why) => {
        for (const w of this.#waiting.values()) w.failed(why);
        this.#waiting.clear();
      },
    });
  }

  #ask(method: string, params: unknown): Promise<any> {
    return new Promise((done, failed) => {
      if (this.#program.ended) return failed(this.#program.ended);
      const id = ++this.#last;
      this.#waiting.set(id, { done, failed });
      this.#program.send({ jsonrpc: "2.0", id, method, params });
    });
  }

  #hear(m: any): void {
    if (m.method === undefined) {
      const waiting = this.#waiting.get(m.id);
      this.#waiting.delete(m.id);
      if (m.error) waiting?.failed(new Error(m.error.data?.message ?? m.error.message ?? "?"));
      else waiting?.done(m.result);
    } else if (m.method === "session/update") this.#update(m.params?.update);
    else if (m.method === "session/request_permission") this.#permission(m.id, m.params);
    else if (m.id !== undefined) {
      // reading files for it, or running things, was never offered
      this.#program.send({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "not offered" } });
    }
  }

  #update(u: any): void {
    if (u?.sessionUpdate === "agent_message_chunk" && u.content?.type === "text") this.#on?.({ type: "text", text: u.content.text });
    if (u?.sessionUpdate === "tool_call") this.#on?.({ type: "tool", title: u.title ?? u.kind ?? "?" });
  }

  #permission(id: number, params: any): void {
    const answer = (option: string | null) => {
      if (!this.#permissions.delete(answer)) return;
      const outcome = option === null ? { outcome: "cancelled" } : { outcome: "selected", optionId: option };
      this.#program.send({ jsonrpc: "2.0", id, result: { outcome } });
    };
    this.#permissions.add(answer);
    if (!this.#on) return answer(null);
    this.#on({
      type: "permission",
      title: params.toolCall?.title ?? tr("Usar una herramienta", "Use a tool"),
      detail: detail(params.toolCall),
      options: (params.options ?? []).map((o: any) => ({ id: o.optionId, name: o.name, allows: String(o.kind).startsWith("allow") })),
      answer,
    });
  }

  async ask(text: string, on: (e: Event) => void): Promise<"done" | "cancelled"> {
    if (this.#on) throw new Error("one question at a time");
    this.#on = on;
    try {
      const r = await this.#ask("session/prompt", { sessionId: this.#session, prompt: [{ type: "text", text }] });
      return r?.stopReason === "cancelled" ? "cancelled" : "done";
    } finally {
      this.#on = null;
      for (const answer of [...this.#permissions]) answer(null);
    }
  }

  cancel(): void {
    for (const answer of [...this.#permissions]) answer(null);
    this.#program.send({ jsonrpc: "2.0", method: "session/cancel", params: { sessionId: this.#session } });
  }

  async models(): Promise<Models> {
    return this.#models;
  }

  async setModel(id: string): Promise<void> {
    await this.#ask("session/set_model", { sessionId: this.#session, modelId: id });
    this.#models = { ...this.#models, current: id };
  }

  close(): void {
    this.#program.kill();
  }
}
