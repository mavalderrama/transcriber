// Claude Code as it's installed, with its own sign-in.
import { tr } from "../i18n.ts";
import { environment, locate, missing, Program, runOnce } from "./process.ts";
import type { Agent, Chat, Event, Models } from "./types.ts";

/** With a key it would be charged apart, rather than to the plan; and it isn't running inside another. */
const WITHOUT = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"];
/** None of the user's settings, servers or hooks; and what would need a permission isn't done. */
const ALONE = ["--strict-mcp-config", "--setting-sources", "", "--permission-prompts", "none"];
const ONCE = ["-p", "--output-format", "json", "--tools", "", ...ALONE, "--no-session-persistence"];
const TALK = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
  "--include-partial-messages", "--tools", "Read,Grep,Glob", ...ALONE];
const MODELS = [["fable", "Fable"], ["opus", "Opus"], ["sonnet", "Sonnet"], ["haiku", "Haiku"]] as const;

export function claude(program = "claude"): Agent {
  const path = () => locate(program);
  const found = () => {
    const at = path();
    if (!at) throw missing("Claude Code");
    return at;
  };
  return {
    id: "claude",
    name: "Claude Code",
    path,
    destination: async () => "Anthropic",
    async summarise(prompt, signal) {
      let result: { is_error: boolean; result: string } | null = null;
      const at = found();
      const { why } = await runOnce(at, ONCE, prompt, { env: environment(at, WITHOUT), signal }, (m) => {
        if (m.type === "result") result = m;
      });
      const r = result as { is_error: boolean; result: string } | null;
      if (!r || r.is_error) throw new Error(r?.result || why);
      return r.result;
    },
    chat: async (folder) => new ClaudeChat(found(), folder),
  };
}

type Asked = { on: (e: Event) => void; done: (how: "done" | "cancelled") => void; failed: (why: Error) => void };

class ClaudeChat implements Chat {
  readonly #path: string;
  readonly #folder: string;
  #program: Program | null = null;
  #asked: Asked | null = null;
  #cancelled = false;
  #over: Error | null = null;
  #model = "";
  /** To go on with the same conversation in another process. */
  #session = "";

  constructor(path: string, folder: string) {
    (this.#path = path), (this.#folder = folder);
  }

  ask(text: string, on: (e: Event) => void): Promise<"done" | "cancelled"> {
    return new Promise((done, failed) => {
      if (this.#over) return failed(this.#over);
      if (this.#asked) return failed(new Error("one question at a time"));
      (this.#asked = { on, done, failed }), (this.#cancelled = false);
      this.#program ??= this.#start();
      this.#program.send({ type: "user", message: { role: "user", content: [{ type: "text", text }] } });
    });
  }

  #start(): Program {
    const args = [...TALK, ...(this.#model ? ["--model", this.#model] : []), ...(this.#session ? ["--resume", this.#session] : [])];
    const program: Program = new Program(this.#path, args, { cwd: this.#folder, env: environment(this.#path, WITHOUT) }, {
      line: (m) => this.#program === program && this.#hear(m),
      end: (why) => {
        if (this.#program === program) this.#end(why);
      },
    });
    return program;
  }

  #hear(m: any): void {
    if (typeof m.session_id === "string") this.#session = m.session_id;
    const asked = this.#asked;
    if (!asked) return;
    if (m.type === "stream_event" && m.event?.delta?.type === "text_delta") asked.on({ type: "text", text: m.event.delta.text });
    if (m.type === "assistant") {
      for (const part of m.message?.content ?? []) {
        if (part.type === "tool_use") {
          const what = part.input?.file_path ?? part.input?.pattern ?? "";
          asked.on({ type: "tool", title: `${part.name}${what ? `: ${what}` : ""}` });
        }
      }
    }
    if (m.type === "result") {
      this.#asked = null;
      if (this.#cancelled) asked.done("cancelled");
      else if (m.is_error) asked.failed(new Error(m.result || tr("Claude Code falló.", "Claude Code failed.")));
      else asked.done("done");
    }
  }

  #end(why: Error): void {
    this.#over ??= why;
    const asked = this.#asked;
    this.#asked = null;
    asked?.failed(why);
  }

  cancel(): void {
    if (!this.#asked) return;
    this.#cancelled = true;
    this.#program?.send({ type: "control_request", request_id: crypto.randomUUID(), request: { subtype: "interrupt" } });
  }

  async models(): Promise<Models> {
    const usual = { id: "", name: tr("El habitual", "The usual one") };
    return { current: this.#model, options: [usual, ...MODELS.map(([id, name]) => ({ id, name }))] };
  }

  async setModel(id: string): Promise<void> {
    if (id === this.#model || this.#asked) return;
    this.#model = id;
    const old = this.#program;
    this.#program = null; // the next question starts another, which goes on with this one
    old?.kill();
  }

  close(): void {
    const program = this.#program;
    this.#end(new Error("closed"));
    program?.kill();
  }
}

