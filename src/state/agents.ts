// Settings ▸ Plugins ▸ Coding Agents (Rex's Settings ▸ Integrations): the
// rex skill and session hooks that teach Claude Code, Codex, OpenCode and Pi
// to use Nex's `rex` command. The switch shows what is installed on disk;
// turning it on installs, off removes. Nothing is written until someone turns
// it on in Nex (`agentIntegration`, off by default): after that, at launch an
// install only gets what it lacks (an agent installed since, say). One Rex
// made alone is left as it is.

import { signal } from "nsh";
import { Nex } from "nex-native";
import { demoMode } from "./demo";
import { setSetting, settings } from "./settings";
import { showToast } from "./toasts";

type Answer = { installed: boolean; partly: boolean; changed: string[]; error: string | null };

/** Whether every agent has the skill and its hook. */
export const agentsInstalled = signal(false);

async function ask(action: "status" | "setup" | "remove"): Promise<Answer> {
  const answer = (await Nex.agentIntegration(action)) as Answer;
  agentsInstalled.set(!!answer.installed);
  return answer;
}

/** At launch: reads what is installed, and completes an install the
 * setting keeps. */
export function startAgentIntegration(settingsLoaded: Promise<void>) {
  if (demoMode) return;
  void ask("status");
  void settingsLoaded.then(async () => {
    const now = await ask("status");
    if (settings().agentIntegration && now.partly && !now.installed) await ask("setup");
  });
}

export async function setAgentIntegration(on: boolean) {
  const answer = await ask(on ? "setup" : "remove");
  setSetting("agentIntegration", on);
  if (answer.error) {
    showToast({ kind: "error", title: on ? "Could not set up every agent" : "Could not remove everything", body: answer.error }, 8000);
  }
}
