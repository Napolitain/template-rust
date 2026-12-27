//! Linux permissions for the executable. Apply once before starting workers.
use landlock::{
    ABI, Access, AccessFs, AccessNet, RestrictionStatus, Ruleset, RulesetAttr, RulesetError,
};

// Request known rights. The crate negotiates the supported subset at runtime.
fn landlock() -> Result<RestrictionStatus, RulesetError> {
    let mut rules = Ruleset::default().handle_access(AccessNet::from_all(ABI::V10))?;
    // Only the instrumented PGO training build needs to open profile files.
    // Keep the control flow identical when consuming the collected profiles.
    let training = option_env!("APP_WRITE_PROFILES") == Some("1");
    if !std::hint::black_box(training) {
        rules = rules.handle_access(AccessFs::from_all(ABI::V10))?;
    }
    // A greeting needs no exceptions for paths or ports.
    rules.create()?.restrict_self()
}

#[cfg(feature = "seccomp")]
fn seccomp() -> Result<(), libseccomp::error::SeccompError> {
    use libseccomp::{ScmpAction, ScmpFilterContext, ScmpSyscall};

    let mut filter = ScmpFilterContext::new(ScmpAction::Allow)?;
    for name in [
        "ptrace",
        "bpf",
        "perf_event_open",
        "process_vm_readv",
        "process_vm_writev",
        "pidfd_getfd",
        "socket",
        "socketpair",
        "connect",
        "io_uring_setup",
        "execve",
        "execveat",
    ] {
        filter.add_rule(ScmpAction::Errno(1), ScmpSyscall::from_name(name)?)?;
    }
    filter.load()
}

pub fn apply(diagnostics: bool) {
    let status = landlock();
    #[cfg(feature = "seccomp")]
    let filter = seccomp();
    if diagnostics {
        eprintln!("security: landlock={status:?}");
        #[cfg(feature = "seccomp")]
        eprintln!("security: seccomp={filter:?}");
        #[cfg(not(feature = "seccomp"))]
        eprintln!("security: seccomp=off");
    }
}

#[cfg(test)]
mod tests {
    use landlock::{ABI, LandlockStatus, RulesetStatus};
    use std::{
        fs,
        io::ErrorKind,
        net::{TcpListener, UdpSocket},
        thread,
    };

    // Keep irreversible restrictions on a disposable thread so the harness
    // can still open its own files and flush coverage.
    #[test]
    fn report_startup() -> thread::Result<()> {
        thread::spawn(|| {
            super::apply(true);
            #[cfg(feature = "seccomp")]
            assert_eq!(
                TcpListener::bind("127.0.0.1:0")
                    .err()
                    .and_then(|e| e.raw_os_error()),
                Some(1)
            );
        })
        .join()
    }

    #[test]
    fn restrict_greeting() -> thread::Result<()> {
        thread::spawn(|| {
            assert!(fs::read_dir(".").is_ok());
            let tcp = || {
                TcpListener::bind("127.0.0.1:0")
                    .err()
                    .and_then(|e| e.raw_os_error())
            };
            let udp = || {
                UdpSocket::bind("127.0.0.1:0")
                    .err()
                    .and_then(|e| e.raw_os_error())
            };
            assert_eq!((tcp(), udp()), (None, None));
            let Ok(status) = super::landlock() else {
                panic!("Landlock setup failed")
            };
            if let LandlockStatus::Available { effective_abi, .. } = status.landlock {
                assert_ne!(status.ruleset, RulesetStatus::NotEnforced);
                assert!(status.no_new_privs);
                assert_eq!(
                    fs::read_dir(".").err().map(|e| e.kind()),
                    Some(ErrorKind::PermissionDenied)
                );
                let denied = |abi| (effective_abi >= abi).then_some(13); // EACCES
                assert_eq!(tcp(), denied(ABI::V4));
                assert_eq!(udp(), denied(ABI::V10));
            } else {
                assert_eq!(status.ruleset, RulesetStatus::NotEnforced);
                assert!(fs::read_dir(".").is_ok());
                assert_eq!((tcp(), udp()), (None, None));
            }
            #[cfg(feature = "seccomp")]
            {
                assert!(super::seccomp().is_ok());
                assert_eq!(tcp(), Some(1)); // EPERM
            }
        })
        .join()
    }
}
