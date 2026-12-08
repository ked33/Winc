// Pin upstream SSH helpers without enabling upstream application updates. Refresh the
// manifest after an upstream upgrade; version mismatches fail before compilation.
import { appendFileSync, readFileSync } from "node:fs";
import { serverSystems } from "../common/servers.mjs";
import { workspaceVersion } from "../common/version.mjs";

const manifest = JSON.parse(readFileSync(new URL("./remote-servers.json", import.meta.url), "utf8"));
const version = workspaceVersion();
if (manifest.version !== version || !/^[a-f0-9]{40}$/.test(manifest.commit)) {
  throw new Error("refresh the pinned SSH server manifest for this upstream version");
}
if (manifest.base !== `https://github.com/DEEIX-AI/Winc/releases/download/v${version}`) {
  throw new Error("SSH servers must use the pinned upstream release");
}
if (!Array.isArray(manifest.servers) || manifest.servers.length !== serverSystems.length) {
  throw new Error("the SSH server manifest must contain all supported systems");
}
const entries = serverSystems.map((system) => {
  const matches = manifest.servers.filter((entry) => entry.system === system);
  const entry = matches[0];
  if (matches.length !== 1 || !Number.isSafeInteger(entry.size) || entry.size <= 0 ||
      !/^[a-f0-9]{64}$/.test(entry.sha256)) {
    throw new Error(`invalid SSH server manifest entry: ${system}`);
  }
  return `${system}:${entry.size}:${entry.sha256}`;
});
const env = `WINC_REMOTE_SERVER_BASE=${manifest.base}\nWINC_REMOTE_SERVERS=${entries.join(" ")}\n`;
if (!process.argv.includes("--check") && process.env.GITHUB_ENV) appendFileSync(process.env.GITHUB_ENV, env);
console.log(`Validated ${entries.length} on-demand SSH servers for ${version} (${manifest.commit.slice(0, 7)})`);
