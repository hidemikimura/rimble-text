use std::collections::HashMap;

use ed_update::{public_key_of, sign_manifest};

use super::*;

const SECRET: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";

fn config(current: &str) -> UpdateConfig {
    let info: HashMap<&str, String> = [
        (FEED_KEY, "https://example.com/latest.json".to_owned()),
        (PUBLIC_KEY_KEY, public_key_of(SECRET).unwrap()),
        (VERSION_KEY, current.to_owned()),
    ]
    .into();
    config_from(|key| info.get(key).cloned(), Path::new("/Applications/Rimble Text.app")).unwrap()
}

fn manifest_json(version: &str) -> String {
    let v = Version::parse(version).unwrap();
    sign_manifest(SECRET, v, "https://example.com/a.zip".into(), [1; 32], String::new()).unwrap().to_json()
}

#[test]
fn builds_without_a_bundle_or_keys_cannot_update() {
    let none = |_: &str| None;
    assert!(config_from(none, Path::new("/x/target/release/rimble-text")).unwrap_err().contains("開発用"));
    assert!(config_from(none, Path::new("/Applications/Rimble Text.app")).is_err());
    let no_key = |key: &str| (key == FEED_KEY).then(|| "https://e.com/l.json".to_owned());
    assert!(config_from(no_key, Path::new("/A.app")).unwrap_err().contains("鍵"));
}

#[test]
fn newer_signed_versions_are_offered() {
    let available = evaluate(manifest_json("1.3.0").as_bytes(), &config("1.2.9")).unwrap();
    assert!(matches!(available, CheckResult::Available(m) if m.version.to_string() == "1.3.0"));
    assert_eq!(evaluate(manifest_json("1.2.9").as_bytes(), &config("1.2.9")).unwrap(), CheckResult::UpToDate);
    assert_eq!(evaluate(manifest_json("1.0").as_bytes(), &config("1.2.9")).unwrap(), CheckResult::UpToDate);
}

#[test]
fn forged_manifests_are_rejected() {
    let forged = manifest_json("1.3.0").replace("\"1.3.0\"", "\"9.0.0\"");
    assert_eq!(evaluate(forged.as_bytes(), &config("1.0")), Err(UpdateError::Signature));
}

#[test]
fn the_install_script_quotes_paths_and_restores_on_failure() {
    let script = install_script(Path::new("/Apps/It's.app"), Path::new("/tmp/n/R.app"), 42);
    assert!(script.contains("kill -0 42"));
    assert!(script.contains(r"'/Apps/It'\''s.app'"));
    assert!(script.contains("mv \"$backup\""));
    assert!(script.ends_with("open '/Apps/It'\\''s.app'\n"));
}

#[test]
fn unpack_checks_the_digest_and_finds_the_app() {
    let work = std::env::temp_dir().join(format!("rimble-unpack-test-{}", std::process::id()));
    let source = work.join("src");
    std::fs::create_dir_all(source.join("R.app/Contents/MacOS")).unwrap();
    let zip = work.join("a.zip");
    let mut ditto = Command::new("/usr/bin/ditto");
    ditto.args(["-c", "-k", "--keepParent"]).arg(source.join("R.app")).arg(&zip);
    assert!(ditto.status().unwrap().success());
    let digest = ed_update::sha256_file(&zip).unwrap();
    let v = Version::parse("2.0").unwrap();
    let manifest = sign_manifest(SECRET, v, "https://e.com/a.zip".into(), digest, String::new()).unwrap();
    assert_eq!(unpack(&zip, &manifest, &work).unwrap(), work.join("unpacked/R.app"));
    let wrong = Manifest { sha256: [0; 32], ..manifest };
    assert!(unpack(&zip, &wrong, &work).is_err());
    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn the_install_script_swaps_the_app_after_the_process_exits() {
    let work = std::env::temp_dir().join(format!("rimble-install-test-{}", std::process::id()));
    let old = work.join("Apps/Rimble Text.app");
    let new = work.join("new/Rimble Text.app");
    for (app, label) in [(&old, "old"), (&new, "new")] {
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(app.join("Contents/v"), label).unwrap();
    }
    let mut waiting = Command::new("/bin/sleep").arg("0.3").spawn().unwrap();
    let pid = waiting.id();
    // 終わった子を回収しないとゾンビとして残り、kill -0 が成功し続ける（実際のアプリは親が launchd）。
    let reaper = std::thread::spawn(move || waiting.wait().unwrap());
    // 起動し直す行は外して動かす。
    let script = install_script(&old, &new, pid);
    let script = script.lines().filter(|line| !line.starts_with("open ")).collect::<Vec<_>>().join("\n");
    let status = Command::new("/bin/sh").arg("-c").arg(&script).status().unwrap();
    assert!(status.success());
    assert!(reaper.is_finished(), "the script must wait for the process");
    assert_eq!(std::fs::read_to_string(old.join("Contents/v")).unwrap(), "new");
    assert!(!new.exists());
    assert!(!work.join("Apps/Rimble Text.app.rimble-old").exists());
    std::fs::remove_dir_all(&work).unwrap();
}
