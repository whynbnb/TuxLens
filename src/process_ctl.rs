//! Process control helpers: signals, niceness and CPU affinity.
//!
//! Actions are sent directly through libc, so they work for the current
//! user's processes without any helper daemon. Permission errors are reported
//! back to the UI; TuxLens does not escalate privileges behind the user's back.

use std::io;

use crate::i18n;
use crate::tf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalAction {
    Term,
    Kill,
    Stop,
    Cont,
}

impl SignalAction {
    pub fn signal(self) -> i32 {
        match self {
            SignalAction::Term => libc::SIGTERM,
            SignalAction::Kill => libc::SIGKILL,
            SignalAction::Stop => libc::SIGSTOP,
            SignalAction::Cont => libc::SIGCONT,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SignalAction::Term => i18n::tr("结束", "End"),
            SignalAction::Kill => i18n::tr("强制终止", "Kill"),
            SignalAction::Stop => i18n::tr("暂停", "Halt"),
            SignalAction::Cont => i18n::tr("继续", "Continue"),
        }
    }

    pub fn past_verb(self) -> &'static str {
        match self {
            SignalAction::Term => i18n::tr("结束", "Ended"),
            SignalAction::Kill => i18n::tr("强制终止", "Killed"),
            SignalAction::Stop => i18n::tr("暂停", "Halted"),
            SignalAction::Cont => i18n::tr("继续", "Continued"),
        }
    }

    pub fn confirm_title(self, target: &str, is_app: bool) -> String {
        match (self, is_app) {
            (SignalAction::Term, true) => {
                tf!("结束应用“{target}”？", "End app “{target}”?")
            }
            (SignalAction::Term, false) => {
                tf!("结束进程“{target}”？", "End process “{target}”?")
            }
            (SignalAction::Kill, true) => {
                tf!("强制终止应用“{target}”？", "Kill app “{target}”?")
            }
            (SignalAction::Kill, false) => {
                tf!("强制终止进程“{target}”？", "Kill process “{target}”?")
            }
            (SignalAction::Stop, true) => {
                tf!("暂停应用“{target}”？", "Halt app “{target}”?")
            }
            (SignalAction::Stop, false) => {
                tf!("暂停进程“{target}”？", "Halt process “{target}”?")
            }
            (SignalAction::Cont, true) => {
                tf!("继续应用“{target}”？", "Continue app “{target}”?")
            }
            (SignalAction::Cont, false) => {
                tf!("继续进程“{target}”？", "Continue process “{target}”?")
            }
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SignalAction::Term => "x",
            SignalAction::Kill => "trash",
            SignalAction::Stop => "pause",
            SignalAction::Cont => "play",
        }
    }
}

fn format_error(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => i18n::tr(
            "权限不足：只能控制同一用户的进程",
            "Permission denied: only processes owned by the same user can be controlled",
        )
        .to_string(),
        _ => {
            if error.raw_os_error() == Some(libc::ESRCH) {
                i18n::tr("进程已退出", "Process has already exited").to_string()
            } else {
                error.to_string()
            }
        }
    }
}

pub fn send_signal(pid: u32, action: SignalAction) -> Result<(), String> {
    let result = unsafe { libc::kill(pid as libc::pid_t, action.signal()) };
    if result == 0 {
        Ok(())
    } else {
        Err(format_error(io::Error::last_os_error()))
    }
}

/// Sends a signal to every PID and returns `(succeeded, failures)`.
pub fn send_signal_many(pids: &[u32], action: SignalAction) -> (usize, Vec<(u32, String)>) {
    let mut ok = 0usize;
    let mut failures = Vec::new();
    for &pid in pids {
        match send_signal(pid, action) {
            Ok(()) => ok += 1,
            Err(err) => failures.push((pid, err)),
        }
    }
    (ok, failures)
}

pub fn set_nice(pid: u32, nice: i32) -> Result<(), String> {
    let nice = nice.clamp(-20, 19);
    let result = unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) };
    if result == 0 {
        Ok(())
    } else {
        Err(format_error(io::Error::last_os_error()))
    }
}

/// Reads the CPU affinity mask for `pid`, returning one flag per logical CPU.
pub fn read_affinity(pid: u32, cpu_count: usize) -> Option<Vec<bool>> {
    let size = std::mem::size_of::<libc::cpu_set_t>().max(8);
    let mut buffer = vec![0u8; size];
    let result = unsafe {
        libc::sched_getaffinity(
            pid as libc::pid_t,
            size,
            buffer.as_mut_ptr() as *mut libc::cpu_set_t,
        )
    };
    if result != 0 {
        return None;
    }
    let bits = size * 8;
    let count = cpu_count.clamp(1, bits);
    Some(
        (0..count)
            .map(|index| (buffer[index / 8] >> (index % 8)) & 1 == 1)
            .collect(),
    )
}

pub fn set_affinity(pid: u32, allowed: &[bool]) -> Result<(), String> {
    if !allowed.iter().any(|value| *value) {
        return Err(i18n::tr("至少选择一个 CPU 核心", "Select at least one CPU core").into());
    }
    let size = std::mem::size_of::<libc::cpu_set_t>().max(8);
    let mut buffer = vec![0u8; size];
    let bits = size * 8;
    for (index, enabled) in allowed.iter().enumerate() {
        if *enabled && index < bits {
            buffer[index / 8] |= 1 << (index % 8);
        }
    }
    let result = unsafe {
        libc::sched_setaffinity(
            pid as libc::pid_t,
            size,
            buffer.as_ptr() as *const libc::cpu_set_t,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(format_error(io::Error::last_os_error()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_affinity_is_readable() {
        let pid = std::process::id();
        let mask = read_affinity(pid, 64).expect("sched_getaffinity should work on self");
        assert_eq!(mask.len(), 64);
        assert!(mask.iter().any(|enabled| *enabled));
        // Re-applying the current mask must succeed.
        let current: Vec<bool> = mask.clone();
        set_affinity(pid, &current).expect("setting the same affinity should succeed");
    }

    #[test]
    fn empty_affinity_is_rejected() {
        assert!(set_affinity(std::process::id(), &[false, false]).is_err());
    }

    #[test]
    fn signals_stop_continue_and_terminate_a_child() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        send_signal(pid, SignalAction::Stop).expect("SIGSTOP");
        let mut stopped = false;
        for _ in 0..40 {
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                if stat.contains(") T ") {
                    stopped = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(stopped, "child should enter stopped state");

        set_nice(pid, 5).expect("raising niceness of own child should succeed");
        send_signal(pid, SignalAction::Cont).expect("SIGCONT");
        let mut running = false;
        for _ in 0..40 {
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                if stat.contains(") S ") || stat.contains(") R ") {
                    running = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(running, "child should resume after SIGCONT");

        send_signal(pid, SignalAction::Term).expect("SIGTERM");
        let status = child.wait().expect("wait for child");
        assert!(!status.success());
    }
}
