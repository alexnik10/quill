//! `td_json_client` functions that keep what is sent and answer nothing:
//! the library behind `LiveConnect::stub`.
use super::*;
use std::sync::Mutex;
use std::sync::atomic::AtomicI32;

static SENT: Mutex<Vec<(i32, String)>> = Mutex::new(Vec::new());
static CLIENTS: AtomicI32 = AtomicI32::new(1);

unsafe extern "C" fn create_client_id() -> c_int {
    CLIENTS.fetch_add(1, Ordering::Relaxed)
}

unsafe extern "C" fn send(client_id: c_int, request: *const c_char) {
    if request.is_null() {
        return;
    }
    // SAFETY: `TdJson::send` passes a NUL-terminated string that lives for
    // the call.
    let request = unsafe { CStr::from_ptr(request) };
    if let Ok(mut sent) = SENT.lock() {
        sent.push((client_id, request.to_string_lossy().into_owned()));
    }
}

unsafe extern "C" fn receive(_timeout: f64) -> *const c_char {
    std::ptr::null()
}

unsafe extern "C" fn execute(_request: *const c_char) -> *const c_char {
    std::ptr::null()
}

unsafe extern "C" fn set_log_message_callback(
    _level: c_int,
    _callback: Option<unsafe extern "C" fn(c_int, *const c_char)>,
) {
}

impl TdJson {
    /// The recording library; `None` when the running program's own handle
    /// cannot be taken.
    pub fn recording() -> Option<Self> {
        #[cfg(unix)]
        let library = Library::from(libloading::os::unix::Library::this());
        #[cfg(windows)]
        let library = Library::from(libloading::os::windows::Library::this().ok()?);
        Some(Self {
            _library: library,
            create_client_id,
            send,
            receive,
            execute,
            set_log_message_callback,
        })
    }

    /// What `client_id` has sent, in order.
    pub fn recorded(client_id: i32) -> Vec<String> {
        SENT.lock()
            .map(|sent| {
                sent.iter()
                    .filter(|(client, _)| *client == client_id)
                    .map(|(_, request)| request.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}
