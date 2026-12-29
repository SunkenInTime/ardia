for (const button of document.querySelectorAll<HTMLButtonElement>("[data-copy-command]")) {
  const label = button.querySelector("span")!;
  let reset: ReturnType<typeof setTimeout> | undefined;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.dataset.copyCommand!);
    } catch {
      return;
    }
    label.textContent = "Copied";
    button.setAttribute("data-copied", "");
    clearTimeout(reset);
    reset = setTimeout(() => {
      label.textContent = "Copy";
      button.removeAttribute("data-copied");
    }, 1500);
  });
}
