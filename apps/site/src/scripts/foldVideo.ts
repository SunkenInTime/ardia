export function quietClosedFolds(folds: Iterable<HTMLDetailsElement>) {
  for (const fold of folds) {
    const video = fold.querySelector("video");
    if (!video) continue;
    const sync = () => {
      video.controls = fold.open;
    };
    sync();
    fold.addEventListener("toggle", sync);
  }
}
