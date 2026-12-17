// Running agents' programs. Obsidian doesn't have the terminal's environment, so they're looked for where they get installed.
import { type ChildProcessWithoutNullStreams, spawn } from "node:child_process";
import { accessSync, constants, statSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { dirname, isAbsolute, join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as later } from "node:timers"; // the one around is the browser's
import { tr } from "../i18n.ts";

const PLACES = [
  join(homedir(), ".local/bin"),
  join(homedir(), ".claude/local"),
  join(homedir(), ".bun/bin"),
  "/opt/homebrew/bin",
  "/usr/local/bin",
  "/usr/bin",
  "/bin",
];

function folders(): string[] {
  return [...new Set([...(process.env.PATH ?? "").split(":").filter(Boolean), ...PLACES])];
}

/** A program's full path, if it's there. */
export function locate(program: string, first: string[] = []): string | null {
  const home = program.replace(/^~(?=\/)/, homedir());
  const all = isAbsolute(home) ? [home] : [...first, ...folders()].map((f) => join(f, home));
  return all.find((path) => {
    try {
      accessSync(path, constants.X_OK);
      return statSync(path).isFile();
    } catch {
      return false;
    }
  }) ?? null;
}

/** What a program runs with. It may need others installed next to it, like the Node of one that came with npm. */
export function environment(path: string, without: string[] = []): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...process.env, PATH: [...new Set([dirname(path), ...folders()])].join(":") };
  for (const name of without) delete env[name];
  return env;
}

/** A command's words, with quotes and backslashes. It isn't run by a shell: nothing else has a meaning. */
export function words(command: string): string[] {
  const out: string[] = [];
  let word: string | null = null;
  let quote = "";
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    if (quote) {
      if (c === quote) quote = "";
      else word += c;
    } else if (c === '"' || c === "'") {
      (quote = c), (word ??= "");
    } else if (c === "\\" && i + 1 < command.length) word = (word ?? "") + command[++i];
    else if (/\s/.test(c)) {
      if (word !== null) out.push(word);
      word = null;
    } else word = (word ?? "") + c;
  }
  if (word !== null) out.push(word);
  return out;
}

export const missing = (name: string) => new Error(tr("{} no se encuentra en esta Mac. Puedes indicar dónde está en los ajustes del plugin.", "{} can't be found on this Mac. You can say where it is in the plugin's settings.", name));

/** A program that talks in lines of JSON. */
export class Program {
  readonly #child: ChildProcessWithoutNullStreams;
  #errors = "";
  /** Why it ended, once it has. */
  ended: Error | null = null;

  constructor(
    path: string,
    args: string[],
    how: { cwd: string; env: NodeJS.ProcessEnv },
    on: { line: (message: any) => void; end: (why: Error, code: number | null) => void },
  ) {
    // in a group of its own, so that what it starts ends with it
    this.#child = spawn(path, args, { ...how, detached: true, stdio: "pipe" });
    const end = (why: string, code: number | null) => {
      if (this.ended) return;
      this.ended = new Error(why);
      on.end(this.ended, code);
    };
    this.#child.stderr.on("data", (part) => (this.#errors = (this.#errors + part).slice(-2000)));
    this.#child.stdin.on("error", () => {}); // it ended first, which is told below
    this.#child.on("error", (e) => end(e.message, null));
    this.#child.on("close", (code) => {
      const last = this.#errors.trim().split("\n").slice(-3).join(" ").slice(-300);
      end(last || tr("El agente se cerró.", "The agent ended."), code);
    });
    createInterface({ input: this.#child.stdout }).on("line", (line) => {
      let message: unknown;
      try {
        message = JSON.parse(line);
      } catch {
        return; // some say other things too
      }
      if (message && typeof message === "object") on.line(message);
    });
  }

  send(message: unknown): void {
    if (!this.ended) this.#child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  /** Gives it all it has to read. */
  give(text: string): void {
    this.#child.stdin.end(text);
  }

  kill(): void {
    const signal = (name: NodeJS.Signals) => {
      try {
        if (this.#child.pid && !this.ended) process.kill(-this.#child.pid, name);
      } catch {
        // it's gone already
      }
    };
    signal("SIGTERM");
    later(() => signal("SIGKILL"), 2000).unref();
  }
}

/** Runs a program to its end with something to read. `on` gets its lines, and can stop it by throwing. */
export async function runOnce(
  path: string,
  args: string[],
  input: string,
  how: { env: NodeJS.ProcessEnv; signal: AbortSignal },
  on: (message: any) => void,
): Promise<{ code: number | null; why: string }> {
  return inAFolder((cwd) => new Promise((done, failed) => {
    if (how.signal.aborted) return failed(new Error("cancelled"));
    let stopped: unknown = null;
    const stop = (why: unknown) => {
      stopped ??= why;
      program.kill();
    };
    const given = () => stop(new Error("cancelled"));
    const program = new Program(path, args, { cwd, env: how.env }, {
      line: (message) => {
        try {
          if (!stopped) on(message);
        } catch (e) {
          stop(e);
        }
      },
      end: (why, code) => {
        how.signal.removeEventListener("abort", given);
        if (stopped) failed(stopped);
        else done({ code, why: why.message });
      },
    });
    how.signal.addEventListener("abort", given);
    program.give(input);
  }));
}

/** An empty folder while something is done: there's nothing around for an agent to see. */
export async function inAFolder<T>(work: (folder: string) => Promise<T>): Promise<T> {
  const folder = await mkdtemp(join(tmpdir(), "transcriber-"));
  try {
    return await work(folder);
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
}

export const usedATool = (what: string) =>
  new Error(tr("El agente intentó usar «{}» al resumir, y se detuvo.", "The agent tried to use “{}” to summarise, and was stopped.", what));
