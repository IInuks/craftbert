use cb_auth::{Account, AccountStore, ACCOUNTS_FILE};

#[test]
fn empty_when_missing_and_nothing_created() {
    let dir = tempfile::tempdir().unwrap();
    let store = AccountStore::load(dir.path()).unwrap();
    assert!(store.accounts().is_empty());
    assert!(store.active().is_none());
    assert!(!dir.path().join(ACCOUNTS_FILE).exists());
}

#[test]
fn roundtrip_mode_and_active() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("data");
    let mut store = AccountStore::load(&sub).unwrap();
    let a = Account::offline("Alpha").unwrap();
    let b = Account::offline("Beta").unwrap();
    store.upsert(a.clone());
    store.upsert(b.clone());
    assert_eq!(store.active_id(), Some(a.id)); // first one becomes active
    store.set_active(b.id).unwrap();
    store.save().unwrap();

    let file = sub.join(ACCOUNTS_FILE);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    // No temp files left behind.
    let names: Vec<_> = std::fs::read_dir(&sub).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from(ACCOUNTS_FILE)]);

    let mut re = AccountStore::load(&sub).unwrap();
    assert_eq!(re.accounts(), &[a.clone(), b.clone()]);
    assert_eq!(re.active().unwrap().name, "Beta");

    // Update in place.
    let mut b2 = b.clone();
    b2.skin_url = Some("x".into());
    re.upsert(b2);
    assert_eq!(re.accounts().len(), 2);

    // Remove active → first remaining becomes active.
    re.remove(b.id).unwrap();
    assert_eq!(re.active_id(), Some(a.id));
    assert!(re.remove(b.id).is_err());
    assert!(re.set_active(b.id).is_err());
    re.save().unwrap();
    assert_eq!(AccountStore::load(&sub).unwrap().accounts().len(), 1);
}

#[test]
fn save_fixes_existing_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(ACCOUNTS_FILE);
    std::fs::write(&file, r#"{"active":null,"accounts":[]}"#).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut s = AccountStore::load(dir.path()).unwrap();
        s.upsert(Account::offline("Gamma").unwrap());
        s.save().unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
