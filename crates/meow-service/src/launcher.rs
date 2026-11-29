//! `meowctl run`: wait for a physical default route, then exec the core.
//!
//! LaunchDaemons can start before Wi-Fi/Ethernet is ready; starting TUN too
//! early leaves the core alive with TUN disabled. This replaces
//! `start-headless.sh` with the same loop.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::error::ServiceError;

pub fn run_core(core: &Path, run_dir: &Path, config: &Path) -> Result<(), ServiceError> {
    use std::os::unix::process::CommandExt as _;

    println!("meowctl: waiting for a physical IPv4 default route");
    loop {
        if physical_default_route_ready() {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }

    println!("meowctl: starting {}", core.display());
    let error = Command::new(core)
        .arg("-d")
        .arg(run_dir)
        .arg("-f")
        .arg(config)
        .exec();
    Err(error.into())
}

fn physical_default_route_ready() -> bool {
    let Some(interface) = default_interface() else {
        return false;
    };
    if interface.is_empty() || interface == "lo0" || interface.starts_with("utun") {
        return false;
    }

    Command::new("/sbin/ifconfig")
        .arg(&interface)
        .output()
        .ok()
        .is_some_and(|output| String::from_utf8_lossy(&output.stdout).contains("inet "))
}

fn default_interface() -> Option<String> {
    let output = Command::new("/sbin/route")
        .args(["-n", "get", "default"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("interface:")
            .map(|value| value.trim().to_string())
    })
}
