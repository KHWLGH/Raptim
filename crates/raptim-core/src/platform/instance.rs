//! Per-data-directory single-instance mutex, secondary-instance wakeup listener, and typed
//! native background signal definitions.

use super::{OwnedHandle, wide};
use std::{
    hash::{Hash, Hasher},
    path::Path,
    sync::Arc,
    thread,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_EVENT, WAIT_OBJECT_0},
        System::Threading::{
            CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForMultipleObjects,
        },
    },
    core::PCWSTR,
};

/// Strongly-typed native background notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeSignal {
    Summon(crate::summon::SummonTrigger),
    StatusMessage(String),
    TrayShow,
    TraySettings,
    TrayQuit,
    TrayRestorePosition,
    SecondaryInstanceSummon,
    EdgeHoverReveal(u64),
    FrameClockTick(u64),
    ForegroundChanged,
    TrayTogglePin,
    TrayToggleProtectionBypass,
    DisplayChanged,
    SystemThemeChanged,
    SessionEnding,
}

impl NativeSignal {
    pub fn requires_ticket(&self) -> bool {
        matches!(
            self,
            Self::Summon(_)
                | Self::EdgeHoverReveal(_)
                | Self::TrayShow
                | Self::TraySettings
                | Self::TrayRestorePosition
                | Self::SecondaryInstanceSummon
        )
    }
}

pub type Notify = Arc<dyn Fn(NativeSignal) + Send + Sync>;

/// What one `WaitForMultipleObjects` return means for the summon waiter. The handles are ordered
/// `[stop, event]`, so only index 0 ends the thread. Everything that is not index 1 — `WAIT_FAILED`
/// included — is retried: a waiter that exits on a transient failure takes second-instance summoning
/// down with it for the rest of the run, and nothing re-arms it.
#[derive(PartialEq, Debug)]
pub(super) enum Wait {
    Stop,
    Summon,
    Retry,
}

pub(super) fn classify_wait(result: WAIT_EVENT) -> Wait {
    if result == WAIT_OBJECT_0 {
        Wait::Stop
    } else if result == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
        Wait::Summon
    } else {
        Wait::Retry
    }
}

pub struct Instance {
    _mutex: OwnedHandle,
    event: OwnedHandle,
    stop: OwnedHandle,
    waiter: Option<thread::JoinHandle<()>>,
}

impl Instance {
    /// One instance per data directory; no existing instance can be bypassed by a second writer.
    pub fn acquire(data_dir: &Path) -> Result<Option<Self>, String> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        data_dir.to_string_lossy().to_lowercase().hash(&mut hasher);
        let prefix = format!("Local\\Raptim-{:016x}", hasher.finish());
        let mutex_name = wide(&prefix);
        let event_name = wide(&format!("{prefix}-show"));
        unsafe {
            let mutex = OwnedHandle(
                CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()))
                    .map_err(|e| e.to_string())?,
            );
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let event = OwnedHandle(
                CreateEventW(None, false, false, PCWSTR(event_name.as_ptr()))
                    .map_err(|e| e.to_string())?,
            );
            if exists {
                SetEvent(event.0).map_err(|e| e.to_string())?;
                return Ok(None);
            }
            Ok(Some(Self {
                _mutex: mutex,
                event,
                stop: OwnedHandle(
                    CreateEventW(None, true, false, None).map_err(|e| e.to_string())?,
                ),
                waiter: None,
            }))
        }
    }

    pub fn listen(&mut self, notify: Notify) {
        if self.waiter.is_some() {
            return;
        }
        let event = self.event.0.0 as usize;
        let stop = self.stop.0.0 as usize;
        self.waiter = thread::Builder::new()
            .name("edge-instance-listener".into())
            .stack_size(128 * 1024)
            .spawn(move || unsafe {
                let handles = [HANDLE(stop as _), HANDLE(event as _)];
                loop {
                    match classify_wait(WaitForMultipleObjects(&handles, false, INFINITE)) {
                        Wait::Stop => break,
                        Wait::Summon => notify(NativeSignal::SecondaryInstanceSummon),
                        // Back off rather than spin: if a call is failing it will keep failing, and a
                        // hot loop here costs more than the summon it is waiting for.
                        Wait::Retry => thread::sleep(std::time::Duration::from_millis(50)),
                    }
                }
            })
            .ok();
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop.0);
        }
        if let Some(worker) = self.waiter.take() {
            let _ = worker.join();
        }
    }
}
