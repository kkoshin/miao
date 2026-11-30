//! Run the core's own `-t` (test config) before persisting or reloading.

use std::path::Path;
use std::process::Command;

use crate::error::ServiceError;

pub fn validate_config(core: &Path, run_dir: &Path, config: &Path) -> Result<(), ServiceError> {
    let output = Command::new(core)
        .arg("-t")
        .arg("-d")
        .arg(run_dir)
        .arg("-f")
        .arg(config)
        .output()?;

    if output.status.success() {
        return Ok(());
    }

    let mut message = String::new();
    message.push_str(&String::from_utf8_lossy(&output.stdout));
    message.push_str(&String::from_utf8_lossy(&output.stderr));
    Err(ServiceError::Validation(message.trim().to_string()))
}
