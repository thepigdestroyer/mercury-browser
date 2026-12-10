// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The screen wake lock that the engine takes through the embedder: `servo::WakeLockDelegate`
//! over [`DisplayAwake`], the OS side.
//!
//! The constellation counts the locks per pipeline (the page lane's ledger) and calls
//! `acquire` only when the first lock is taken and `release` when the last one goes, so one
//! `keep_awake` / `allow_sleep` pair reaches the OS per period. The preference
//! `dom_wakelock_enabled` is pinned off until the hands-on check.

use std::error::Error;
use std::fmt;
use std::io;
use std::sync::Arc;

use servo::{WakeLockDelegate, WakeLockType};

/// The OS side of a display wake lock.
pub trait DisplayAwake: Send + Sync {
    /// Keep the display awake. Called when the first wake lock is taken.
    fn keep_awake(&self) -> Result<(), String>;
    /// Let the display sleep. Called when the last wake lock is released.
    fn allow_sleep(&self) -> Result<(), String>;
}

/// A handle to the display side, comparable by identity so that [`RuntimeOptions`] stays
/// comparable.
///
/// [`RuntimeOptions`]: crate::RuntimeOptions
#[derive(Clone)]
pub struct DisplayAwakeHandle(pub Arc<dyn DisplayAwake>);

impl fmt::Debug for DisplayAwakeHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("DisplayAwakeHandle")
    }
}

impl PartialEq for DisplayAwakeHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for DisplayAwakeHandle {}

/// The screen wake-lock delegate of the engine.
pub struct MercuryWakeLock(pub Arc<dyn DisplayAwake>);

impl WakeLockDelegate for MercuryWakeLock {
    fn acquire(&self, type_: WakeLockType) -> Result<(), Box<dyn Error>> {
        match type_ {
            WakeLockType::Screen => self
                .0
                .keep_awake()
                .map_err(|message| io::Error::other(message).into()),
        }
    }

    fn release(&self, type_: WakeLockType) -> Result<(), Box<dyn Error>> {
        match type_ {
            WakeLockType::Screen => self
                .0
                .allow_sleep()
                .map_err(|message| io::Error::other(message).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct FakeDisplay {
        calls: Mutex<Vec<&'static str>>,
        refuse: bool,
    }

    impl DisplayAwake for FakeDisplay {
        fn keep_awake(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("keep_awake");
            if self.refuse {
                Err("the system refused the display assertion".to_owned())
            } else {
                Ok(())
            }
        }

        fn allow_sleep(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("allow_sleep");
            Ok(())
        }
    }

    #[test]
    fn wake_lock_delegate_calls_the_fake() {
        let fake = Arc::new(FakeDisplay::default());
        let delegate = MercuryWakeLock(Arc::clone(&fake) as Arc<dyn DisplayAwake>);

        delegate.acquire(WakeLockType::Screen).expect("acquired");
        delegate.release(WakeLockType::Screen).expect("released");

        assert_eq!(*fake.calls.lock().unwrap(), ["keep_awake", "allow_sleep"]);
    }

    #[test]
    fn an_os_error_is_returned_not_panicked() {
        let fake = Arc::new(FakeDisplay {
            refuse: true,
            ..FakeDisplay::default()
        });
        let delegate = MercuryWakeLock(Arc::clone(&fake) as Arc<dyn DisplayAwake>);

        let error = delegate
            .acquire(WakeLockType::Screen)
            .expect_err("the fake refused");
        assert!(error.to_string().contains("refused"), "{error}");
    }
}
