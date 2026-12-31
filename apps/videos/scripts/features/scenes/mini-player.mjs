import assert from "node:assert/strict";
import { CHROME_PRESETS, music, editorial, product } from "../workspaces.mjs";

async function playSample(title, artist) {
  const rate = 8000;
  const samples = new Uint8Array(rate * 120);
  for (let i = 0; i < samples.length; i++) samples[i] = 128 + Math.round(3 * Math.sin(2 * Math.PI * 220 * i / rate));
  const header = new DataView(new ArrayBuffer(44));
  const tag = (offset, word) => [...word].forEach((c, i) => header.setUint8(offset + i, c.charCodeAt(0)));
  tag(0, "RIFF");
  header.setUint32(4, samples.length + 36, true);
  tag(8, "WAVEfmt ");
  header.setUint32(16, 16, true);
  header.setUint16(20, 1, true);
  header.setUint16(22, 1, true);
  header.setUint32(24, rate, true);
  header.setUint32(28, rate, true);
  header.setUint16(32, 1, true);
  header.setUint16(34, 8, true);
  tag(36, "data");
  header.setUint32(40, samples.length, true);
  const audio = new Audio(URL.createObjectURL(new Blob([header, samples], { type: "audio/wav" })));
  document.body.append(audio);
  audio.volume = 0.8;
  if (navigator.mediaSession) navigator.mediaSession.metadata = new MediaMetadata({ title, artist });
  await audio.play();
  audio.currentTime = 27;
  return audio.duration;
}

export async function media(call, tab) {
  const session = (await call("media.list")).find(item => item.tab === tab);
  assert.ok(session, `No playback session for ${tab}`);
  return session;
}

export async function startAudio({ page, sleep, call, window }, title, artist) {
  const { activeTab: source } = await call("windows.get", { window });
  const args = JSON.stringify([title, artist]);
  const duration = await page.eval(`(${playSample})(...${args})`, { userGesture: true });
  assert.equal(duration, 120);
  await sleep(900);
  assert.equal((await media(call, source)).state, "playing");
  return { source };
}

export async function revealPlayer({ call, window, move, sleep, height, sidebar, source }, tab) {
  await move(sidebar + 164, height - 250);
  await sleep(450);
  await call("activate_tab", { tab });
  await sleep(720);
  assert.equal((await call("windows.get", { window })).activeTab, tab);
  assert.equal((await media(call, source)).state, "playing");
  await move(sidebar / 2, height - 69, 660);
  await sleep(620);
}

export default {
  spaces: [music, editorial, product],
  chrome: CHROME_PRESETS.arcSidebar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.2,
  clipAlt: "A listener switches from Liner Notes to Vinyl Index, then pauses and resumes the track in the sidebar.",
  async setup(ctx) {
    await ctx.call("activate_tab", { tab: "vinyl" });
    await ctx.sleep(650);
    await ctx.call("activate_tab", { tab: "liner" });
    await ctx.sleep(450);
    return startAudio(ctx, "Room tone", "Evening Service");
  },
  async act(ctx) {
    const { sleep, sidebar, height, call, source, move } = ctx;
    await revealPlayer(ctx, "vinyl");
    for (const [action, state] of [["pause", "paused"], ["play", "playing"]]) {
      assert.equal((await call("media.control", { tab: source, action })).ok, true);
      await sleep(1050);
      assert.equal((await media(call, source)).state, state);
    }
    await move(sidebar + 164, height - 250, 540);
    await sleep(480);
  },
};
