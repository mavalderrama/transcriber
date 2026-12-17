import { FileSystemAdapter, getLanguage, Notice, Plugin, TFile, type WorkspaceLeaf } from "obsidian";
import { available } from "./agents/available.ts";
import type { Agent } from "./agents/types.ts";
import { type Call, Transcriber, TranscriberError } from "./api.ts";
import { setLanguage, tr } from "./i18n.ts";
import { Library, type Vault } from "./library.ts";
import { askUser } from "./modal.ts";
import { ID } from "./note.ts";
import { DEFAULTS, type Settings, SettingsTab } from "./settings.ts";
import { defaultInstructions, readSummary, summaryPrompt } from "./summary.ts";
import { chosen, type Mode, Queue } from "./sync.ts";
import { PanelView, VIEW } from "./view.ts";

const EVERY = 60_000;
/** More than this at once are only summarised after asking. */
const MANY = 5;

export default class TranscriberPlugin extends Plugin {
  settings: Settings = structuredClone(DEFAULTS);
  calls: Call[] = [];
  folders: string[] = [];
  /** Why Transcriber can't be reached; `null` if it can. */
  problem: TranscriberError | null = null;
  library!: Library;
  queue!: Queue;
  readonly #transcriber = new Transcriber();
  #seen = new Set<string>();
  #looking = false;
  /** Made here, before Obsidian has read them. */
  readonly #made = new Map<string, TFile>();

  async onload(): Promise<void> {
    setLanguage(getLanguage());
    this.settings = Object.assign(structuredClone(DEFAULTS), await this.loadData());
    this.library = new Library(this.#vault(), () => this.settings.root);
    this.queue = new Queue((id, signal) => this.#summarise(id, signal), () => this.refresh());
    this.registerView(VIEW, (leaf) => new PanelView(leaf, this));
    this.addSettingTab(new SettingsTab(this.app, this));
    this.addRibbonIcon("audio-lines", "Transcriber", () => void this.openPanel());
    this.addCommand({ id: "panel", name: tr("Abrir el panel", "Open the panel"), callback: () => void this.openPanel() });
    const forCall = (id: string, name: string, run: (call: string) => unknown) => this.addCommand({
      id, name,
      checkCallback: (checking) => {
        const call = this.callOf(this.app.workspace.getActiveFile());
        if (call && !checking) void run(call);
        return call !== null;
      },
    });
    forCall("summarise", tr("Hacer el resumen de esta llamada", "Summarise this call"), (id) => this.askForSummary(id));
    forCall("refresh", tr("Actualizar esta llamada desde Transcriber", "Bring this call up to date from Transcriber"), (id) => this.update(id));
    this.app.workspace.onLayoutReady(() => {
      void this.look();
      this.registerInterval(window.setInterval(() => void this.look(), EVERY));
    });
  }

  onunload(): void {
    this.queue.clear();
  }

  async save(): Promise<void> {
    await this.saveData(this.settings);
    this.refresh();
  }

  refresh(): void {
    for (const leaf of this.app.workspace.getLeavesOfType(VIEW)) if (leaf.view instanceof PanelView) leaf.view.draw();
  }

  async openPanel(): Promise<void> {
    const { workspace } = this.app;
    const leaf: WorkspaceLeaf | null = workspace.getLeavesOfType(VIEW)[0] ?? workspace.getRightLeaf(false);
    await leaf?.setViewState({ type: VIEW, active: true });
    if (leaf) await workspace.revealLeaf(leaf);
    await this.look();
  }

  // ---- agents

  agents(): Agent[] {
    return available(this.settings);
  }

  agent(id = this.settings.agent): Agent {
    const all = this.agents();
    return all.find((a) => a.id === id) ?? all[0]!;
  }

  /** Whether the user agrees that this agent gets the text of calls: asked once for each place it goes to. */
  async agrees(agent: Agent, model?: string): Promise<boolean> {
    const to = await agent.destination(model);
    const key = `${agent.id}\n${to}`;
    if (this.settings.agreed.includes(key)) return true;
    const answer = await askUser(this.app, tr("¿Enviar el texto a {}?", "Send the text to {}?", to), [
      tr("{} necesita leer el texto de la llamada, que sale de esta Mac hacia: {}.", "{} has to read the text of the call, which leaves this Mac for: {}.", agent.name, to),
      tr("Se te pregunta una vez por destino. Con la importación automática, el texto de cada llamada nueva se enviará sin volver a preguntar.",
        "You're asked once for each place. When calls are brought by themselves, the text of each new one will be sent without asking again."),
      tr("Si es una llamada de trabajo, confirma antes que puedes compartirla.", "If it's a call from work, make sure first that you can share it."),
    ], [{ id: "yes", label: tr("Enviar", "Send"), main: true }]);
    if (answer !== "yes") return false;
    this.settings.agreed.push(key);
    await this.save();
    return true;
  }

  // ---- calls

  callOf(file: TFile | null): string | null {
    const id: unknown = file && this.app.metadataCache.getFileCache(file)?.frontmatter?.[ID];
    return typeof id === "string" ? id : null;
  }

  /** Whether calls are sent to the agent as they come, without the user doing anything. */
  #sends = () => this.settings.summarise && this.settings.rule.mode !== "manual";

  /** Another agent, for questions and summaries. */
  async setAgent(id: string): Promise<void> {
    if (id === this.settings.agent || (this.#sends() && !await this.agrees(this.agent(id)))) return;
    this.settings.agent = id;
    await this.save();
  }

  async setMode(mode: Mode, folders = this.settings.rule.folders): Promise<void> {
    if (mode !== "manual" && this.settings.summarise && !await this.agrees(this.agent())) return;
    const { rule } = this.settings;
    // what there was before it was turned on only comes by hand
    const since = rule.mode === "manual" || mode === "manual" ? Math.floor(Date.now() / 1000) : rule.since;
    this.settings.rule = { mode, folders, since };
    this.#seen = new Set();
    await this.save();
  }

  /** Asks Transcriber what there is, and brings what is wanted by itself. */
  async look(): Promise<void> {
    if (this.#looking) return;
    this.#looking = true;
    try {
      [this.calls, this.folders] = await Promise.all([this.#transcriber.calls(), this.#transcriber.folders()]);
      this.problem = null;
      const { now, seen } = chosen(this.calls, this.settings.rule, new Set(this.settings.handled), this.#seen);
      this.#seen = seen;
      if (now.length > 0) await this.#bring(now);
    } catch (e) {
      if (!(e instanceof TranscriberError)) throw e;
      this.problem = e;
    } finally {
      this.#looking = false;
      this.refresh();
    }
  }

  async #bring(calls: Call[]): Promise<void> {
    let summarise = this.settings.summarise;
    if (summarise && calls.length + this.queue.waiting.length > MANY) {
      const answer = await askUser(this.app, tr("¿Resumir {} llamadas?", "Summarise {} calls?", calls.length), [
        tr("Se van a importar todas. Resumirlas consume los límites o el saldo de {}.", "They'll all be brought. Summarising them uses up {}'s limits or credit.", this.agent().name),
      ], [{ id: "yes", label: tr("Resumir", "Summarise"), main: true }, { id: "no", label: tr("Solo importar", "Just bring them") }]);
      summarise = answer === "yes";
    }
    for (const call of calls) await this.bring(call, summarise);
  }

  /** Brings a call, and has it summarised if it's new and worth it. Gives its note. */
  async bring(call: Call, summarise = this.settings.summarise): Promise<string> {
    const known = this.library.find(call.id);
    if (known) return known;
    const whole = await this.#transcriber.call(call.id);
    const { path, enough } = await this.library.bring({ ...whole, created_at: call.created_at });
    if (!this.settings.handled.includes(call.id)) this.settings.handled.push(call.id);
    await this.save();
    if (summarise && enough) this.queue.add(call.id);
    return path;
  }

  /** Brings what changed in Transcriber since. */
  async update(id: string): Promise<void> {
    try {
      const whole = await this.#transcriber.call(id);
      const call = this.calls.find((c) => c.id === id) ?? (await this.#transcriber.calls()).find((c) => c.id === id);
      const now = { ...whole, created_at: call?.created_at ?? 0 };
      if (await this.library.refresh(now, false) === "edited") {
        const answer = await askUser(this.app, tr("¿Reemplazar la transcripción?", "Replace the transcript?"), [
          tr("La cambiaste en Obsidian. Si la actualizas, se pierden esos cambios.", "You changed it in Obsidian. Those changes are lost if it's brought up to date."),
        ], [{ id: "yes", label: tr("Reemplazar", "Replace") }]);
        if (answer !== "yes") return;
        await this.library.refresh(now, true);
      }
      new Notice(tr("Llamada actualizada.", "The call is up to date."));
    } catch (e) {
      this.tell(e);
    }
  }

  /** Has a call summarised because the user asks, even if it was before. */
  async askForSummary(id: string): Promise<void> {
    const path = this.library.find(id);
    const old = path && await this.library.summary(path);
    if (old && old.edited) {
      const answer = await askUser(this.app, tr("¿Reemplazar el resumen?", "Replace the summary?"), [
        tr("Lo has cambiado, por ejemplo marcando una tarea. Si se rehace, se pierden esos cambios.", "You've changed it, perhaps ticking a task. Those changes are lost if it's made again."),
      ], [{ id: "yes", label: tr("Reemplazar", "Replace") }]);
      if (answer !== "yes") return;
    }
    this.queue.add(id);
    if (this.queue.problem !== null) this.queue.resume();
  }

  async #summarise(id: string, signal: AbortSignal): Promise<void> {
    const agent = this.agent();
    const path = this.library.find(id);
    const said = path && await this.library.said(path);
    if (!path || !said) return; // it was deleted meanwhile
    if (!await this.agrees(agent)) throw new Error(tr("No se envió: no aceptaste el destino.", "It wasn't sent: you didn't agree to where it goes."));
    const before = (await this.library.summary(path))?.text ?? null;
    const answer = await agent.summarise(summaryPrompt(this.settings.instructions || defaultInstructions(), said), signal);
    if (signal.aborted) return;
    await this.library.writeSummary(this.library.find(id) ?? path, readSummary(answer), agent.name, before);
  }

  tell(e: unknown): void {
    new Notice(e instanceof Error ? e.message : String(e), 8000);
  }

  /** Where the notes are on this Mac. */
  base(): string {
    const { adapter } = this.app.vault;
    if (!(adapter instanceof FileSystemAdapter)) throw new Error("not on a disk");
    return adapter.getBasePath();
  }

  #vault(): Vault {
    const { vault, metadataCache, fileManager } = this.app;
    const file = (path: string): TFile => {
      const found = vault.getFileByPath(path);
      if (!found) throw new Error(tr("La nota ya no está: {}", "The note is gone: {}", path));
      return found;
    };
    const made = this.#made;
    return {
      read: (path) => vault.read(file(path)),
      async create(path, text) {
        const parts = path.split("/").slice(0, -1);
        for (let i = 1; i <= parts.length; i++) {
          const folder = parts.slice(0, i).join("/");
          if (!vault.getAbstractFileByPath(folder)) await vault.createFolder(folder);
        }
        const note = await vault.create(path, text);
        const [, key, id] = /^---\n([\w-]+): "(.*)"\n/.exec(text) ?? [];
        if (key && id) made.set(`${key}\n${id}`, note);
      },
      change: async (path, f) => void await vault.process(file(path), f),
      exists: (path) => vault.getAbstractFileByPathInsensitive?.(path) != null || vault.getAbstractFileByPath(path) !== null,
      find(key, id) {
        const here = made.get(`${key}\n${id}`);
        if (here && vault.getFileByPath(here.path) === here) return here.path;
        return vault.getMarkdownFiles().find((f) => metadataCache.getFileCache(f)?.frontmatter?.[key] === id)?.path ?? null;
      },
      setProperties: (path, values) => fileManager.processFrontMatter(file(path), (f) => Object.assign(f, values)),
    };
  }
}

declare module "obsidian" {
  interface Vault {
    /** Not in its types. */
    getAbstractFileByPathInsensitive?(path: string): unknown;
  }
}
