// Runs the Tauri CLI from node_modules. For `tauri dev`, it first picks a free
// dev server port. That port goes into Tauri's devUrl and into NIGHTOWL_DEV_PORT,
// which vite.config.ts reads. Other subcommands pass through unchanged.
//
// Usage: node scripts/tauri.mjs <tauri arguments>

import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { findFreePort } from "./dev-port.mjs";

const projectRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// Node runs the CLI entry file directly. The .bin/tauri shim cannot be started
// on Windows without a shell, so spawning it fails with ENOENT there.
const tauriCli = path.join(projectRoot, "node_modules", "@tauri-apps", "cli", "tauri.js");

async function planInvocation(args) {
  if (args[0] !== "dev") {
    return { args, env: process.env };
  }

  const port = await findFreePort();
  const devUrl = `http://localhost:${port}`;
  process.stdout.write(`NightOwl dev server: ${devUrl}\n`);

  return {
    args: ["dev", "--config", JSON.stringify({ build: { devUrl } }), ...args.slice(1)],
    env: { ...process.env, NIGHTOWL_DEV_PORT: String(port) },
  };
}

const { args, env } = await planInvocation(process.argv.slice(2));

const child = spawn(process.execPath, [tauriCli, ...args], { stdio: "inherit", env });

child.on("error", (error) => {
  process.stderr.write(`Could not start ${tauriCli}: ${error.message}\n`);
  process.exit(1);
});

child.on("exit", (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
  } else {
    process.exit(code ?? 1);
  }
});
