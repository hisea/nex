// The coding agents integration writes to agents' settings only once
// someone turned it on in Nex: not for a value saved before anything used it.
//
//   NEX_HOME=<a temp dir> NEX_NO_DAEMON=1 nsh test tests/agent-integration.test.tsx

import { expect, open, test } from "nsh/test";

const KEY = "nex.settings.v1";

// What is on disk: Rex installed the skill for one agent, so the install is
// partial.
async function start(saved: Record<string, unknown>) {
  const asked: string[] = [];
  const app = await open("../App.tsx", {
    width: 1200,
    height: 720,
    platform: "macos",
    storage: { [KEY]: JSON.stringify({ onboarded: true, ...saved }) },
    modules: {
      "nex-native": {
        "Nex.agentIntegration": (action: string) => {
          asked.push(action);
          return { installed: false, partly: true, changed: [], error: null };
        },
      },
    },
  });
  await app.waitUntil(() => asked.filter((a) => a === "status").length >= 2, { timeout: 10000 });
  return { app, asked };
}

test("a value saved before revision 9 is no one's choice: nothing is set up", async () => {
  const { app, asked } = await start({ revision: 8, agentIntegration: true });
  expect(asked).not.toContain("setup");
  app.dispose();
});

test("turned on in Nex, a partial install is completed at launch", async () => {
  const { app, asked } = await start({ revision: 9, agentIntegration: true });
  await app.waitUntil(() => asked.includes("setup"), { timeout: 5000 });
  app.dispose();
});

test("never turned on, nothing is set up", async () => {
  const { app, asked } = await start({ revision: 9 });
  expect(asked).not.toContain("setup");
  app.dispose();
});
