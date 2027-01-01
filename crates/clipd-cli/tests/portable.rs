//! Exercise the actual CLI across separate processes with an isolated key store.
use std::process::Command;

#[test]
fn preview_is_read_only_and_restored_profile_reopens_offline() {
    let root = std::env::temp_dir().join(format!(
        "cliptrail-cli-{}-{}",
        std::process::id(),
        clipd_core::now_millis()
    ));
    std::fs::create_dir(&root).unwrap();
    let run = |dir: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_clipd"))
            .current_dir(&root)
            .env("CLIPTRAIL_KEYSTORE", "file")
            .env("CLIPTRAIL_BACKUP_PASSPHRASE", "synthetic archive test only")
            .arg("--data-dir")
            .arg(root.join(dir))
            .args(args)
            .output()
            .unwrap()
    };
    let ok = |dir: &str, args: &[&str]| {
        let output = run(dir, args);
        assert!(output.status.success(), "failed command {}", args[0]);
        output.stdout
    };
    ok("source", &["ingest-text", "synthetic archive sample"]);
    ok("source", &["backup", "sample.ctbackup"]);
    ok("unused", &["restore", "sample.ctbackup"]);
    assert!(!root.join("unused").exists());
    let restore = ["restore", "sample.ctbackup", "--into", "restored"];
    ok("unused", &restore);
    assert!(!run("unused", &restore).status.success());
    let settings: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("restored/settings.json")).unwrap())
            .unwrap();
    assert_eq!(settings["sync_enabled"], false);
    assert_eq!(settings["device_only"], true);
    let list = ok("restored", &["list", "--json"]);
    assert!(
        String::from_utf8(list)
            .unwrap()
            .contains("synthetic archive sample")
    );
    std::fs::remove_dir_all(root).unwrap();
}
