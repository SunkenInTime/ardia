package com.ardia.browser

import java.io.File
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.BeforeClass
import org.junit.Test

class PageSoundScriptTest {
    companion object {
        private lateinit var seen: JSONObject

        private val driver = """
const vm = require("vm");
const fs = require("fs");
const posted = [];
const bridgeListeners = [];
const documentListeners = {};
const windowListeners = {};
const intervals = new Map();
let intervalIds = 0;
class EventTarget {
  addEventListener(type, listener) { this.listeners = this.listeners || {}; (this.listeners[type] = this.listeners[type] || []).push(listener); }
}
class Element extends EventTarget {
  attachShadow() { this.shadowTree = new EventTarget(); this.shadowTree.listeners = {}; return this.shadowTree; }
}
class HTMLMediaElement extends EventTarget {
  constructor(attached, tree) { super(); this.attached = attached; this.tree = tree; this.paused = true; this.ended = false; this.muted = false; this.volume = 1; this.error = null; this.pauses = 0; this.plays = 0; this.listeners = {}; }
  fire(type) {
    const event = { type, target: this };
    if (this.attached) for (const listener of documentListeners[type] || []) listener(event);
    if (this.tree) for (const listener of this.tree.listeners[type] || []) listener(event);
    for (const listener of this.listeners[type] || []) listener(event);
  }
  play() { this.plays++; this.paused = false; this.fire("play"); this.fire("playing"); return Promise.resolve(); }
  pause() { this.pauses++; this.paused = true; this.fire("pause"); }
}
const playUnwrapped = HTMLMediaElement.prototype.play;
const context = {
  ardiaPage: { postMessage: (text) => posted.push(text), addEventListener: (type, listener) => bridgeListeners.push(listener) },
  HTMLMediaElement,
  Element,
  EventTarget,
  document: Object.assign(new EventTarget(), { set listeners(value) {}, get listeners() { return documentListeners; } }),
  addEventListener: (type, listener) => { windowListeners[type] = listener; },
  setInterval: (run) => { intervals.set(++intervalIds, run); return intervalIds; },
  clearInterval: (id) => { intervals.delete(id); },
};
context.window = context;
vm.createContext(context);
const source = fs.readFileSync(process.argv[2], "utf8");
vm.runInContext(source, context);
vm.runInContext(source, context);
const tell = (text) => bridgeListeners.forEach((listener) => listener({ data: text }));
const tick = () => { for (const run of [...intervals.values()]) run(); };
const seen = {};
const page = new HTMLMediaElement(true);
const autoplayed = new HTMLMediaElement(true);
const detached = new HTMLMediaElement(false);
const quiet = new HTMLMediaElement(true);
quiet.muted = true;
context.HTMLMediaElement.prototype.play.call(quiet);
seen.mutedSaid = posted.length;
context.HTMLMediaElement.prototype.play.call(page);
seen.afterPlay = posted.slice();
context.HTMLMediaElement.prototype.play.call(detached);
seen.secondPlayerSaid = posted.length;
page.pause();
seen.oneStillPlays = posted.length;
detached.pause();
seen.afterBothPaused = posted.slice();
autoplayed.paused = false;
autoplayed.fire("playing");
seen.autoplayHeard = posted[posted.length - 1];
tell("sound:pause");
seen.pausedByNative = autoplayed.paused;
seen.afterNativePause = posted[posted.length - 1];
const playsBeforeAnythingElse = autoplayed.plays;
tell("sound:play");
tell("sound:1");
seen.nativeStartedPlayback = autoplayed.plays > playsBeforeAnythingElse || !autoplayed.paused;
seen.afterUnknownMessages = posted.length;
context.HTMLMediaElement.prototype.play.call(page);
seen.recheckRunning = intervals.size;
tick();
seen.recheckRepeated = posted[posted.length - 1];
seen.afterRepeat = posted.length;
page.paused = true;
tick();
seen.staleCleared = posted[posted.length - 1];
seen.recheckStopped = intervals.size;
context.HTMLMediaElement.prototype.play.call(page);
windowListeners.pagehide();
seen.hideSaid = posted[posted.length - 1];
seen.total = posted.length;
const broken = new HTMLMediaElement(true);
context.HTMLMediaElement.prototype.play.call(broken);
broken.error = { code: 3 };
broken.fire("error");
seen.brokenSaid = posted[posted.length - 1];
const finished = new HTMLMediaElement(true);
context.HTMLMediaElement.prototype.play.call(finished);
finished.ended = true;
tell("sound:pause");
seen.finishedPauses = finished.pauses;
seen.finishedSaid = posted[posted.length - 1];
const host = new context.Element();
const shadowed = new HTMLMediaElement(false, host.attachShadow({ mode: "closed" }));
shadowed.paused = false;
shadowed.fire("playing");
seen.shadowedSaid = posted[posted.length - 1];
shadowed.paused = true;
shadowed.fire("pause");
seen.shadowedPausedSaid = posted[posted.length - 1];
const kept = new HTMLMediaElement(true);
kept.paused = false;
kept.fire("playing");
seen.keptSeenSaid = posted[posted.length - 1];
kept.pause();
kept.attached = false;
playUnwrapped.call(kept);
seen.detachedResumedSaid = posted[posted.length - 1];
kept.pause();
console.log(JSON.stringify(seen));
""".trimIndent()

        @BeforeClass
        @JvmStatic
        fun runScript() {
            val folder = kotlin.io.path.createTempDirectory("page-sound-script").toFile()
            try {
                val script = File(folder, "script.js").apply { writeText(PageSound.script) }
                val drive = File(folder, "drive.js").apply { writeText(driver) }
                val process = ProcessBuilder("node", drive.absolutePath, script.absolutePath).redirectErrorStream(true).start()
                val output = process.inputStream.bufferedReader().readText()
                assertTrue("node finished", process.waitFor(30, TimeUnit.SECONDS))
                assertEquals(output, 0, process.exitValue())
                seen = JSONObject(output.trim().lines().last())
            } finally {
                folder.deleteRecursively()
            }
        }
    }

    @Test
    fun aMutedPlayerIsNotSound() {
        assertEquals(0, seen.getInt("mutedSaid"))
    }

    @Test
    fun thePageSaysOnceWhenSoundStartsAndOnceWhenTheLastPlayerStops() {
        assertEquals("[\"sound:1\"]", seen.getJSONArray("afterPlay").toString())
        assertEquals(1, seen.getInt("secondPlayerSaid"))
        assertEquals(1, seen.getInt("oneStillPlays"))
        assertEquals("[\"sound:1\",\"sound:0\"]", seen.getJSONArray("afterBothPaused").toString())
    }

    @Test
    fun anAutoplayedPlayerInThePageIsHeardWithoutCallingPlay() {
        assertEquals("sound:1", seen.getString("autoplayHeard"))
    }

    @Test
    fun nativePausesWhatPlaysAndThePageSaysItIsQuiet() {
        assertTrue(seen.getBoolean("pausedByNative"))
        assertEquals("sound:0", seen.getString("afterNativePause"))
    }

    @Test
    fun nothingNativeSendsCanStartPlayback() {
        assertFalse(seen.getBoolean("nativeStartedPlayback"))
        assertEquals(5, seen.getInt("afterUnknownMessages"))
    }

    @Test
    fun aPlayerThatFailedIsNotSound() {
        assertEquals("sound:0", seen.getString("brokenSaid"))
    }

    @Test
    fun aPlayerThatJustEndedIsNotPaused() {
        assertEquals(0, seen.getInt("finishedPauses"))
        assertEquals("sound:0", seen.getString("finishedSaid"))
    }

    @Test
    fun aPlayingPageRepeatsItsReport() {
        assertEquals("sound:1", seen.getString("recheckRepeated"))
        assertEquals(7, seen.getInt("afterRepeat"))
    }

    @Test
    fun aPlayerInsideAShadowTreeIsHeardWithoutCallingPlay() {
        assertEquals("sound:1", seen.getString("shadowedSaid"))
        assertEquals("sound:0", seen.getString("shadowedPausedSaid"))
    }

    @Test
    fun aPlayerFirstSeenInTheDocumentIsStillHeardOnceDetachedAndPlayedWithoutTheWrapper() {
        assertEquals("sound:1", seen.getString("keptSeenSaid"))
        assertEquals("sound:1", seen.getString("detachedResumedSaid"))
    }

    @Test
    fun aPlayerThatStoppedSilentlyIsDroppedOnTheNextRecheck() {
        assertEquals(1, seen.getInt("recheckRunning"))
        assertEquals("sound:0", seen.getString("staleCleared"))
        assertEquals(0, seen.getInt("recheckStopped"))
    }

    @Test
    fun leavingThePageSaysItIsQuiet() {
        assertEquals("sound:0", seen.getString("hideSaid"))
        assertEquals(10, seen.getInt("total"))
    }
}
