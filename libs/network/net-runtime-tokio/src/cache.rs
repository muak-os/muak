//! Interface name to kernel index cache shared by the control ports.

use alloc::collections::BTreeMap;

use net_sys_linux::error::Result as NetSysResult;
use netmodel::{LinkEvent, Name};
use tokio::sync::Mutex;

/// Cached mapping from interface name to the kernel index that was last resolved for it.
pub(crate) struct Index {
    entries: Mutex<BTreeMap<Name, u32>>,
}

impl Index {
    pub(crate) const fn new() -> Self {
        Self {
            entries: Mutex::const_new(BTreeMap::new()),
        }
    }

    /// Resolves `name` through the cache, asking the kernel only when no index is cached.
    pub(crate) async fn resolve(&self, name: &Name) -> NetSysResult<u32> {
        let cached = self.entries.lock().await.get(name).copied();
        if let Some(index) = cached {
            return Ok(index);
        }

        let index = net_sys_linux::index::resolve(name)?;
        self.entries.lock().await.insert(*name, index);

        Ok(index)
    }

    /// Drops the cached index of `name`.
    pub(crate) async fn forget(&self, name: &Name) {
        self.entries.lock().await.remove(name);
    }

    /// Drops the cached index of a link the event reports as added or removed.
    ///
    /// Entries are dropped both by the reported name and by the reported identifier, so a renamed link does not keep
    /// its index cached under the old name.
    pub(crate) async fn forget_event(&self, event: &LinkEvent) {
        match *event {
            LinkEvent::Added { name, id, .. } | LinkEvent::Deleted { name, id } => {
                let mut entries = self.entries.lock().await;
                entries.remove(&name);
                entries.retain(|_cached_name, index| *index != id.get());
            }
            LinkEvent::Up { .. } | LinkEvent::Down { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use mac::Mac;
    use net_sys_linux::error::NetSysError;
    use netmodel::LinkId;

    use super::*;

    const STALE: u32 = u32::MAX - 1;

    fn loopback() -> Name {
        Name::new("lo").expect("loopback name is valid")
    }

    fn missing() -> Name {
        Name::new("nomissing0").expect("missing name is valid")
    }

    async fn cache_with(name: &Name, index: u32) -> Index {
        let cache = Index::new();
        cache.entries.lock().await.insert(*name, index);

        cache
    }

    #[tokio::test]
    async fn resolve_reuses_the_cached_index() {
        // ARRANGE
        let name = loopback();
        let cache = cache_with(&name, STALE).await;

        // ACT
        let resolved = cache.resolve(&name).await.expect("cached index resolves");

        // ASSERT
        assert_eq!(resolved, STALE);
    }

    #[tokio::test]
    async fn forget_drops_the_cached_index() {
        // ARRANGE
        let name = loopback();
        let cache = cache_with(&name, STALE).await;

        // ACT
        cache.forget(&name).await;
        let resolved = cache.resolve(&name).await.expect("loopback resolves");

        // ASSERT
        assert_ne!(resolved, STALE);
    }

    #[tokio::test]
    async fn resolve_reports_a_missing_link_without_caching_it() {
        // ARRANGE
        let name = missing();
        let cache = Index::new();

        // ACT
        let first = cache.resolve(&name).await;
        let second = cache.resolve(&name).await;

        // ASSERT
        assert!(matches!(first, Err(NetSysError::NotFound(_))));
        assert!(matches!(second, Err(NetSysError::NotFound(_))));
    }

    #[tokio::test]
    async fn added_and_deleted_events_drop_the_cached_index() {
        // ARRANGE
        let name = loopback();
        let cache = cache_with(&name, STALE).await;
        let added = LinkEvent::Added {
            name,
            id: LinkId::new(1),
            mac: Mac::default(),
        };
        let deleted = LinkEvent::Deleted {
            name,
            id: LinkId::new(1),
        };

        // ACT
        cache.forget_event(&added).await;
        let after_added = cache.resolve(&name).await.expect("loopback resolves");
        cache.entries.lock().await.insert(name, STALE);
        cache.forget_event(&deleted).await;
        let after_deleted = cache.resolve(&name).await.expect("loopback resolves");

        // ASSERT
        assert_ne!(after_added, STALE);
        assert_ne!(after_deleted, STALE);
    }

    #[tokio::test]
    async fn added_event_drops_entries_cached_under_the_same_id() {
        // ARRANGE
        let old = Name::new("oldname0").expect("old name is valid");
        let new = Name::new("newname0").expect("new name is valid");
        let cache = cache_with(&old, 7).await;
        let event = LinkEvent::Added {
            name: new,
            id: LinkId::new(7),
            mac: Mac::default(),
        };

        // ACT
        cache.forget_event(&event).await;
        let retained = cache.entries.lock().await.contains_key(&old);

        // ASSERT
        assert!(!retained);
    }

    #[tokio::test]
    async fn carrier_events_keep_the_cached_index() {
        // ARRANGE
        let name = loopback();
        let cache = cache_with(&name, STALE).await;
        let event = LinkEvent::Up {
            name,
            id: LinkId::new(1),
        };

        // ACT
        cache.forget_event(&event).await;
        let resolved = cache.resolve(&name).await.expect("cached index resolves");

        // ASSERT
        assert_eq!(resolved, STALE);
    }
}
