//! Dedicated Win32 message-pump thread for global hotkey registration and conflict fallback.
use super::*;

const HOTKEY_CONTROL: u32 = WM_APP + 11;

struct HotkeyRequest {
    enabled: bool,
    spec: crate::hotkey::Shortcut,
    reply: mpsc::SyncSender<Result<(), String>>,
}

fn should_attempt(
    shortcut: &str,
    enabled: bool,
    requested: &Option<(String, bool)>,
    attempted: &Option<(String, bool)>,
) -> bool {
    let matches = |pair: &Option<(String, bool)>| {
        pair.as_ref()
            .is_some_and(|(label, on)| label == shortcut && *on == enabled)
    };
    !matches(requested) && !matches(attempted)
}

fn registration_failed(
    requested: &Option<(String, bool)>,
    attempted: &Option<(String, bool)>,
) -> bool {
    !requested.as_ref().is_some_and(|(_, on)| *on) && attempted.as_ref().is_some_and(|(_, on)| *on)
}

pub struct Hotkey {
    thread_id: u32,
    join: Option<thread::JoinHandle<()>>,
    /// The last `(shortcut label, enabled)` pair the worker successfully applied.
    requested: Option<(String, bool)>,
    /// The last pair the worker attempted, including conflicts, to suppress repeated retries.
    attempted: Option<(String, bool)>,
    sender: mpsc::Sender<HotkeyRequest>,
}

impl Hotkey {
    pub fn new(notify: Notify, enabled: bool, shortcut: &str) -> Result<Self, String> {
        // Parsed here so an unreadable shortcut saved in the database still fails startup where it
        // used to, rather than only surfacing as a toast.
        crate::hotkey::parse(shortcut)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let (sender, receiver) = mpsc::channel::<HotkeyRequest>();
        let worker_notify = notify.clone();
        let join = thread::Builder::new()
            .name("edge-hotkey".into())
            .stack_size(128 * 1024)
            .spawn(move || unsafe {
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                let _ = tx.send(GetCurrentThreadId());
                let mut registered: Option<(i32, crate::hotkey::Shortcut)> = None;
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    if message.message == HOTKEY_CONTROL {
                        while let Ok(request) = receiver.try_recv() {
                            let result = if !request.enabled {
                                if let Some((old, _)) = registered.take() {
                                    let _ = UnregisterHotKey(None, old);
                                }
                                Ok(())
                            } else if registered
                                .as_ref()
                                .is_some_and(|(_, old)| *old == request.spec)
                            {
                                Ok(())
                            } else {
                                let id = if registered.as_ref().is_some_and(|(id, _)| *id == 1) {
                                    2
                                } else {
                                    1
                                };
                                // Register the replacement first, retaining the old binding on conflict.
                                match RegisterHotKey(
                                None,
                                id,
                                HOT_KEY_MODIFIERS(request.spec.modifiers) | MOD_NOREPEAT,
                                request.spec.key,
                            ) {
                                Ok(()) => {
                                    if let Some((old, _)) = registered.take() {
                                        let _ = UnregisterHotKey(None, old);
                                    }
                                    registered = Some((id, request.spec));
                                    Ok(())
                                }
                                Err(_) => Err(crate::i18n::t(
                                    "此呼出热键已被占用或不可用，已保留原热键",
                                    "Hotkey already in use or unavailable; kept previous shortcut.",
                                )
                                .into()),
                            }
                            };
                            let _ = request.reply.send(result);
                        }
                    } else if message.message == WM_HOTKEY
                        && registered
                            .as_ref()
                            .is_some_and(|(id, _)| *id as usize == message.wParam.0)
                    {
                        worker_notify(NativeSignal::Summon(crate::summon::SummonTrigger::Hotkey));
                    }
                }
                if let Some((id, _)) = registered {
                    let _ = UnregisterHotKey(None, id);
                }
            })
            .map_err(|error| error.to_string())?;
        let mut hotkey = Self {
            thread_id: rx.recv().map_err(|e| e.to_string())?,
            join: Some(join),
            requested: None,
            attempted: None,
            sender,
        };
        if let Err(error) = hotkey.configure(shortcut, enabled) {
            notify(NativeSignal::StatusMessage(format!(
                "{error}{}",
                crate::i18n::t("；可用托盘找回窗口", " (use tray icon to open window)")
            )));
        }
        Ok(hotkey)
    }

    pub fn configure(&mut self, shortcut: &str, enabled: bool) -> Result<(), String> {
        self.attempted = None;
        self.configure_inner(shortcut, enabled)
    }

    pub fn is_registered(&self) -> bool {
        self.requested.as_ref().is_some_and(|(_, on)| *on)
    }

    /// Returns `true` only when the last enabled registration attempt actually failed (not while
    /// intentionally disabled or paused during shortcut recording).
    pub fn is_registration_failed(&self) -> bool {
        registration_failed(&self.requested, &self.attempted)
    }

    fn configure_inner(&mut self, shortcut: &str, enabled: bool) -> Result<(), String> {
        let spec = crate::hotkey::parse(shortcut)?;
        let (reply, rx) = mpsc::sync_channel(1);
        self.sender
            .send(HotkeyRequest {
                enabled,
                spec: spec.clone(),
                reply,
            })
            .map_err(|e| e.to_string())?;
        unsafe {
            PostThreadMessageW(self.thread_id, HOTKEY_CONTROL, WPARAM(0), LPARAM(0))
                .map_err(|e| e.to_string())?;
        }
        match rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(Ok(())) => {
                self.requested = Some((shortcut.to_string(), enabled));
                self.attempted = if enabled {
                    Some((shortcut.to_string(), true))
                } else {
                    // Disabling clears conflict suppression so re-enabling (or leaving Strict
                    // protection) retries cleanly.
                    None
                };
                Ok(())
            }
            Ok(Err(text)) => {
                // Worker retains the previous registered hotkey on conflict; keep `self.requested`
                // synchronized with the live registration instead of erasing it.
                self.attempted = Some((shortcut.to_string(), enabled));
                Err(text)
            }
            Err(e) => {
                self.requested = None;
                self.attempted = Some((shortcut.to_string(), enabled));
                Err(e.to_string())
            }
        }
    }

    /// Re-applies `shortcut` unless it already confirmed or attempted that exact pair. A conflict
    /// therefore waits for an explicit settings change/reset or disable/re-enable cycle before
    /// trying the same pair again.
    pub fn set_enabled(&mut self, shortcut: &str, enabled: bool) {
        if !should_attempt(shortcut, enabled, &self.requested, &self.attempted) {
            return;
        }
        let _ = self.configure_inner(shortcut, enabled);
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_pair_is_suppressed_until_explicit_configure_or_disable_clears_it() {
        let requested = Some(("Ctrl+Alt+Space".to_string(), true));
        let mut attempted = Some(("Alt+Space".to_string(), true));
        assert!(!should_attempt("Alt+Space", true, &requested, &attempted));

        // Disabling clears attempt suppression (and matches a distinct enabled state).
        assert!(should_attempt("Alt+Space", false, &requested, &attempted));

        // configure() or disabling clears attempt suppression so retrying the same shortcut runs.
        attempted = None;
        assert!(should_attempt("Alt+Space", true, &requested, &attempted));
        assert!(should_attempt(
            "Ctrl+Space",
            true,
            &requested,
            &Some(("Alt+Space".into(), true))
        ));
    }

    #[test]
    fn registration_failed_distinguishes_intentional_pause_from_real_failure() {
        // Registered normally.
        assert!(!registration_failed(
            &Some(("Ctrl+Alt+Space".into(), true)),
            &Some(("Ctrl+Alt+Space".into(), true)),
        ));
        // Intentionally disabled or suspended while recording shortcuts.
        assert!(!registration_failed(
            &Some(("Ctrl+Alt+Space".into(), false)),
            &None,
        ));
        // Initial registration failure.
        assert!(registration_failed(
            &None,
            &Some(("Ctrl+Alt+Space".into(), true)),
        ));
        // Re-registration failure after suspend.
        assert!(registration_failed(
            &Some(("Ctrl+Alt+Space".into(), false)),
            &Some(("Ctrl+Alt+Space".into(), true)),
        ));
        // Conflict when replacing hotkey retains the previous active binding.
        assert!(!registration_failed(
            &Some(("Ctrl+Alt+Space".into(), true)),
            &Some(("Alt+Space".into(), true)),
        ));
    }
}
