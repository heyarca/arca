// macOS can change isVisible() without emitting a BrowserWindow hide event.
export function watchChatWindowVisibility(
  read: () => boolean,
  send: (visible: boolean) => Promise<void>,
  onError: (error: unknown) => void,
) {
  let acknowledged: boolean | undefined;
  let failed = false;
  let sending = false;
  let stopped = false;

  async function sync() {
    if (stopped || sending) return;
    const visible = read();
    if (visible === acknowledged) return;
    sending = true;
    try {
      await send(visible);
      acknowledged = visible;
      failed = false;
    } catch (error) {
      // The daemon may have applied a request whose response was lost.
      acknowledged = undefined;
      if (!stopped && !failed) onError(error);
      failed = true;
      return;
    } finally {
      sending = false;
    }
    if (!stopped && read() !== acknowledged) void sync();
  }

  const timer = setInterval(() => void sync(), 5_000);
  timer.unref();
  void sync();
  return {
    sync: () => void sync(),
    stop() {
      stopped = true;
      clearInterval(timer);
    },
  };
}
