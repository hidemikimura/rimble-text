use std::cmp::Ordering;

use ed_update::*;

const SECRET: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";

fn manifest() -> Manifest {
    let version = Version::parse("1.2.0").unwrap();
    sign_manifest(SECRET, version, "https://example.com/a.zip".into(), [7; 32], "メモ".into()).unwrap()
}

#[test]
fn versions_compare_numerically() {
    let v = |s| Version::parse(s).unwrap();
    assert_eq!(v("1.10.0").compare(&v("1.9.9")), Ordering::Greater);
    assert_eq!(v("v1.2").compare(&v("1.2.0")), Ordering::Equal);
    assert_eq!(v("0.0.1").compare(&v("0.1")), Ordering::Less);
    assert!(Version::parse("1.x").is_none());
    assert!(Version::parse("").is_none());
    assert_eq!(v("1.2.3").to_string(), "1.2.3");
}

#[test]
fn a_signed_manifest_round_trips_and_verifies() {
    let m = manifest();
    let public = public_key_of(SECRET).unwrap();
    assert_eq!(public, "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let parsed = Manifest::parse(m.to_json().as_bytes()).unwrap();
    assert_eq!(parsed, m);
    assert_eq!(parsed.verify(&public), Ok(()));
}

#[test]
fn tampering_with_the_version_digest_or_notes_breaks_the_signature() {
    let public = public_key_of(SECRET).unwrap();
    let newer = Manifest { version: Version::parse("9.0").unwrap(), ..manifest() };
    assert_eq!(newer.verify(&public), Err(UpdateError::Signature));
    let other = Manifest { sha256: [8; 32], ..manifest() };
    assert_eq!(other.verify(&public), Err(UpdateError::Signature));
    let notes = Manifest { notes: "偽の案内".into(), ..manifest() };
    assert_eq!(notes.verify(&public), Err(UpdateError::Signature));
    let wrong_key = public_key_of(&"11".repeat(32)).unwrap();
    assert_eq!(manifest().verify(&wrong_key), Err(UpdateError::Signature));
}

#[test]
fn bad_manifests_are_rejected() {
    assert!(Manifest::parse(b"{}").is_err());
    let http = manifest().to_json().replace("https://", "http://");
    assert!(matches!(Manifest::parse(http.as_bytes()), Err(UpdateError::Manifest(_))));
    let short = manifest().to_json().replace(&to_hex(&[7; 32]), "abcd");
    assert!(matches!(Manifest::parse(short.as_bytes()), Err(UpdateError::Key(_))));
}

#[test]
fn archives_are_checked_by_digest() {
    let dir = std::env::temp_dir().join(format!("ed-update-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.zip");
    std::fs::write(&path, b"abc").unwrap();
    let digest = sha256_file(&path).unwrap();
    assert_eq!(to_hex(&digest), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let m = Manifest { sha256: digest, ..manifest() };
    assert_eq!(m.check_archive(&path), Ok(()));
    std::fs::write(&path, b"abd").unwrap();
    assert_eq!(m.check_archive(&path), Err(UpdateError::Digest));
    std::fs::remove_dir_all(&dir).unwrap();
}
