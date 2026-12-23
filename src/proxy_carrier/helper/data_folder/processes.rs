//! On Windows WebView2's browser process and its children outlive the
//! helper and keep the folder's files open until they exit by themselves.
//! A job holds each helper and everything it starts.

use std::process::Child;

#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JobObjectBasicProcessIdList,
    QueryInformationJobObject, TerminateJobObject,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};

/// Process ids one look at a job takes; a helper and its web view are a
/// dozen or so. More are met on the next look.
#[cfg(windows)]
const ONE_LOOK: usize = 256;

/// `JOBOBJECT_BASIC_PROCESS_ID_LIST` with room for [`ONE_LOOK`] ids.
#[cfg(windows)]
#[repr(C)]
struct ProcessIds {
    assigned: u32,
    listed: u32,
    ids: [usize; ONE_LOOK],
}

#[cfg(windows)]
#[derive(Debug)]
pub(super) struct Processes {
    job: Option<OwnedHandle>,
}

#[cfg(windows)]
impl Processes {
    pub(super) fn new() -> Self {
        // SAFETY: both arguments are optional and null asks for an unnamed
        // job with default security.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        // SAFETY: a non-null result is an open handle that only this value
        // owns.
        let job = (!job.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(job) });
        Self { job }
    }

    pub(super) fn add(&self, child: &Child) {
        if let Some(job) = &self.job {
            // SAFETY: both handles stay open for the call.
            let _ = unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
        }
    }

    /// End every process of the job and return once each has exited.
    /// `TerminateJobObject` only starts that: until a process is gone its
    /// files are still open.
    pub(super) fn end_all(&self) {
        let Some(job) = &self.job else {
            return;
        };
        loop {
            // Opened while they run, so each handle is that process's.
            let members = members(job);
            // SAFETY: the handle stays open for the call.
            if unsafe { TerminateJobObject(job.as_raw_handle(), 0) } == 0 {
                return;
            }
            if members.is_empty() {
                return;
            }
            for member in members {
                // SAFETY: the handle stays open for the call. A terminated
                // process always ends, so no time limit is set.
                unsafe { WaitForSingleObject(member.as_raw_handle(), INFINITE) };
            }
            // Again for any the job took on meanwhile.
        }
    }
}

/// Handles on the processes running in `job`, for waiting on them.
#[cfg(windows)]
fn members(job: &OwnedHandle) -> Vec<OwnedHandle> {
    let mut list = ProcessIds {
        assigned: 0,
        listed: 0,
        ids: [0; ONE_LOOK],
    };
    let size = u32::try_from(std::mem::size_of::<ProcessIds>()).unwrap_or(u32::MAX);
    // SAFETY: `list` is writable, laid out as the class asks and `size`
    // bytes long. With more processes than it holds the call fails after
    // filling it, so `listed` is read either way (it starts at 0).
    unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicProcessIdList,
            (&raw mut list).cast(),
            size,
            std::ptr::null_mut(),
        )
    };
    let listed = usize::try_from(list.listed).unwrap_or(0);
    list.ids
        .iter()
        .take(listed)
        .filter_map(|&id| {
            let id = u32::try_from(id).ok()?;
            let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
            // SAFETY: no pointers; a process that already exited gives null.
            let process = unsafe { OpenProcess(access, 0, id) };
            // SAFETY: a non-null result is an open handle that only this
            // value owns.
            let process =
                (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })?;
            // The id may have passed to another process since the list.
            let mut inside = 0;
            // SAFETY: both handles stay open, `inside` is writable.
            let asked = unsafe {
                IsProcessInJob(process.as_raw_handle(), job.as_raw_handle(), &mut inside)
            };
            (asked != 0 && inside != 0).then_some(process)
        })
        .collect()
}

#[cfg(not(windows))]
#[derive(Debug)]
pub(super) struct Processes;

#[cfg(not(windows))]
impl Processes {
    pub(super) fn new() -> Self {
        Self
    }

    pub(super) fn add(&self, _child: &Child) {}

    pub(super) fn end_all(&self) {}
}
