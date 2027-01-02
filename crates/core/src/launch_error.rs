use crate::{Error, ErrorKind};
use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    App(String),
    Installer(String),
    Helper(String),
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockReason {
    ApplicationControl,
    Policy,
    Signature,
    Antivirus,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchBlock {
    pub target: LaunchTarget,
    pub reason: BlockReason,
    pub code: i32,
}

impl BlockReason {
    #[cfg(windows)]
    pub(crate) fn from_io(error: &io::Error) -> Option<(Self, i32)> {
        use windows::Win32::Foundation::{
            ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_INVALID_IMAGE_HASH, ERROR_SYSTEM_INTEGRITY_POLICY_VIOLATION,
            ERROR_VIRUS_DELETED, ERROR_VIRUS_INFECTED, WIN32_ERROR,
        };
        let code = error.raw_os_error()?;
        let reason = match WIN32_ERROR(code as u32) {
            ERROR_SYSTEM_INTEGRITY_POLICY_VIOLATION => Self::ApplicationControl,
            ERROR_ACCESS_DISABLED_BY_POLICY => Self::Policy,
            ERROR_INVALID_IMAGE_HASH => Self::Signature,
            ERROR_VIRUS_INFECTED => Self::Antivirus,
            ERROR_VIRUS_DELETED => Self::Removed,
            _ => return None,
        };
        Some((reason, code))
    }

    #[cfg(not(windows))]
    pub(crate) fn from_io(_: &io::Error) -> Option<(Self, i32)> {
        None
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::ApplicationControl => {
                "An application control policy blocked the file. On Windows 11, check Smart App Control \
                in Windows Security. On a managed PC, contact your administrator."
            }
            Self::Policy => "A Windows policy blocked the file. Contact your administrator.",
            Self::Signature => "Windows could not verify the digital signature. Check with the publisher.",
            Self::Antivirus => "Your antivirus blocked the file. Check Protection history in Windows Security.",
            Self::Removed => "Your antivirus removed the file. Check Protection history in Windows Security.",
        }
    }
}

impl LaunchTarget {
    pub fn failed(self, error: &io::Error) -> Error {
        let Some((reason, code)) = BlockReason::from_io(error) else {
            return match self {
                Self::Update => Error::new(format!("the new version does not start on this computer: {error}")),
                _ => Error::new(error.to_string()),
            };
        };
        let action = match &self {
            Self::App(name) => format!("Could not start {name}"),
            Self::Installer(name) => format!("Could not start the installer {name}"),
            Self::Helper(name) => format!("Could not start the helper program {name}"),
            Self::Update => "Could not start the Rustyard update".into(),
        };
        let message = if self == Self::Update && matches!(reason, BlockReason::Antivirus | BlockReason::Removed) {
            let removed = if reason == BlockReason::Removed {
                " and removed the file"
            } else {
                ""
            };
            format!(
                "your antivirus blocked the new version{removed} (Windows error {code}), so the update could not finish. \
                Open Protection history in Windows Security to see why. It can be a false alarm, but do not turn the antivirus \
                off or allow the file. Please report it at https://github.com/rustyardorg/rustyard/issues"
            )
        } else {
            format!("{action} (Windows error {code}). {}", reason.explanation())
        };
        Error(
            message,
            ErrorKind::Launch(Box::new(LaunchBlock {
                target: self,
                reason,
                code,
            })),
        )
    }
}
