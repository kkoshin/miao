//! Privileged invocation through AppleScript's administrator prompt.
//!
//! Arguments are passed as `osascript` argv and quoted with `quoted form of`,
//! so user-provided values never go through a hand-built shell string.

use std::path::Path;

use crate::error::ServiceError;

#[cfg(target_os = "macos")]
pub fn run_as_admin(program: &Path, args: &[String]) -> Result<String, ServiceError> {
    let script = r#"on run argv
    set command to quoted form of (item 1 of argv)
    repeat with i from 2 to (count of argv)
        set command to command & " " & quoted form of (item i of argv)
    end repeat
    do shell script command with administrator privileges
end run"#;

    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .arg("--")
        .arg(program)
        .args(args)
        .output()?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(ServiceError::Authorization(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn run_as_admin(_program: &Path, _args: &[String]) -> Result<String, ServiceError> {
    Err(ServiceError::Unsupported("管理员授权"))
}
