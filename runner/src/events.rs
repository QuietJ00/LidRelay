// Darwin notifications carry no user data. They only invalidate a view.
// Scope the channel to this installation so Local and Remote stay separate.
#[cfg(target_os = "macos")]
mod native {
    use sha2::{Digest, Sha256};
    use std::ffi::CString;
    use std::sync::LazyLock;
    static CHANNEL: LazyLock<Option<CString>> = LazyLock::new(|| {
        let path = std::env::current_exe().ok()?.canonicalize().ok()?;
        CString::new(format!(
            "org.lidrelay.changes.{:x}",
            Sha256::digest(path.parent()?.as_os_str().as_encoded_bytes())
        ))
        .ok()
    });
    extern "C" {
        fn notify_post(name: *const libc::c_char) -> u32;
        fn notify_register_file_descriptor(
            name: *const libc::c_char,
            fd: *mut i32,
            flags: i32,
            token: *mut i32,
        ) -> u32;
        fn notify_cancel(token: i32) -> u32;
    }
    pub fn post() {
        if let Some(name) = CHANNEL.as_ref() {
            unsafe {
                notify_post(name.as_ptr());
            }
        }
    }
    pub fn listen() -> bool {
        use std::io::Write;
        let Some(name) = CHANNEL.as_ref() else {
            return false;
        };
        let (mut fd, mut token) = (-1, 0);
        if unsafe { notify_register_file_descriptor(name.as_ptr(), &mut fd, 0, &mut token) } != 0 {
            return false;
        }
        // Exactly one listener per app connection, released on stdin EOF.
        std::thread::spawn(move || {
            let mut poll = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let mut msg = 0u32;
            loop {
                if unsafe { libc::poll(&mut poll, 1, -1) } < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                if unsafe { libc::read(fd, (&mut msg as *mut u32).cast(), 4) } != 4 {
                    break;
                }
                // Bound invalidation traffic while many steps finish together.
                std::thread::sleep(std::time::Duration::from_millis(120));
                while unsafe { libc::poll(&mut poll, 1, 0) } > 0 && poll.revents & libc::POLLIN != 0
                {
                    if unsafe { libc::read(fd, (&mut msg as *mut u32).cast(), 4) } != 4 {
                        break;
                    }
                }
                if writeln!(std::io::stdout().lock(), "change").is_err() {
                    break;
                }
            }
            unsafe {
                notify_cancel(token);
            }
            let _ = writeln!(std::io::stdout().lock(), "offline");
        });
        true
    }
}
#[cfg(target_os = "macos")]
pub use native::listen;
#[cfg(not(target_os = "macos"))]
pub fn listen() -> bool {
    false
}
pub fn changed(path: &std::path::Path) {
    if matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some("checkpoint.json" | "projects.json" | "human-review.json" | "inbox.json")
    ) {
        #[cfg(target_os = "macos")]
        native::post();
    }
}
