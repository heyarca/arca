/// Polls a condition with real timers; for stream reconnects that settle in
/// milliseconds this beats arbitrary sleeps and never hangs past the deadline.
export async function waitFor(predicate: () => boolean, timeoutMs = 2_000, stepMs = 10): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error("waitFor timed out");
    await new Promise((resolve) => setTimeout(resolve, stepMs));
  }
}
