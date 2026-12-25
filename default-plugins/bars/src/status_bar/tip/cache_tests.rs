use super::*;

#[test]
fn a_missing_cache_is_created_and_the_first_counter_survives_reopening() {
    let _host = crate::test_host::bind();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tips.json");

    let mut cache = LocalCache::new(path.clone()).expect("a missing cache should be created");
    assert!(path.is_file());
    assert!(cache.is_empty());
    let version = cache.get_version().clone();
    assert_eq!(version, get_zellij_version());
    cache.caching("first-tip").unwrap();

    let reopened = LocalCache::new(path).unwrap();
    assert_eq!(reopened.get_cached_data().get("first-tip"), Some(&1));
    assert_eq!(reopened.get_version(), &version);
}

#[test]
fn opening_a_cache_preserves_bytes_counters_and_version_until_an_explicit_update() {
    let _host = crate::test_host::bind();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tips.json");
    let original = br#"{"zellij_version":"previous-version","cached_data":{"first":2,"second":5}}"#;
    std::fs::write(&path, original).unwrap();

    let mut cache = LocalCache::new(path.clone()).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(cache.get_version(), "previous-version");
    assert_eq!(cache.get_cached_data().get("first"), Some(&2));
    assert_eq!(cache.get_cached_data().get("second"), Some(&5));

    cache.caching("first").unwrap();
    let mut reopened = LocalCache::new(path.clone()).unwrap();
    assert_eq!(reopened.get_version(), "previous-version");
    assert_eq!(reopened.get_cached_data().get("first"), Some(&3));
    assert_eq!(reopened.get_cached_data().get("second"), Some(&5));
    reopened.clear().unwrap();

    let cleared = LocalCache::new(path).unwrap();
    assert!(cleared.is_empty());
    assert_eq!(cleared.get_version(), "previous-version");
}

#[test]
fn invalid_cache_data_is_reported_without_destroying_the_file() {
    let _host = crate::test_host::bind();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tips.json");
    let invalid = b"{invalid cache";
    std::fs::write(&path, invalid).unwrap();

    assert!(matches!(
        LocalCache::new(path.clone()),
        Err(LocalCacheError::Serde(_))
    ));
    assert_eq!(std::fs::read(path).unwrap(), invalid);
}
