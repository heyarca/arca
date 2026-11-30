use std::sync::{Mutex, MutexGuard};

/// Locks a mutex without panicking on poisoning: after another thread failed
/// mid-operation, the shared state is still usable (it is reset-on-next-use),
/// so the guard is recovered instead of crashing the caller.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
