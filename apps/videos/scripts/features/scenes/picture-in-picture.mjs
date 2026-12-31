import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, product, music } from "../workspaces.mjs";
import { media, revealPlayer } from "./mini-player.mjs";

async function orbitalStudy() {
  const svg = document.querySelector("main svg");
  const { width, height } = svg.getBoundingClientRect();
  const canvas = document.createElement("canvas");
  canvas.width = 760;
  canvas.height = 300;
  const context = canvas.getContext("2d");
  const shapes = [...svg.querySelectorAll("ellipse")];
  const paper = svg.querySelector("rect").getAttribute("fill");
  const video = document.createElement("video");
  video.style.cssText = `display:block;width:${width}px;height:${height}px;margin:${getComputedStyle(svg).margin}`;
  video.playsInline = true;
  const stream = canvas.captureStream(24);
  const contextAudio = new AudioContext();
  const destination = contextAudio.createMediaStreamDestination();
  const oscillator = contextAudio.createOscillator();
  const gain = contextAudio.createGain();
  gain.gain.value = 0.01;
  oscillator.connect(gain).connect(destination);
  oscillator.start();
  stream.addTrack(destination.stream.getAudioTracks()[0]);
  video.srcObject = stream;
  if (navigator.mediaSession) navigator.mediaSession.metadata = new MediaMetadata({ title: "Orbital studies", artist: "Form Studio" });
  svg.replaceWith(video);
  function frame(ms) {
    context.fillStyle = paper;
    context.fillRect(0, 0, canvas.width, canvas.height);
    shapes.forEach((shape, i) => {
      context.beginPath();
      const angle = (i * 9 - 75) * Math.PI / 180 + Math.sin(ms / 1500) * 0.24;
      context.ellipse(shape.cx.baseVal.value, 150, 62, 182, angle, 0, Math.PI * 2);
      context.fillStyle = shape.getAttribute("fill");
      context.fill();
      context.strokeStyle = paper;
      context.lineWidth = 3;
      context.stroke();
    });
  }
  frame(0);
  setInterval(() => frame(performance.now()), 1000 / 24);
  await contextAudio.resume();
  await video.play();
  return video.videoWidth;
}

export async function startVideo(ctx) {
  const { page, call, sleep } = ctx;
  await call("activate_tab", { tab: "motion" });
  await sleep(650);
  await call("activate_tab", { tab: "form" });
  await sleep(450);
  assert.equal(await page.eval(`(${orbitalStudy})()`, { userGesture: true }), 760);
  await sleep(820);
  const session = await media(call, "form");
  assert.equal(session.state, "playing");
  assert.equal(session.pictureInPicture, false);
  return { source: "form" };
}

export default {
  spaces: [studio, product, music],
  chrome: CHROME_PRESETS.compactBar,
  settings: { autoPictureInPicture: false },
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.6,
  clipAlt: "After switching to Motion Archive, the viewer turns Picture in Picture on and back off from the sidebar player.",
  setup: startVideo,
  async act(ctx) {
    const { call, click, sleep, sidebar, height, source, move } = ctx;
    await revealPlayer(ctx, "motion");
    for (const open of [true, false]) {
      await click(sidebar - 30, height - 69);
      await sleep(940);
      assert.equal((await media(call, source)).pictureInPicture, open);
    }
    await move(sidebar + 164, height - 250, 580);
    await sleep(450);
  },
};
