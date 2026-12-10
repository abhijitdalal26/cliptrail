use std::os::windows::ffi::OsStringExt;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

#[derive(Clone, Copy)]
enum Protocol {
    Tcp,
    Udp,
}

impl Protocol {
    fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }

    fn rule_name(self) -> &'static str {
        match self {
            Self::Tcp => "ClipTrail-LAN-Sync-TCP",
            Self::Udp => "ClipTrail-LAN-Sync-UDP",
        }
    }
}

/// Windows sees phone hotspots as Public networks. Ask once for an app-specific
/// rule that only accepts local-subnet traffic; this leaves the network profile
/// and rules for other applications unchanged.
pub(crate) async fn ensure_local_network_access() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(ensure_local_network_access_blocking)
        .await
        .map_err(|_| "Windows firewall setup did not finish".to_string())?
}

fn ensure_local_network_access_blocking() -> Result<(), String> {
    let program = std::env::current_exe()
        .map_err(|_| "Couldn't find the ClipTrail app to authorize".to_string())?;
    if rules_are_ready(&program) {
        return Ok(());
    }

    let script = format!(
        "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process -FilePath {} -ArgumentList '--firewall-authorize-local' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode }} catch {{ if ($_.Exception.HResult -eq -2147023673) {{ exit 1223 }}; exit 1 }}",
        ps_literal(&program.to_string_lossy())
    );
    let powershell = powershell_path()?;
    let result = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|_| "Couldn't open Windows firewall permission".to_string())?;

    if result.status.code() == Some(1223) {
        return Err(
            "Windows firewall permission was cancelled. Approve it to pair your phone.".into(),
        );
    }
    if !result.status.success() || !rules_are_ready(&program) {
        return Err("Windows couldn't allow ClipTrail on your local network. Try pairing again and approve the Windows prompt.".into());
    }
    Ok(())
}

fn rules_are_ready(program: &Path) -> bool {
    let expected = ps_literal(&program.to_string_lossy());
    let script = format!(
        "$expected = {expected}; foreach ($name in @('ClipTrail-LAN-Sync-TCP', 'ClipTrail-LAN-Sync-UDP')) {{ $r = Get-NetFirewallRule -PolicyStore ActiveStore -DisplayName $name -ErrorAction SilentlyContinue; if (@($r).Count -ne 1 -or $r.Profile -ne 'Any' -or $r.Enabled -ne 'True' -or $r.Direction -ne 'Inbound' -or $r.Action -ne 'Allow') {{ exit 1 }}; $app = $r | Get-NetFirewallApplicationFilter; $port = $r | Get-NetFirewallPortFilter; $address = $r | Get-NetFirewallAddressFilter; if ($app.Program -ine $expected -or $port.LocalPort -ne '1024-65535' -or $port.Protocol -ne $name.Split('-')[-1] -or @($address.RemoteAddress).Count -ne 1 -or $address.RemoteAddress -notcontains 'LocalSubnet') {{ exit 1 }} }}; exit 0"
    );
    let Ok(powershell) = powershell_path() else {
        return false;
    };
    let script = format!(
        "{}; if (@(Get-ClipTrailPromptBlocks).Count -gt 0) {{ exit 1 }}; {script}",
        prompt_blocks_script(program, "ActiveStore")
    );
    Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .is_ok_and(|output| output.status.success())
}

// Windows creates "TCP/UDP Query User" rules when its first-listen prompt is
// declined. Match those local rules only, leaving administrator policy intact.
fn prompt_blocks_script(program: &Path, store: &str) -> String {
    let path = ps_literal(&program.to_string_lossy());
    format!(
        r#"$ErrorActionPreference = 'Stop'
function Get-ClipTrailPromptBlocks {{
    Get-NetFirewallRule -PolicyStore '{store}' -Enabled True -Direction Inbound -Action Block |
        Where-Object {{
            $_.PolicyStoreSourceType -eq 'Local' -and
            $_.Profile -eq 'Public' -and
            $_.Name -match '^(TCP|UDP) Query User\{{[0-9a-f-]+\}}' -and
            ($_ | Get-NetFirewallApplicationFilter).Program -ieq {path}
        }}
}}"#
    )
}

fn ps_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = vec![0u16; 32_768];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err("Couldn't locate Windows system tools".into());
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len])))
}

fn powershell_path() -> Result<PathBuf, String> {
    Ok(system_directory()?
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe"))
}

fn rule_args(protocol: Protocol, program: &Path) -> Vec<OsString> {
    [
        "advfirewall".to_owned(),
        "firewall".to_owned(),
        "add".to_owned(),
        "rule".to_owned(),
        format!("name={}", protocol.rule_name()),
        "dir=in".to_owned(),
        "action=allow".to_owned(),
        format!(r#"program="{}""#, program.display()),
        format!("protocol={}", protocol.as_str()),
        "localport=1024-65535".to_owned(),
        "remoteip=localsubnet".to_owned(),
        "profile=any".to_owned(),
        "enable=yes".to_owned(),
    ]
    .into_iter()
    .map(Into::into)
    .collect()
}

fn delete_rule_args(protocol: Protocol) -> [OsString; 5] {
    [
        "advfirewall".into(),
        "firewall".into(),
        "delete".into(),
        "rule".into(),
        format!("name={}", protocol.rule_name()).into(),
    ]
}

/// Entry point for the short-lived, UAC-elevated helper invocation.
pub(crate) fn run_elevated_helper() -> Result<(), String> {
    let program =
        std::env::current_exe().map_err(|_| "Couldn't find the ClipTrail app".to_string())?;
    let netsh = system_directory()?.join("netsh.exe");
    for protocol in [Protocol::Tcp, Protocol::Udp] {
        let _ = Command::new(&netsh)
            .args(delete_rule_args(protocol))
            .status();
        let status = Command::new(&netsh)
            .args(rule_args(protocol, &program))
            .status()
            .map_err(|_| "Windows firewall setup could not run".to_string())?;
        if !status.success() {
            return Err("Windows firewall setup failed".into());
        }
    }
    let script = format!(
        "{}; Get-ClipTrailPromptBlocks | Disable-NetFirewallRule -ErrorAction Stop",
        prompt_blocks_script(&program, "PersistentStore")
    );
    let status = Command::new(powershell_path()?)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|_| "Windows firewall repair could not run".to_string())?;
    if !status.success() {
        return Err("Windows firewall repair failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Protocol, ps_literal, rule_args};

    #[test]
    fn inbound_rules_are_limited_to_cliptrail_and_the_local_subnet() {
        let program = Path::new(r"C:\Program Files\ClipTrail\cliptrail.exe");

        for (protocol, name) in [
            (Protocol::Tcp, "ClipTrail-LAN-Sync-TCP"),
            (Protocol::Udp, "ClipTrail-LAN-Sync-UDP"),
        ] {
            let args = rule_args(protocol, program);
            let args = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();

            assert!(args.contains(&"advfirewall".into()));
            assert!(args.contains(&"firewall".into()));
            assert!(args.contains(&"add".into()));
            assert!(args.contains(&format!("name={name}")));
            assert!(args.contains(&"dir=in".into()));
            assert!(args.contains(&"action=allow".into()));
            assert!(args.contains(&format!(r#"program="{}""#, program.display())));
            assert!(args.contains(&format!("protocol={}", protocol.as_str())));
            assert!(args.contains(&"localport=1024-65535".into()));
            assert!(args.contains(&"remoteip=localsubnet".into()));
            assert!(args.contains(&"profile=any".into()));
            assert!(args.contains(&"enable=yes".into()));
        }
    }

    #[test]
    fn elevated_helper_path_is_quoted_as_a_powershell_literal() {
        assert_eq!(
            ps_literal("C:\\Users\\O'Neil\\ClipTrail.exe"),
            "'C:\\Users\\O''Neil\\ClipTrail.exe'"
        );
    }
}
