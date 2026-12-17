// Hermes Agent, as the user has it set up.
import { AcpChat } from "./acp.ts";
import { environment, locate, missing, runOnce, usedATool } from "./process.ts";
import { execFile } from "node:child_process";
import type { Agent } from "./types.ts";

/**
 * One answer, without its memory or the user's rules. An empty list of tools would mean all of them, so it gets the one
 * that only asks the user something; and if it used any, it's stopped.
 */
const ONCE = ["chat", "--oneshot", "-Q", "--ignore-rules", "--source", "tool", "-t", "clarify", "--format", "stream-json",
  "--query-file", "-"];
const NAMES: Record<string, string> = { openrouter: "OpenRouter", anthropic: "Anthropic", openai: "OpenAI", nous: "Nous Portal", ollama: "Ollama" };

export function hermes(program = "hermes"): Agent {
  const path = () => locate(program);
  const found = () => {
    const at = path();
    if (!at) throw missing("Hermes");
    return at;
  };
  const setting = (name: string) => new Promise<string>((done) => {
    const at = found();
    execFile(at, ["config", "get", name], { env: environment(at), timeout: 20_000 }, (e, out) => done(e ? "" : out.trim().split("\n").at(-1)!.trim()));
  });
  return {
    id: "hermes",
    name: "Hermes",
    path,
    async destination(chosen) {
      const told = /^([^:]+):(.+)$/.exec(chosen ?? "");
      const [provider, model] = told ? [told[1]!, told[2]!] : await Promise.all([setting("model.provider"), setting("model.default")]);
      const at = provider === "custom" ? await setting("model.base_url") : NAMES[provider] ?? provider;
      return [at, model].filter(Boolean).join(" · ") || "?";
    },
    async summarise(prompt, signal) {
      let result: { exit_code: number; text: string } | null = null;
      const at = found();
      const { code, why } = await runOnce(at, ONCE, prompt, { env: environment(at), signal }, (m) => {
        if (m.type === "tool_use") throw usedATool(String(m.name));
        if (m.type === "result") result = m;
      });
      const r = result as { exit_code: number; text: string } | null;
      if (!r || r.exit_code !== 0 || code !== 0) throw new Error(r?.text || why);
      return r.text;
    },
    async chat(folder) {
      return AcpChat.start(found(), ["acp"], folder);
    },
  };
}
