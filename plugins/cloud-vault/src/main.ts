import { command, notify } from "ardia/chrome";
import { active } from "ardia/tabs";
import { writeText } from "ardia/clipboard";
import { controller, offerFill, startRuntime } from "./runtime.ts";
import { hostLabel } from "./mask.ts";

startRuntime();

function say(title: string, body: string): void {
  notify(title, body).catch(() => {});
}

async function run(name: string): Promise<void> {
  if (name === "cloud-vault.lock") {
    controller.lock();
    say("Cloud Vault locked", "Your vault key was wiped from memory.");
    return;
  }
  if (name === "cloud-vault.sync") {
    await controller.sync();
    if (controller.error) say("Cloud Vault couldn't sync", controller.error);
    return;
  }
  if (name === "cloud-vault.generate-password") {
    const password = await controller.generate();
    await writeText(password);
    controller.clip = { text: password, at: Date.now() };
    say("Password copied", "A new 20-character password is on the clipboard for 30 seconds.");
    return;
  }
  if (controller.phase !== "unlocked") {
    say("Cloud Vault is locked", "Open the Cloud Vault panel and unlock it first.");
    return;
  }
  const url = active()?.url ?? null;
  const best = controller.bestFor(url);
  if (!best) {
    say("No saved login", `Cloud Vault has no login for ${hostLabel(url) || "this page"}.`);
    return;
  }
  if (name === "cloud-vault.fill") offerFill(best.id);
  else if (name === "cloud-vault.copy-totp" && !(await controller.copy(best.id, "totp"))) {
    say("No verification code", `The login for ${hostLabel(url)} has no verification code.`);
  }
}

command.on((event: { command: string }) => {
  run(event.command).catch(() => {});
});
