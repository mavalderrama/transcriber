import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, test } from "node:test";
import { difference } from "../src/agents/acp.ts";
import { claude } from "../src/agents/claude.ts";
import { hermes } from "../src/agents/hermes.ts";
import { available, whereabouts } from "../src/agents/available.ts";
import { other } from "../src/agents/other.ts";
import { environment, locate, words } from "../src/agents/process.ts";
import type { Agent, Chat, Event } from "../src/agents/types.ts";

const home = mkdtempSync(join(tmpdir(), "transcriber-agents-"));
after(() => rmSync(home, { recursive: true }));
/** The stand-ins, as programs: Node may not be where a bare environment looks. */
function program(name: string): string {
  const path = join(home, name);
  writeFileSync(path, `#!/bin/sh\nexec "${process.execPath}" "${resolve(import.meta.dirname, name)}.mjs" "$@"\n`);
  chmodSync(path, 0o755);
  return path;
}
const [fakeClaude, fakeAcp] = [program("fake-claude"), program("fake-acp")];
const agents: [string, Agent][] = [
  ["claude", claude(fakeClaude)],
  ["hermes", hermes(fakeAcp)],
  ["other", other({ name: "Otro", command: `"${fakeAcp}" --plain` })],
];

async function ask(chat: Chat, text: string, on: (e: Event) => void = () => {}) {
  let said = "";
  const how = await chat.ask(text, (e) => {
    if (e.type === "text") said += e.text;
    on(e);
  });
  return { said, how };
}

for (const [name, agent] of agents) {
  test(`${name}: a conversation goes on from one question to the next`, async () => {
    const chat = await agent.chat(home);
    assert.deepEqual(await ask(chat, "hola"), { said: "turno 1: hola", how: "done" });
    assert.deepEqual(await ask(chat, "¿y?\n«sí»"), { said: "turno 2: ¿y?\n«sí»", how: "done" });
    chat.close();
  });

  test(`${name}: an answer is stopped, and the conversation isn't`, async () => {
    const chat = await agent.chat(home);
    const stopped = await ask(chat, "SLOW", (e) => e.type === "text" && chat.cancel());
    assert.deepEqual(stopped, { said: "poco a ", how: "cancelled" });
    assert.equal((await ask(chat, "sigue")).said, "turno 2: sigue");
    chat.close();
  });

  test(`${name}: it's seen using its tools`, async () => {
    const chat = await agent.chat(home);
    const used: string[] = [];
    await ask(chat, "TOOL", (e) => e.type === "tool" && used.push(e.title));
    assert.match(used.join(), /nota\.md/);
    chat.close();
  });

  test(`${name}: what fails says why, and dying halfway is a failure`, async () => {
    const chat = await agent.chat(home);
    await assert.rejects(ask(chat, "LIMIT"), /limit|no credit/);
    assert.equal((await ask(chat, "hola")).how, "done"); // it's still there
    await assert.rejects(ask(chat, "CRASH"), /it broke/);
    await assert.rejects(ask(chat, "hola"));
    chat.close();
  });

  test(`${name}: closing it ends what was being asked`, async () => {
    const chat = await agent.chat(home);
    const asking = assert.rejects(ask(chat, "SLOW"));
    await new Promise((r) => setTimeout(r, 200));
    chat.close();
    await asking;
  });

  test(`${name}: a summary that fails says why, and can be given up`, async () => {
    await assert.rejects(agent.summarise("## LIMIT", new AbortController().signal), /limit|no credit/);
    await assert.rejects(agent.summarise("## CRASH", new AbortController().signal), /it broke/);
    const stop = new AbortController();
    const start = Date.now();
    setTimeout(() => stop.abort(), 300);
    await assert.rejects(agent.summarise("## SLOW", stop.signal));
    assert.ok(Date.now() - start < 5000);
  });

  test(`${name}: one that isn't there says so`, async () => {
    const gone = name === "claude" ? claude("/no/claude") : name === "hermes" ? hermes("/no/hermes") : other({ name: "x", command: "/no/x acp" });
    assert.equal(gone.path(), null);
    await assert.rejects(gone.chat(home));
    await assert.rejects(gone.summarise("## x", new AbortController().signal));
  });
}

const started = (answer: string) => JSON.parse(answer.split("\n")[1]!) as { args: string[]; env: string[]; cwd: string; length: number };

test("claude summarises with no tools nor settings, with the plan and not a key, away from the notes", async () => {
  process.env.ANTHROPIC_API_KEY = "sk-x";
  process.env.CLAUDECODE = "1";
  const how = started(await claude(fakeClaude).summarise("## hola", new AbortController().signal));
  delete process.env.ANTHROPIC_API_KEY;
  delete process.env.CLAUDECODE;
  const value = (flag: string) => how.args[how.args.indexOf(flag) + 1];
  assert.deepEqual([value("--tools"), value("--setting-sources"), value("--permission-prompts")], ["", "", "none"]);
  assert.ok(how.args.includes("--strict-mcp-config") && how.args.includes("--no-session-persistence"));
  assert.ok(!how.args.some((a) => /dangerously|bypass/i.test(a)));
  assert.deepEqual([how.env, how.length], [[], 7]);
  assert.ok(!how.cwd.startsWith(home) && !existsSync(how.cwd), how.cwd); // a folder of its own, which is gone
});

test("claude can only read in a conversation, and it's told which model", async () => {
  const chat = await claude(fakeClaude).chat(home);
  const before = (await ask(chat, "ARGS")).said;
  assert.match(before, /--tools Read,Grep,Glob /);
  assert.doesNotMatch(before, /Bash|Edit|Write|--model/);
  assert.ok((await chat.models()).options.some((m) => m.id === "haiku"));
  await chat.setModel("haiku");
  assert.match((await ask(chat, "ARGS")).said, /--model haiku/);
  chat.close();
});

test("hermes summarises without its memory, and with no tool that does anything", async () => {
  const how = started(await hermes(fakeAcp).summarise("## hola", new AbortController().signal));
  const value = (flag: string) => how.args[how.args.indexOf(flag) + 1];
  assert.equal(value("-t"), "clarify"); // an empty list would be all of them
  assert.ok(how.args.includes("--ignore-rules") && how.args.includes("--oneshot"));
  assert.ok(!how.args.some((a) => /yolo|accept-hooks/i.test(a)));
  assert.ok(!existsSync(how.cwd));
  // and if it used one anyway, it's stopped
  await assert.rejects(hermes(fakeAcp).summarise("## TOOL", new AbortController().signal), /terminal/);
});

test("another agent summarises too, and is stopped if it uses a tool", async () => {
  const agent = agents[2]![1];
  assert.equal(await agent.summarise("## hola", new AbortController().signal), "## Resumen\nHecho.");
  await assert.rejects(agent.summarise("## TOOL", new AbortController().signal), /nota\.md/);
  await assert.rejects(agent.summarise("## ASK", new AbortController().signal), /nota\.md/);
});

test("a permission is the user's to give, and nobody's answer is a no", async () => {
  const chat = await hermes(fakeAcp).chat(home);
  let seen: Event | null = null;
  const yes = await ask(chat, "ASK", (e) => {
    if (e.type === "permission") (seen = e), e.answer("yes");
  });
  assert.equal(yes.said, 'elegido {"outcome":"selected","optionId":"yes"}');
  const asked = seen as unknown as Extract<Event, { type: "permission" }>;
  assert.deepEqual(asked.options.map((o) => [o.id, o.allows]), [["yes", true], ["no", false]]);
  assert.ok(asked.title.includes("nota.md") && asked.detail.includes("- jueves") && asked.detail.includes("+ viernes"));
  const none = await ask(chat, "ASK", (e) => e.type === "permission" && e.answer(null));
  assert.equal(none.said, 'elegido {"outcome":"cancelled"}');
  chat.close();
});

test("what a permission would change is shown without the rest", () => {
  const before = "título\nuno\ndos\ntres\ncuatro\nfin";
  assert.equal(difference(before, before.replace("tres", "TRES")), "  dos\n- tres\n+ TRES\n  cuatro");
  assert.equal(difference("", "a\nb"), "+ a\n+ b");
  assert.equal(difference("a\nb", ""), "- a\n- b");
  assert.equal(difference("a\na", "a\na\na"), "  a\n+ a");
  // two changes far apart are both seen
  const two = difference("a\nb\nc\nd\ne", "A\nb\nc\nd\nE");
  for (const line of ["- a", "+ A", "- e", "+ E"]) assert.ok(two.split("\n").includes(line), two);
});

test("several permissions at once are each answered on their own", async () => {
  const chat = await hermes(fakeAcp).chat(home);
  const asked: Extract<Event, { type: "permission" }>[] = [];
  const both = await ask(chat, "TWICE", (e) => {
    if (e.type === "permission" && asked.push(e) === 2) (asked[1]!.answer("no"), asked[0]!.answer("yes"), asked[0]!.answer("no"));
  });
  assert.equal(both.said, "dos.md:no uno.md:yes");
  // stopping answers all that are left
  const stopped = ask(chat, "TWICE", (e) => e.type === "permission" && asked.push(e) === 4 && chat.cancel());
  assert.equal((await stopped).said, "uno.md:nada dos.md:nada");
  chat.close();
});

test("an agent isn't given what wasn't offered", async () => {
  const chat = await hermes(fakeAcp).chat(home);
  assert.equal((await ask(chat, "FILE")).said, "código -32601");
  chat.close();
});

test("hermes's models are its own, and changing one is for that conversation", async () => {
  const chat = await hermes(fakeAcp).chat(home);
  const { current, options } = await chat.models();
  assert.deepEqual([current, options.map((o) => o.name)], ["openrouter:deepseek/v4", ["DeepSeek", "Qwen"]]);
  await chat.setModel("ollama:qwen");
  assert.equal((await ask(chat, "MODEL")).said, "ollama:qwen");
  chat.close();
  const plain = await agents[2]![1].chat(home);
  assert.deepEqual((await plain.models()).options, []);
  plain.close();
});

test("where the text goes is known beforehand", async () => {
  assert.equal(await claude(fakeClaude).destination(), "Anthropic");
  assert.equal(await hermes(fakeAcp).destination(), "OpenRouter · deepseek/deepseek-v4");
  assert.match(await agents[2]![1].destination(), /fake-acp/);
  // another model may be somewhere else
  assert.equal(await hermes(fakeAcp).destination("ollama:qwen:7b"), "Ollama · qwen:7b");
  assert.equal(await hermes(fakeAcp).destination("openrouter:deepseek/deepseek-v4"), "OpenRouter · deepseek/deepseek-v4");
  assert.equal(await claude(fakeClaude).destination("haiku"), "Anthropic");
});

test("programs are found where they get installed, even if the shell isn't asked", () => {
  assert.equal(locate("fake-acp", [home]), fakeAcp);
  assert.equal(locate("sh", []), "/bin/sh");
  assert.equal(locate("no-such-program", [home]), null);
  assert.equal(locate(home), null); // a folder isn't a program
  assert.match(environment("/x/claude").PATH!, /\.local\/bin.*\/opt\/homebrew\/bin/);
});

test("the ones there are: the two known, where the user says they are, and the user's own", () => {
  const paths = (claude: string, hermes: string) =>
    available({ paths: { claude, hermes }, others: [{ name: "Otro", command: `"${fakeAcp}" acp` }] }).map((a) => [a.id, a.path()]);
  assert.deepEqual(paths(fakeClaude, fakeAcp), [["claude", fakeClaude], ["hermes", fakeAcp], ["other:Otro", fakeAcp]]);
  // as it may get pasted
  assert.deepEqual(paths(`  '${fakeClaude}'\n`, ` "${fakeAcp}" `).slice(0, 2), [["claude", fakeClaude], ["hermes", fakeAcp]]);
  // a wrong one isn't replaced by another that happens to be there
  assert.deepEqual(paths("/no/claude", home).slice(0, 2), [["claude", null], ["hermes", null]]);
});

test("the settings say where each one is, or what to do about it", async () => {
  const said = (claude: string) => {
    const of = { paths: { claude, hermes: "" }, others: [{ name: "Otro", command: "/no/x acp" }] };
    const all = available(of);
    return [whereabouts(all[0]!, of), whereabouts(all[2]!, of)];
  };
  assert.equal(said(fakeClaude)[0], fakeClaude);
  assert.match(said("/no/claude")[0]!, /en esa ruta/);
  // only those with a field for it are told to fill it
  const none = { ...claude("/no/claude") };
  assert.match(whereabouts(none, { paths: { claude: " ", hermes: "/x" }, others: [] }), /escribe su ruta/);
  assert.doesNotMatch(said(fakeClaude)[1]!, /ruta/);
  // it may be somewhere else: that it isn't installed isn't known
  await assert.rejects(none.summarise("x", new AbortController().signal), /no se encuentra.*ajustes/);
});

test("with no path they're looked for as usual", () => {
  const before = process.env.PATH;
  const bin = join(home, "bin");
  mkdirSync(bin);
  for (const name of ["claude", "hermes"]) {
    writeFileSync(join(bin, name), "#!/bin/sh\n");
    chmodSync(join(bin, name), 0o755);
  }
  process.env.PATH = bin;
  try {
    const found = available({ paths: { claude: "", hermes: "  " }, others: [] }).map((a) => a.path());
    assert.deepEqual(found, [join(bin, "claude"), join(bin, "hermes")]);
  } finally {
    process.env.PATH = before;
  }
});

test("a path can start at the user's folder", () => {
  const inside = mkdtempSync(join(tmpdir(), "transcriber-home-"));
  const before = process.env.HOME;
  process.env.HOME = inside;
  try {
    writeFileSync(join(homedir(), "claude"), "#!/bin/sh\n");
    chmodSync(join(inside, "claude"), 0o755);
    assert.equal(available({ paths: { claude: "~/claude", hermes: "" }, others: [] })[0]!.path(), join(inside, "claude"));
  } finally {
    process.env.HOME = before;
    rmSync(inside, { recursive: true });
  }
});

test("a program gets what is installed next to it, like nvm's Node", async () => {
  const bin = join(home, "nvm");
  mkdirSync(bin);
  writeFileSync(join(bin, "only-here"), `#!/bin/sh\nexec "${process.execPath}" "$@"\n`);
  for (const [name, fake] of [["claude", "fake-claude"], ["hermes", "fake-acp"]] as const) {
    writeFileSync(join(bin, name), `#!/bin/sh\nexec only-here "${resolve(import.meta.dirname, fake)}.mjs" "$@"\n`);
  }
  for (const name of ["only-here", "claude", "hermes"]) chmodSync(join(bin, name), 0o755);
  const all = available({
    paths: { claude: join(bin, "claude"), hermes: join(bin, "hermes") },
    others: [{ name: "Otro", command: `"${join(bin, "hermes")}" --plain` }],
  });
  // before starting any: a mistake here mustn't reach the ones really installed
  assert.deepEqual(all.map((a) => a.path()), ["claude", "hermes", "hermes"].map((name) => join(bin, name)));
  for (const agent of all) {
    assert.match(await agent.summarise("## hola", new AbortController().signal), /hola|Resumen/, agent.id);
    const chat = await agent.chat(home);
    assert.equal((await ask(chat, "hola")).said, "turno 1: hola");
    chat.close();
  }
  assert.equal(await all[1]!.destination(), "OpenRouter · deepseek/deepseek-v4");
});

test("a program is ended in Obsidian too, where timers are the browser's", async () => {
  const usual = globalThis.setTimeout;
  const chat = await hermes(fakeAcp).chat(home);
  const asking = assert.rejects(ask(chat, "SLOW"));
  globalThis.setTimeout = ((f: () => void, ms: number) => (usual(f, ms).unref(), 1)) as unknown as typeof setTimeout;
  try {
    chat.close();
  } finally {
    globalThis.setTimeout = usual;
  }
  await asking;
});

test("a command is split as a shell would, and nothing else of a shell", () => {
  assert.deepEqual(words(`"/a b/c" acp --x='1 2' y\\ z`), ["/a b/c", "acp", "--x=1 2", "y z"]);
  assert.deepEqual(words("a; rm $(x) `y`"), ["a;", "rm", "$(x)", "`y`"]);
  assert.deepEqual(words("  "), []);
});
