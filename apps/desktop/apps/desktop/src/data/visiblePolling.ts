// Electron reports hidden/minimized windows through the Page Visibility API.
export function pollWhileVisible(refresh: () => void, intervalMs: number, immediate = true) {
  let timer: ReturnType<typeof setInterval> | undefined;
  function start(readNow: boolean) {
    clearInterval(timer);
    if (document.hidden) return;
    if (readNow) refresh();
    timer = setInterval(refresh, intervalMs);
  }
  const visibilityChanged = () => start(true);
  start(immediate);
  document.addEventListener("visibilitychange", visibilityChanged);
  return () => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", visibilityChanged);
  };
}
