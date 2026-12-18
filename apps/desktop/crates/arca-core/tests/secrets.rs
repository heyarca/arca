use arca_core::secrets::{MemorySecretStore, SecretStore};

#[test]
fn entries_are_scoped_to_the_requested_account() {
    let store = MemorySecretStore::default();
    assert_eq!(store.get("alpha").unwrap(), None);
    store.set("alpha", "first").unwrap();
    store.set("beta", "different").unwrap();
    store.set("alpha", "replacement").unwrap();
    assert_eq!(store.get("alpha").unwrap().as_deref(), Some("replacement"));
    assert_eq!(store.get("beta").unwrap().as_deref(), Some("different"));
    store.delete("alpha").unwrap();
    store.delete("alpha").unwrap();
    assert_eq!(store.get("alpha").unwrap(), None);
    assert_eq!(store.get("beta").unwrap().as_deref(), Some("different"));
}
