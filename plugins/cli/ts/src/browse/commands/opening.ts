import { shield } from "../cdp/cancel.ts";
import type { State } from "../state/state.ts";
import * as temptabs from "../state/temptabs.ts";

export type Opening = { activate: boolean; created?: (targetId: string) => void; closed?: (targetId: string) => void };

export async function openingTab<T>(state: State, opening: Opening, open: (created: (targetId: string) => void) => Promise<T>): Promise<T> {
  await state.connect();
  let goBack: WayBack = { take: () => {}, drop: () => {} };
  let made: string | null = null;
  try {
    const value = await open((targetId) => {
      made = targetId;
      goBack = wayBack(state, targetId);
      opening.created?.(targetId);
      state.tabOpening(targetId);
    });
    if (made !== null) state.tabOpened(made);
    return value;
  } catch (error) {
    const targetId = made as string | null;
    if (targetId === null) throw error;
    if (opening.activate) goBack.take();
    state.tabOpenFailed(targetId);
    await closeFailedTab(state, targetId, opening.closed);
    throw error;
  } finally {
    goBack.drop();
  }
}

export async function closeFailedTab(state: State, targetId: string, onClosed?: (targetId: string) => void): Promise<void> {
  await shield(async () => {
    const app = state.appTabs.get(targetId);
    const closed = await temptabs.closeReserved(state, targetId).then((outcome) => outcome.closed, () => false);
    if (closed) {
      state.dropRecorded(app);
      state.forgetTarget(targetId);
      onClosed?.(targetId);
    } else {
      temptabs.mustClose(state, targetId, true);
    }
  });
}

type WayBack = { take: () => void; drop: () => void };

function wayBack(state: State, made: string): WayBack {
  const { current, pinnedTarget, lostTab } = state;
  const old = current === null ? null : { target: current, lost: state.asLost(current) };
  if (old !== null) state.remembered.add(old);
  const take = () => {
    const lostMeanwhile = state.lostTab !== null && state.lostTab !== lostTab && state.lostTab.target !== made;
    if (state.current !== made && (state.current !== null || lostMeanwhile)) return;
    const gone = current !== null && !state.pinTab && !state.targetInfos.has(current);
    state.backTo(gone ? null : current);
    state.lostTab = gone && old !== null ? old.lost : lostTab;
    if (state.pinTab && (state.pinnedTarget === made || state.pinnedTarget === null)) state.pinnedTarget = pinnedTarget;
  };
  return { take, drop: () => void (old !== null && state.remembered.delete(old)) };
}
