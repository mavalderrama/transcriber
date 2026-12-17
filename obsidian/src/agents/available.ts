// The agents there are to choose from.
import { tr } from "../i18n.ts";
import { claude } from "./claude.ts";
import { hermes } from "./hermes.ts";
import { other } from "./other.ts";
import type { Agent } from "./types.ts";

export interface Chosen {
  /** Where the user says they are; empty to look for them. */
  paths: { claude: string; hermes: string };
  others: { name: string; command: string }[];
}

/** A path as it was pasted, perhaps with quotes around. */
const clean = (path: string) => path.trim().replace(/^(["'])(.*)\1$/, "$2");

export function available({ paths, others }: Chosen): Agent[] {
  return [claude(clean(paths.claude) || undefined), hermes(clean(paths.hermes) || undefined), ...others.map(other)];
}

/** Whether the user can say where it is. The others have it in their command. */
export const hasPath = (id: string): id is keyof Chosen["paths"] => id === "claude" || id === "hermes";

/** Where an agent was found, or what to do if it wasn't. */
export function whereabouts(agent: Agent, { paths }: Chosen): string {
  const path = agent.path();
  if (path !== null) return path;
  if (!hasPath(agent.id)) return tr("No se encuentra su programa.", "Its program can't be found.");
  if (clean(paths[agent.id])) return tr("No hay ningún programa en esa ruta.", "There's no program at that path.");
  return tr("No se encuentra. Si lo tienes instalado, escribe su ruta.", "It can't be found. If it's installed, write its path.");
}
