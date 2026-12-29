(() => {
  const playbackIds = new WeakMap();
  const elements = new WeakMap();
  let elementSequence = 0;
  const attachedOnce = new WeakSet();
  const independent = new WeakSet();
  const cancelled = new WeakMap();
  const wallNow = Date.now.bind(Date);
  let sequence = 0;
  let pause = null;
  let revokedPause = 0;
  let run = null;
  let observer = null;
  let rollback = null;
  let floating = null;
  let closingFloat = null;
  let floatScope = 0;
  let fullscreenVideo = null;
  let fullscreenSelection = null;
  const fullscreen = () => {
    const shown = document.fullscreenElement || document.webkitFullscreenElement;
    const last = fullscreenVideo && fullscreenVideo.deref();
    const videos = [last, current, ...recent.slice().reverse(), shown, ...document.querySelectorAll("video")].filter((one) => one instanceof HTMLVideoElement && attached(one) && (shown ? shown === one || shown.contains(one) : one.webkitDisplayingFullscreen === true || one.webkitPresentationMode === "fullscreen" || one === last));
    const selected = fullscreenSelection && fullscreenSelection.deref();
    const chosen = videos.includes(selected) ? selected : videos.find(isPlaying) || videos[0] || null;
    fullscreenSelection = chosen ? new WeakRef(chosen) : null;
    return chosen;
  };
  const freshPlayback = (element) => { sequence = sequence >= 2147483646 ? 1 : sequence + 1; playbackIds.set(element, sequence); return sequence; };
  const playbackOf = (element) => !element ? 0 : playbackIds.get(element) || freshPlayback(element);
  const attached = (element) => !!element && element.ownerDocument === document && (element.isConnected !== false || (!(element instanceof HTMLVideoElement) && !attachedOnce.has(element)));
  const resolve = (stamp, takeover = false) => [current, ...recent].find((element) => {
    if (!element) return false;
    if (playbackIds.get(element) === generationOf(stamp)) return true;
    const pending = run && run.element === element ? run : cancelled.get(element);
    return takeover && !!pending && pending.target === generationOf(stamp) && pending.playback === playbackOf(element);
  }) || null;
  const snapshot = (element) => {
    const body = { type: "media", token, state: "none", plays, keepsPlaying };
    if (revokedPause) body.revokedPause = revokedPause;
    if (element) {
      const meta = metadata();
      const duration = Number(read(elementDuration, element, 0));
      body.state = isPlaying(element) ? "playing" : "paused";
      body.hasVideo = element instanceof HTMLVideoElement && element.videoWidth > 0;
      body.title = meta.title;
      body.artist = meta.artist;
      body.artwork = meta.artwork;
      body.duration = isFinite(duration) && duration > 0 ? duration : 0;
      body.position = Number(read(elementTime, element, 0)) || 0;
      body.rate = Number(read(elementRate, element, 1)) || 0;
      body.canPrevious = actions.has("previoustrack");
      body.canNext = actions.has("nexttrack");
      body.playback = playbackOf(element);
      if (!elements.has(element)) elements.set(element, ++elementSequence);
      body.element = elements.get(element);
      if (pause && pause.element === element) body.systemPause = pause.request;
      if (run && run.element === element && run.playback === body.playback) body.systemPlay = run.request;
      body.canPictureInPicture = canPictureInPicture(element);
      body.inPictureInPicture = inPictureInPicture(element);
      body.isFullscreen = element === fullscreen();
      if (body.isFullscreen) { try { body.inPlayer = element[Symbol.for("ardia.videoPlayer")] === true; body.popOut = element[Symbol.for("ardia.videoPopOut")] === true; } catch (_) { body.inPlayer = false; body.popOut = false; } } if (body.hasVideo) { try { body.aspect = Number(element.videoWidth) / Number(element.videoHeight) || 0; } catch (_) { body.aspect = 0; } }
      body.ended = isEnded(element);
    }
    return body;
  };
  const changedReport = () => { lastSent = ""; schedule(); };
  const gone = (record) => send({ type: "controlGone", token, request: record.request, playback: record.target, resultPlayback: record.playback || record.target });
  const stopObserving = () => { if (!pause && !run && observer) observer.disconnect(); };
  const clearPause = () => {
    const record = pause;
    if (!record) return;
    pause = null;
    revokedPause = record.request;
    clearTimeout(record.timer);
    gone(record);
    stopObserving();
    changedReport();
  };
  const valid = () => {
    if (pause && (!keepsPlaying || !attached(pause.element) || !isPaused(pause.element) || isEnded(pause.element) || pause.element.error || playbackOf(pause.element) !== pause.target || pause.source !== pause.element.currentSrc || wallNow() >= pause.until || hereNow() >= pause.hereUntil)) clearPause();
    return pause !== null;
  };
  const intentionalPause = (element, holdEngine = false) => {
    if (leaving && leaving.element === element) leaving = null;
    askedPause.set(element, Date.now());
    if (departed) departed.elements.delete(element);
    const alreadyPaused = !!engine && isPaused(element) && !isEnded(element);
    try { originalPause.call(element); } catch (_) {}
    if (alreadyPaused && holdEngine) claim(element); else if (!alreadyPaused && engine && engine.away) engine.mark = new WeakRef(element);
  };
  const cancel = () => {
    const pending = run;
    if (!pending) return;
    run = null;
    clearTimeout(pending.timer);
    if (!pending.settled) cancelled.set(pending.element, pending);
    if (playbackOf(pending.element) === pending.playback && pending.element.currentSrc === pending.source) {
      intentionalPause(pending.element);
    }
    gone(pending);
    pending.finish({ accepted: false });
    stopObserving();
    changedReport();
  };
  const reset = () => { clearPause(); cancel(); };
  const observe = () => {
    if (!observer) observer = new MutationObserver(() => { valid(); if (run && !attached(run.element)) cancel(); });
    observer.observe(document, { subtree: true, childList: true });
  };
  const interrupted = (element, playing) => {
    if (playing) { cancelled.delete(element); freshPlayback(element); if (isPaused(element)) independent.add(element); else independent.delete(element); if (isPlaying(element)) schedule(); if (rollback && rollback.element.deref() === element) rollback = null; }
    if (pause && (playing || pause.element === element)) clearPause();
    if (run && (playing || run.element === element)) cancel();
  };
  const changed = (element, kind) => {
    if (kind === "webkitbeginfullscreen" && element instanceof HTMLVideoElement) fullscreenVideo = new WeakRef(element);
    if (kind === "webkitendfullscreen" && fullscreenVideo && fullscreenVideo.deref() === element) fullscreenVideo = null;
    if (element.isConnected !== false) attachedOnce.add(element);
    if (["pause", "ended", "emptied", "error"].includes(kind)) independent.delete(element);
    const late = cancelled.get(element);
    if (kind === "play" && late && playbackOf(element) === late.playback && element.currentSrc === late.source) { try { originalPause.call(element); } catch (_) {} return false; }
    if (kind === "play") {
      if (pause && pause.element !== element) clearPause();
      if (run && run.element !== element) cancel();
      if (independent.has(element)) independent.delete(element);
      else if (!recovering.has(element) && !(run && run.element === element && playbackOf(element) === run.playback)) freshPlayback(element);
    }
    if (pause && pause.element === element && !["pause", "resize", "timeupdate"].includes(kind)) clearPause();
    if (run && run.element === element && ["ended", "emptied", "error", "pause", "seeking"].includes(kind)) cancel();
    if (kind === "emptied") cancelled.delete(element);
    return true;
  };
  const command = (unused, name, stamp, request, deadline) => {
    if (!generationOf(request) || !generationOf(stamp)) return false;
    if (name === "cancelSystem") {
      if (pause && pause.request === request && pause.target === generationOf(stamp)) clearPause();
      if (run && run.request === request && run.target === generationOf(stamp)) cancel();
      if (rollback && rollback.request === request && rollback.target === generationOf(stamp)) {
        const record = rollback;
        rollback = null;
        const element = record.element.deref();
        if (element && playbackOf(element) === record.playback && element.currentSrc === record.source) intentionalPause(element);
        changedReport();
      }
      return true;
    }
    if (name === "confirmSystem") {
      if (!run || !run.settled || run.request !== request || run.target !== generationOf(stamp) || wallNow() >= run.deadline || playbackOf(run.element) !== run.playback || !isPlaying(run.element)) return false;
      const completed = run;
      const receipt = snapshot(completed.element);
      rollback = { element: new WeakRef(completed.element), request: completed.request, target: completed.target, playback: completed.playback, source: completed.source };
      run = null;
      clearTimeout(completed.timer);
      stopObserving();
      send({ type: "controlConfirmed", token, request, playback: completed.target, accepted: true, receipt });
      changedReport();
      return true;
    }
    if (!Number.isFinite(deadline) || wallNow() >= deadline || !keepsPlaying) return false;
    if (name === "systemPause") {
      const element = resolve(stamp);
      if (!element || !attached(element)) return false;
      if (!isPlaying(element)) { if (pause && pause.target === generationOf(stamp)) clearPause(); return false; }
      reset();
      rollback = null;
      const target = playbackOf(element);
      intentionalPause(element);
      if (!isPaused(element) || isEnded(element) || playbackOf(element) !== target || !attached(element)) return false;
      revokedPause = 0;
      pause = { element, target, request, source: element.currentSrc, until: wallNow() + 600000, hereUntil: hereNow() + 600000, timer: null };
      const record = pause;
      record.timer = setTimeout(() => { if (pause === record) clearPause(); }, 600000);
      observe();
      holdWhy = "";
      changedReport();
      return { accepted: true, receipt: snapshot(element) };
    }
    if (name !== "systemPlay" || typeof WeakRef !== "function" || !valid() || pause.target !== generationOf(stamp)) return false;
    const offered = pause;
    clearPause();
    cancel();
    const element = offered.element;
    const playback = freshPlayback(element);
    unclaim(element);
    leaving = null;
    const pending = { element, target: offered.target, playback, request, deadline, source: element.currentSrc, timer: null, finish: null, settled: false };
    const answer = new Promise((finish) => { pending.finish = finish; });
    run = pending;
    observe();
    pending.timer = setTimeout(() => { if (run === pending) cancel(); }, Math.min(3000, Math.max(0, deadline - wallNow())));
    const settled = (accepted) => {
      pending.settled = true;
      if (cancelled.get(element) === pending) cancelled.delete(element);
      if (run !== pending) {
        if (playbackOf(element) === pending.playback && pending.source === element.currentSrc) intentionalPause(element);
        return;
      }
      if (!accepted || wallNow() >= deadline || !attached(element) || playbackOf(element) !== pending.playback || pending.source !== element.currentSrc || !isPlaying(element) || element.error) { cancel(); return; }
      pending.finish({ accepted: true, receipt: snapshot(element) });
      changedReport();
    };
    let playing;
    try { playing = originalPlay.call(element); } catch (_) { settled(false); return answer; }
    if (playing && typeof playing.then === "function") playing.then(() => settled(true), () => settled(false));
    else settled(true);
    return answer;
  };
  function settleHold(element) {
    const why = !held || isPlaying(element) ? "" : element && !isEnded(element) ? "paused" : "ended";
    if (why === holdWhy) return;
    holdWhy = why;
    holdVersion += 1;
    if (!why) return;
    const version = holdVersion;
    setTimeout(() => { if (version === holdVersion && !isPlaying(pick())) release(); }, why === "paused" ? (pause ? 600000 : PAUSED_HOLD_MS) : ENDED_HOLD_MS);
  }
  const floatingCommand = (id, scope, action, seconds) => {
    if (!generationOf(id) || !generationOf(scope) || !["bind", "unbind", "defer", "close", "play", "pause", "skip"].includes(action)) return false;
    if (action === "bind") {
      const element = [current, ...recent].find((one) => one && elements.get(one) === id);
      if (!element || typeof WeakRef !== "function" || !(element instanceof HTMLVideoElement) || !attached(element) || !snapshot(element).isFullscreen || scope < floatScope || (scope === floatScope && (!floating || floating.id !== id))) return false;
      if (closingFloat && closingFloat.element.deref() === element) closingFloat = null;
      floatScope = scope;
      floating = { element: new WeakRef(element), id, scope };
      return true;
    }
    const active = floating && floating.id === id && floating.scope === scope ? floating : null;
    const closing = closingFloat && closingFloat.id === id && closingFloat.scope === scope ? closingFloat : null;
    if (action === "unbind" || action === "close") {
      const record = closing || active;
      if (!record) return false;
      if (record === floating) floating = null;
      if (record === closingFloat) closingFloat = null;
      if (action === "unbind") return true;
      const element = record.element.deref();
      if (!closing || !element || elements.get(element) !== id || record.deferred !== playbackOf(element) || record.source !== element.currentSrc) return false;
      interrupted(element, false);
      intentionalPause(element, true);
      changedReport();
      return true;
    }
    if (!active) return false;
    const element = active.element.deref();
    if (!element || elements.get(element) !== id || !attached(element)) return false;
    if (action === "defer") {
      if (isPaused(element)) independent.delete(element);
      closingFloat = { ...active, deferred: playbackOf(element), source: element.currentSrc };
      floating = null;
      return true;
    }
    if (!snapshot(element).isFullscreen) return false;
    if (action === "play") {
      interrupted(element, true);
      unclaim(element);
      if (leaving && leaving.element === element) leaving = null;
      try { const result = originalPlay.call(element); if (result && typeof result.catch === "function") result.catch(changedReport); } catch (_) { changedReport(); return false; }
      return true;
    }
    if (action === "skip") {
      const step = Number(seconds);
      if (!isFinite(step) || ![10, 15, 30].includes(Math.abs(step))) return false;
      interrupted(element, false);
      const duration = Number(read(elementDuration, element, 0));
      const position = Number(read(elementTime, element, 0)) || 0;
      try { elementTime.set.call(element, Math.max(0, isFinite(duration) && duration > 0 ? Math.min(duration - 0.25, position + step) : position + step)); } catch (_) { return false; }
      changedReport();
      return true;
    }
    interrupted(element, false);
    intentionalPause(element, true);
    changedReport();
    return true;
  };
  const adjust = (element, name, seconds) => {
    const value = Number(seconds);
    if (!element || !isFinite(value)) return false;
    if (name === "rate") {
      if (value < 25 || value > 400) return false;
      try { if (elementRate && elementRate.set) elementRate.set.call(element, value / 100); else element.playbackRate = value / 100; } catch (_) { return false; }
      return true;
    }
    if (value < 0) return false;
    reset();
    const duration = Number(read(elementDuration, element, 0));
    try { elementTime.set.call(element, Math.max(0, isFinite(duration) && duration > 0 ? Math.min(duration - 0.25, value) : value)); } catch (_) { return false; }
    return true;
  };
  const canTakeOver = (element, stamp) => {
    const pending = run && run.element === element ? run : cancelled.get(element);
    return !!pending && pending.target === generationOf(stamp) && pending.playback === playbackOf(element);
  };
  return { fullscreen, adjust, documentGone: () => { reset(); if (rollback) command(null, "cancelSystem", rollback.target, rollback.request); floating = null; closingFloat = null; }, floatingCommand, intentionalPause, canTakeOver, snapshot, attached, resolve, reset, command, changed, interrupted, clearPause, cancel, valid, playbackOf, settleHold, emptied: (element) => playbackIds.delete(element), interacted: (element) => { if (cancelled.delete(element)) freshPlayback(element); }, otherPlayback: (element, stamp) => generationOf(stamp) > 0 && generationOf(stamp) !== playbackOf(element), get pause() { return pause; }, handles: (name) => ["confirmSystem", "cancelSystem", "systemPause", "systemPlay"].includes(name) };
})()
