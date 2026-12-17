import { ItemView, MarkdownRenderer, Notice, setIcon, type TFile, type WorkspaceLeaf } from "obsidian";
import { missing } from "./agents/process.ts";
import type { Agent, Chat, Event, Models } from "./agents/types.ts";
import { tr } from "./i18n.ts";
import type TranscriberPlugin from "./main.ts";
import { addAtEnd, harmless } from "./note.ts";
import { actionsQuestion, question } from "./summary.ts";
import type { Mode } from "./sync.ts";

export const VIEW = "transcriber-panel";

type Permission = Extract<Event, { type: "permission" }>;

interface Message {
  asked: string;
  answer: string;
  tools: string[];
  /** Those without an answer yet: there can be several. */
  permissions: Permission[];
  /** asking, done, cancelled, or what went wrong. */
  state: "asking" | "done" | "cancelled" | { problem: string };
}

/** A conversation with one agent, for as long as the panel is open. */
interface Talk {
  chat: Chat | null;
  starting: Promise<Chat> | null;
  models: Models | null;
  messages: Message[];
  /** The note it was last given, as it was. */
  given: string;
}

export class PanelView extends ItemView {
  readonly #plugin: TranscriberPlugin;
  readonly #talks = new Map<string, Talk>();
  readonly #closed = new Set<string>();
  #query = "";
  #file: TFile | null = null;
  #attached = true;
  #calls!: HTMLElement;
  #work!: HTMLElement;
  #agent!: HTMLElement;
  #said!: HTMLElement;
  #input!: HTMLTextAreaElement;
  #waiting = false;

  constructor(leaf: WorkspaceLeaf, plugin: TranscriberPlugin) {
    super(leaf);
    this.#plugin = plugin;
  }

  // methods, not fields: Obsidian calls them while it's being made
  getViewType(): string {
    return VIEW;
  }
  getDisplayText(): string {
    return "Transcriber";
  }
  getIcon(): string {
    return "audio-lines";
  }

  async onOpen(): Promise<void> {
    this.contentEl.empty();
    this.contentEl.addClass("transcriber");
    const library = this.contentEl.createDiv({ cls: "transcriber-library" });
    const search = library.createEl("input", { type: "search", placeholder: tr("Buscar una llamada", "Find a call") });
    search.addEventListener("input", () => {
      this.#query = search.value;
      this.draw();
    });
    this.#calls = library.createDiv({ cls: "transcriber-calls" });
    this.#work = library.createDiv();
    const talk = this.contentEl.createDiv({ cls: "transcriber-talk" });
    this.#agent = talk.createDiv();
    this.#said = talk.createDiv({ cls: "transcriber-said" });
    this.#input = talk.createEl("textarea", { attr: { placeholder: tr("Pregunta sobre esta nota…", "Ask about this note…") } });
    this.#input.rows = 2;
    this.#input.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
      e.preventDefault();
      const text = this.#input.value.trim();
      if (!text || this.#busy()) return;
      this.#input.value = "";
      void this.#ask(this.#plugin.agent(), text);
    });
    this.registerEvent(this.app.workspace.on("file-open", (file) => this.#follow(file)));
    this.registerEvent(this.app.metadataCache.on("changed", () => this.draw()));
    this.#follow(this.app.workspace.getActiveFile());
  }

  async onClose(): Promise<void> {
    for (const talk of this.#talks.values()) talk.chat?.close();
    this.#talks.clear();
  }

  #follow(file: TFile | null): void {
    if (file && file !== this.#file) [this.#file, this.#attached] = [file, true];
    this.draw();
  }

  /** Draws all but what is being written. Many changes at once are drawn together. */
  draw(): void {
    if (this.#waiting || !this.#calls) return;
    this.#waiting = true;
    window.requestAnimationFrame(() => {
      this.#waiting = false;
      this.#drawCalls();
      this.#drawWork();
      this.#drawAgent();
      this.#drawSaid();
    });
  }

  #button(to: HTMLElement, label: string, run: () => unknown, how: { icon?: string; cls?: string; off?: boolean } = {}): HTMLElement {
    const button = to.createEl("button", { cls: how.cls ?? "" });
    if (how.icon) setIcon(button.createSpan(), how.icon);
    button.createSpan({ text: label });
    button.disabled = how.off ?? false;
    button.addEventListener("click", () => void run());
    return button;
  }

  // ---- the calls

  #drawCalls(): void {
    const plugin = this.#plugin;
    const to = this.#calls;
    const top = to.scrollTop;
    to.empty();
    const state = to.createDiv({ cls: "transcriber-state" });
    const { problem } = plugin;
    state.createSpan({ cls: problem ? "transcriber-dot is-off" : "transcriber-dot" });
    state.createSpan({
      text: !problem ? tr("Conectado con Transcriber", "Connected to Transcriber")
        : problem.kind === "off" ? tr("Abre Transcriber y enciende la API en Ajustes › API y MCP.", "Open Transcriber and turn the API on in Settings › API and MCP.")
        : problem.kind === "key" ? tr("Transcriber rechazó la clave. Apaga y enciende su API.", "Transcriber turned the key down. Turn its API off and on.")
        : problem.message,
    });
    if (problem?.kind === "off") this.#button(state, tr("Abrir", "Open"), () => window.open("transcriber://open"));
    this.#button(state, "", () => plugin.look(), { icon: "refresh-cw", cls: "clickable-icon" })
      .setAttribute("aria-label", tr("Volver a mirar", "Look again"));

    const { rule } = plugin.settings;
    const modes = to.createDiv({ cls: "transcriber-modes" });
    modes.createSpan({ text: tr("Importar", "Bring") });
    const labels: Record<Mode, string> = { manual: tr("A mano", "By hand"), all: tr("Todas", "All"), folders: tr("Por carpeta", "By folder") };
    for (const mode of ["manual", "all", "folders"] as const) {
      this.#button(modes, labels[mode], () => plugin.setMode(mode), { cls: rule.mode === mode ? "mod-cta" : "" });
    }
    if (rule.mode !== "manual") {
      to.createDiv({
        cls: "transcriber-note",
        text: tr("Las llamadas nuevas se importan solas al terminar{}. Las de antes, a mano.", "New calls are brought by themselves as they end{}. Earlier ones, by hand.",
          plugin.settings.summarise ? tr(" y se envían a {} para resumirlas", " and sent to {} to summarise them", plugin.agent().name) : ""),
      });
    }

    const words = this.#query.toLowerCase().split(/\s+/).filter(Boolean);
    const shown = plugin.calls.filter((c) => c.complete && words.every((w) => `${c.title} ${c.folder ?? ""}`.toLowerCase().includes(w)));
    for (const folder of [...plugin.folders, null]) {
      const calls = shown.filter((c) => c.folder === folder);
      if (calls.length === 0 && (words.length > 0 || folder === null)) continue;
      const key = folder ?? "";
      const open = words.length > 0 || !this.#closed.has(key);
      const head = to.createDiv({ cls: "transcriber-folder" });
      setIcon(head.createSpan(), open ? "chevron-down" : "chevron-right");
      head.createSpan({ text: folder ?? tr("Sin carpeta", "No folder"), cls: "transcriber-name" });
      if (folder !== null && rule.mode === "folders") {
        const pick = head.createEl("input", { type: "checkbox" });
        pick.checked = rule.folders.includes(folder);
        pick.setAttribute("aria-label", tr("Importar esta carpeta", "Bring this folder"));
        pick.addEventListener("click", (e) => {
          e.stopPropagation();
          void plugin.setMode("folders", pick.checked ? [...rule.folders, folder] : rule.folders.filter((f) => f !== folder));
        });
      }
      head.createSpan({ text: String(calls.length), cls: "transcriber-faint" });
      head.addEventListener("click", () => {
        if (!this.#closed.delete(key)) this.#closed.add(key);
        this.draw();
      });
      if (!open) continue;
      for (const call of calls.slice(0, 200)) {
        const here = plugin.library.find(call.id);
        const row = to.createDiv({ cls: "transcriber-call" });
        row.setAttribute("aria-label", here ? tr("Abrir su nota", "Open its note") : tr("Importar", "Bring"));
        setIcon(row.createSpan({ cls: here ? "transcriber-here" : "" }), here ? "check" : "download");
        row.createSpan({ text: call.title, cls: "transcriber-name" });
        row.createSpan({ text: new Date(call.created_at * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" }), cls: "transcriber-faint" });
        row.addEventListener("click", async () => {
          try {
            row.addClass("is-busy");
            await this.app.workspace.openLinkText(await plugin.bring(call), "", false);
          } catch (e) {
            plugin.tell(e);
          }
          this.draw();
        });
      }
    }
    to.scrollTop = top;
  }

  #drawWork(): void {
    const { queue } = this.#plugin;
    this.#work.empty();
    if (queue.current === null && queue.waiting.length === 0) return;
    const bar = this.#work.createDiv({ cls: "transcriber-work" });
    const left = queue.waiting.length;
    if (queue.problem !== null) {
      bar.addClass("is-problem");
      bar.createDiv({ text: tr("{} no pudo resumir: {}", "{} couldn't summarise: {}", this.#plugin.agent().name, queue.problem) });
      const buttons = bar.createDiv({ cls: "transcriber-buttons" });
      this.#button(buttons, tr("Reintentar con {}", "Try again with {}", this.#plugin.agent().name), () => queue.resume());
      this.#button(buttons, tr("Dejarlo", "Leave it"), () => queue.clear());
      return;
    }
    const title = this.#plugin.calls.find((c) => c.id === queue.current)?.title ?? "";
    bar.createSpan({ text: tr("{} está resumiendo «{}»", "{} is summarising “{}”", this.#plugin.agent().name, title) + (left ? ` (+${left})` : ""), cls: "transcriber-name" });
    this.#button(bar, tr("Detener", "Stop"), () => queue.clear());
  }

  // ---- the agent

  #talk(agent: Agent): Talk {
    let talk = this.#talks.get(agent.id);
    if (!talk) this.#talks.set(agent.id, talk = { chat: null, starting: null, models: null, messages: [], given: "" });
    return talk;
  }

  #busy = () => this.#talk(this.#plugin.agent()).messages.at(-1)?.state === "asking";

  #drawAgent(): void {
    const plugin = this.#plugin;
    const current = plugin.agent();
    const talk = this.#talk(current);
    const to = this.#agent;
    to.empty();
    const tabs = to.createDiv({ cls: "transcriber-agents" });
    for (const agent of plugin.agents()) {
      const gone = agent.path() === null;
      const tab = this.#button(tabs, agent.name, () => plugin.setAgent(agent.id), { cls: agent.id === current.id ? "mod-cta" : "", off: gone });
      if (gone) tab.setAttribute("aria-label", missing(agent.name).message);
    }
    if (talk.models && talk.models.options.length > 1) {
      const pick = tabs.createEl("select", { cls: "dropdown" });
      pick.setAttribute("aria-label", tr("Modelo para esta conversación", "Model for this conversation"));
      for (const m of talk.models.options) pick.createEl("option", { value: m.id, text: m.name });
      pick.value = talk.models.current;
      pick.disabled = this.#busy();
      pick.addEventListener("change", async () => {
        try {
          await talk.chat?.setModel(pick.value);
          talk.models = await talk.chat!.models();
        } catch (e) {
          plugin.tell(e);
        }
        this.draw();
      });
    } else if (!talk.chat && current.path() !== null) {
      this.#button(tabs, talk.starting ? "…" : tr("Modelo", "Model"), async () => {
        await this.#start(current).catch((e) => plugin.tell(e));
      }, { off: talk.starting !== null });
    }

    if (!this.#file) return;
    const note = to.createDiv({ cls: "transcriber-attached" });
    setIcon(note.createSpan(), "paperclip");
    note.createSpan({ text: this.#attached ? this.#file.basename : tr("Sin nota adjunta", "No note attached"), cls: "transcriber-name" });
    this.#button(note, this.#attached ? tr("Quitar", "Remove") : tr("Adjuntar", "Attach"), () => {
      this.#attached = !this.#attached;
      this.draw();
    });
    const call = plugin.callOf(this.#file);
    if (!call) return;
    const buttons = to.createDiv({ cls: "transcriber-buttons" });
    const waits = plugin.queue.current === call || plugin.queue.waiting.includes(call);
    const done = this.app.metadataCache.getFileCache(this.#file)?.frontmatter?.[tr("resumido-por", "summarised-by")];
    this.#button(buttons, done ? tr("Rehacer resumen", "Summarise again") : tr("Resumir", "Summarise"), () => plugin.askForSummary(call), { icon: "sparkles", off: waits });
    this.#button(buttons, tr("Accionables", "Action items"), () => this.#ask(current, actionsQuestion()), { icon: "list-checks", off: this.#busy() });
    this.#button(buttons, tr("Actualizar", "Update"), () => plugin.update(call), { icon: "refresh-cw" });
  }

  #start(agent: Agent): Promise<Chat> {
    const talk = this.#talk(agent);
    if (talk.chat) return Promise.resolve(talk.chat);
    talk.starting ??= (async () => {
      try {
        const chat = await agent.chat(this.#plugin.base());
        if (this.#talks.get(agent.id) !== talk) {
          chat.close(); // the panel was closed meanwhile
          throw new Error("closed");
        }
        talk.models = await chat.models();
        return talk.chat = chat;
      } finally {
        talk.starting = null;
        this.draw();
      }
    })();
    this.draw();
    return talk.starting;
  }

  async #ask(agent: Agent, asked: string): Promise<void> {
    const plugin = this.#plugin;
    const talk = this.#talk(agent);
    if (talk.messages.at(-1)?.state === "asking") return;
    const message: Message = { asked, answer: "", tools: [], permissions: [], state: "asking" };
    talk.messages.push(message);
    this.draw();
    try {
      if (!await plugin.agrees(agent, talk.models?.current)) {
        talk.messages.remove(message);
        this.#input.value ||= asked; // to ask it elsewhere, or change it
        return this.draw();
      }
      const file = this.#attached ? this.#file : null;
      const text = file && file.extension === "md" ? await plugin.library.forAgent(file.path) : null;
      const given = file && text !== null ? `${file.path}\n${text}` : "";
      const note = file && text !== null && given !== talk.given ? { path: file.path, text } : null;
      const chat = await this.#start(agent);
      message.state = await chat.ask(question(asked, note), (e) => {
        if (e.type === "text") message.answer += e.text;
        if (e.type === "tool") message.tools.push(e.title);
        if (e.type === "permission") message.permissions.push(e);
        this.draw();
      });
      if (note) talk.given = given;
    } catch (e) {
      message.state = { problem: e instanceof Error ? e.message : String(e) };
      // it may have ended: the next question starts another conversation
      talk.chat?.close();
      (talk.chat = null), (talk.given = ""), (talk.models = null);
    }
    message.permissions = [];
    this.draw();
  }

  #drawSaid(): void {
    const plugin = this.#plugin;
    const agent = plugin.agent();
    const { messages } = this.#talk(agent);
    const to = this.#said;
    const atEnd = to.scrollHeight - to.scrollTop - to.clientHeight < 40;
    to.empty();
    if (messages.length === 0) {
      to.createDiv({ cls: "transcriber-note", text: agent.path() === null
        ? missing(agent.name).message
        : tr("Pregúntale a {} por la nota que tengas abierta.", "Ask {} about the note you have open.", agent.name) });
    }
    for (const m of messages) {
      to.createDiv({ cls: "transcriber-asked", text: m.asked });
      const answer = to.createDiv({ cls: "transcriber-answer" });
      for (const tool of m.tools) answer.createDiv({ cls: "transcriber-tool", text: tool });
      const path = this.#file?.path ?? "";
      if (m.answer.trim()) void MarkdownRenderer.render(this.app, harmless(m.answer), answer.createDiv(), path, this);
      for (const p of m.permissions) this.#drawPermission(answer, p, m, agent);
      if (m.state === "asking") {
        const waiting = answer.createDiv({ cls: "transcriber-buttons" });
        if (m.permissions.length === 0) waiting.createSpan({ text: tr("Pensando…", "Thinking…"), cls: "transcriber-faint" });
        this.#button(waiting, tr("Detener", "Stop"), () => this.#talk(agent).chat?.cancel());
      } else if (typeof m.state === "object") answer.createDiv({ cls: "transcriber-problem", text: m.state.problem });
      else if (m.state === "cancelled") answer.createDiv({ cls: "transcriber-faint", text: tr("Detenido.", "Stopped.") });
      if (m.state !== "asking") this.#drawAfter(answer, m, agent);
    }
    if (atEnd) to.scrollTop = to.scrollHeight;
  }

  #drawPermission(to: HTMLElement, p: Permission, m: Message, agent: Agent): void {
    const box = to.createDiv({ cls: "transcriber-permission" });
    box.createDiv({ text: tr("{} pide permiso: {}", "{} asks for permission: {}", agent.name, p.title) });
    if (p.detail) box.createEl("pre", { text: p.detail });
    const buttons = box.createDiv({ cls: "transcriber-buttons" });
    for (const o of p.options) {
      this.#button(buttons, o.name, () => {
        m.permissions.remove(p);
        p.answer(o.id);
        this.draw();
      }, { cls: o.allows ? "mod-warning" : "" });
    }
  }

  #drawAfter(to: HTMLElement, m: Message, agent: Agent): void {
    const buttons = to.createDiv({ cls: "transcriber-buttons" });
    if (m.answer.trim()) {
      this.#button(buttons, tr("Insertar en la nota", "Insert in the note"), () => this.#insert(harmless(m.answer)), { off: !this.#file });
      this.#button(buttons, tr("Copiar", "Copy"), () => navigator.clipboard.writeText(m.answer.trim()));
    }
    for (const another of this.#plugin.agents().filter((a) => a.id !== agent.id && a.path() !== null)) {
      this.#button(buttons, tr("Preguntar a {}", "Ask {}", another.name), async () => {
        await this.#plugin.setAgent(another.id);
        if (this.#plugin.agent().id === another.id) await this.#ask(another, m.asked);
      });
    }
  }

  /** At its end: at the cursor it could fall within what the agent wrote. */
  async #insert(text: string): Promise<void> {
    if (!this.#file) return;
    await this.app.vault.process(this.#file, (note) => addAtEnd(note, text));
    new Notice(tr("Añadido al final de la nota.", "Added at the end of the note."));
  }
}
