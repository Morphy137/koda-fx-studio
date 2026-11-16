use std::collections::BTreeMap;

pub(crate) struct Inventory<T>(BTreeMap<String, BTreeMap<String, T>>);

impl<T> Default for Inventory<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T> Inventory<T> {
    pub(crate) fn insert(&mut self, endpoint: &str, id: &str, item: T) {
        self.0
            .entry(endpoint.to_owned())
            .or_default()
            .insert(id.to_owned(), item);
    }
    pub(crate) fn retain_endpoints(&mut self, endpoints: &[&str]) {
        self.0
            .retain(|endpoint, _| endpoints.contains(&endpoint.as_str()));
    }
    pub(crate) fn entries_mut(&mut self) -> &mut BTreeMap<String, BTreeMap<String, T>> {
        &mut self.0
    }
    #[cfg(test)]
    fn get(&self, endpoint: &str, id: &str) -> Option<&T> {
        self.0.get(endpoint)?.get(id)
    }
    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.values().map(|items| items.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::Inventory;

    #[test]
    fn merges_initial_and_notified_sessions_and_drops_removed_endpoints() {
        let mut inventory = Inventory::default();
        inventory.insert("speaker", "one", 1);
        inventory.insert("speaker", "one", 2);
        inventory.insert("speaker", "two", 3);
        inventory.insert("headphones", "three", 4);
        assert_eq!(inventory.get("speaker", "one"), Some(&2));
        assert_eq!(inventory.len(), 3);
        inventory.retain_endpoints(&["headphones"]);
        assert_eq!(inventory.len(), 1);
        assert_eq!(inventory.get("headphones", "three"), Some(&4));
    }
}
