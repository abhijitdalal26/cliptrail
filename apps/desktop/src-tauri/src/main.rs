// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "windows")]
    if std::env::args().any(|arg| arg == "--firewall-authorize-local") {
        std::process::exit(if cliptrail_desktop_lib::run_firewall_helper().is_ok() {
            0
        } else {
            1
        });
    }

    // `cliptrail --mcp`: serve MCP on stdin/stdout for an AI assistant
    // (Settings → AI assistants) instead of starting the app.
    if std::env::args().skip(1).any(|a| a == "--mcp") {
        cliptrail_desktop_lib::run_mcp();
    }
    cliptrail_desktop_lib::run()
}
