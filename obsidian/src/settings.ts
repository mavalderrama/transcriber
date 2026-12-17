import { type App, PluginSettingTab, Setting } from "obsidian";
import { type Chosen, hasPath, whereabouts } from "./agents/available.ts";
import { tr } from "./i18n.ts";
import type TranscriberPlugin from "./main.ts";
import type { Rule } from "./sync.ts";
import { defaultInstructions } from "./summary.ts";

export interface Settings extends Chosen {
  root: string;
  rule: Rule;
  /** Calls are summarised as they're brought. */
  summarise: boolean;
  agent: string;
  /** Empty for the usual ones. */
  instructions: string;
  /** Places where the user has agreed to send text: an agent's id and who gets it. */
  agreed: string[];
  /** Calls brought before, which don't come again by themselves. */
  handled: string[];
}

export const DEFAULTS: Settings = {
  root: "Transcriber",
  rule: { mode: "manual", folders: [], since: 0 },
  summarise: true,
  agent: "claude",
  paths: { claude: "", hermes: "" },
  others: [],
  instructions: "",
  agreed: [],
  handled: [],
};

export class SettingsTab extends PluginSettingTab {
  readonly #plugin: TranscriberPlugin;

  constructor(app: App, plugin: TranscriberPlugin) {
    super(app, plugin);
    this.#plugin = plugin;
  }

  display(): void {
    const { containerEl: page } = this;
    const { settings } = this.#plugin;
    const save = () => void this.#plugin.save();
    page.empty();

    new Setting(page).setName(tr("Carpeta de las notas", "Folder for the notes"))
      .setDesc(tr("Dentro se crean las carpetas que tengas en Transcriber. Puedes mover y renombrar las notas.",
        "Your folders in Transcriber are made inside it. You can move and rename the notes."))
      .addText((t) => t.setPlaceholder(DEFAULTS.root).setValue(settings.root).onChange((v) => {
        settings.root = v.replace(/^[/\s]+|[/\s]+$/g, "") || DEFAULTS.root;
        save();
      }));

    new Setting(page).setName(tr("Resumir al importar", "Summarise as they're brought"))
      .setDesc(tr("El texto de cada llamada se envía al agente elegido en el panel.",
        "The text of each call is sent to the agent chosen in the panel."))
      .addToggle((t) => t.setValue(settings.summarise).onChange(async (v) => {
        if (v && settings.rule.mode !== "manual" && !await this.#plugin.agrees(this.#plugin.agent())) return void t.setValue(false);
        settings.summarise = v;
        save();
      }));

    new Setting(page).setName(tr("Instrucciones del resumen", "Instructions for the summary"))
      .setDesc(tr("Deben pedir Markdown con títulos («## …»). Vacío: las habituales.",
        "They should ask for Markdown with headings (“## …”). Empty: the usual ones."))
      .addTextArea((t) => {
        t.setPlaceholder(defaultInstructions()).setValue(settings.instructions).onChange((v) => {
          settings.instructions = v;
          save();
        });
        t.inputEl.rows = 12;
        t.inputEl.addClass("transcriber-instructions");
      });

    new Setting(page).setName(tr("Agentes", "Agents")).setHeading();
    for (const agent of this.#plugin.agents()) {
      const line = new Setting(page).setName(agent.name).setDesc(whereabouts(agent, settings));
      const { id } = agent;
      if (hasPath(id)) {
        line.addText((t) => t.setPlaceholder(tr("Ruta (opcional)", "Path (optional)")).setValue(settings.paths[id]).onChange((v) => {
          settings.paths[id] = v;
          save();
          line.setDesc(whereabouts(this.#plugin.agent(id), settings));
        }));
      }
      const own = settings.others.findIndex((o) => `other:${o.name}` === agent.id);
      if (own >= 0) {
        line.addExtraButton((b) => b.setIcon("trash").setTooltip(tr("Quitar", "Remove")).onClick(async () => {
          settings.others.splice(own, 1);
          await this.#plugin.save();
          this.display();
        }));
      }
    }
    let [name, command] = ["", ""];
    new Setting(page).setName(tr("Añadir otro", "Add another"))
      .setDesc(tr("Cualquiera que hable ACP (agentclientprotocol.com): su nombre y el comando que lo inicia, como «gemini --acp». Ese programa se ejecuta en tu Mac: añade solo los que conozcas.",
        "Any that speaks ACP (agentclientprotocol.com): its name and the command that starts it, like “gemini --acp”. That program runs on your Mac: only add those you know."))
      .addText((t) => t.setPlaceholder(tr("Nombre", "Name")).onChange((v) => (name = v.trim())))
      .addText((t) => t.setPlaceholder("gemini --acp").onChange((v) => (command = v.trim())))
      .addButton((b) => b.setButtonText(tr("Añadir", "Add")).onClick(async () => {
        if (!name || !command || settings.others.some((o) => o.name === name)) return;
        settings.others.push({ name, command });
        await this.#plugin.save();
        this.display();
      }));

    new Setting(page).setName(tr("Destinos aceptados", "Places agreed to"))
      .setDesc(settings.agreed.map((a) => a.split("\n")[1]).join(", ") || tr("Ninguno todavía.", "None yet."))
      .addButton((b) => b.setButtonText(tr("Volver a preguntar", "Ask again")).onClick(async () => {
        settings.agreed = [];
        await this.#plugin.save();
        this.display();
      }));
  }
}
