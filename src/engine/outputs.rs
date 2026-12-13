//! Per-node results of one evaluation, shared with the evaluator's result cache.
//!
//! Every result is held behind an `Arc`, so a cache hit hands the same tree to the
//! cache and to the returned [`Evaluation`](super::Evaluation) instead of deep-copying
//! every branch and item. Readers see plain `&Result<Tree, String>` values; the
//! mutating methods copy on write, so a caller that edits its own evaluation never
//! changes the cache or another evaluation.
use crate::model::{NodeId, Tree};
use std::collections::BTreeMap;
use std::collections::btree_map;
use std::fmt;
use std::sync::Arc;

pub type NodeResult = Result<Tree, String>;

#[derive(Clone, Default, PartialEq)]
pub struct Outputs(BTreeMap<NodeId, Arc<NodeResult>>);

impl Outputs {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn contains_key(&self, id: &NodeId) -> bool {
        self.0.contains_key(id)
    }
    pub fn get(&self, id: &NodeId) -> Option<&NodeResult> {
        self.0.get(id).map(|r| &**r)
    }
    /// The shared result itself; two evaluations holding the same `Arc` hold the
    /// same, uncopied tree.
    pub fn get_shared(&self, id: &NodeId) -> Option<&Arc<NodeResult>> {
        self.0.get(id)
    }
    /// Copy-on-write access: a result shared with the cache is copied first.
    pub fn get_mut(&mut self, id: &NodeId) -> Option<&mut NodeResult> {
        self.0.get_mut(id).map(Arc::make_mut)
    }
    pub fn insert(&mut self, id: NodeId, result: NodeResult) -> Option<NodeResult> {
        self.insert_shared(id, Arc::new(result))
            .map(Arc::unwrap_or_clone)
    }
    pub fn insert_shared(
        &mut self,
        id: NodeId,
        result: Arc<NodeResult>,
    ) -> Option<Arc<NodeResult>> {
        self.0.insert(id, result)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn remove(&mut self, id: &NodeId) -> Option<NodeResult> {
        self.0.remove(id).map(Arc::unwrap_or_clone)
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&NodeId, &NodeResult) -> bool) {
        self.0.retain(|id, r| keep(id, r));
    }
    pub fn into_values(self) -> impl DoubleEndedIterator<Item = NodeResult> + ExactSizeIterator {
        self.0.into_values().map(Arc::unwrap_or_clone)
    }
    pub fn keys(&self) -> btree_map::Keys<'_, NodeId, Arc<NodeResult>> {
        self.0.keys()
    }
    pub fn values(
        &self,
    ) -> impl DoubleEndedIterator<Item = &NodeResult> + ExactSizeIterator + Clone {
        self.0.values().map(|r| &**r)
    }
    pub fn iter(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&NodeId, &NodeResult)> + ExactSizeIterator + Clone {
        self.0.iter().map(|(id, r)| (id, &**r))
    }
    pub fn first_key_value(&self) -> Option<(&NodeId, &NodeResult)> {
        self.0.first_key_value().map(|(id, r)| (id, &**r))
    }
    pub fn last_key_value(&self) -> Option<(&NodeId, &NodeResult)> {
        self.0.last_key_value().map(|(id, r)| (id, &**r))
    }
}

impl fmt::Debug for Outputs {
    // Same text as the former `BTreeMap<NodeId, Result<Tree, String>>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl std::ops::Index<&NodeId> for Outputs {
    type Output = NodeResult;
    fn index(&self, id: &NodeId) -> &NodeResult {
        &self.0[id]
    }
}

impl<'a> IntoIterator for &'a Outputs {
    type Item = (&'a NodeId, &'a NodeResult);
    type IntoIter = std::iter::Map<
        btree_map::Iter<'a, NodeId, Arc<NodeResult>>,
        fn((&'a NodeId, &'a Arc<NodeResult>)) -> (&'a NodeId, &'a NodeResult),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|(id, r)| (id, &**r))
    }
}

impl IntoIterator for Outputs {
    type Item = (NodeId, NodeResult);
    type IntoIter = std::iter::Map<
        btree_map::IntoIter<NodeId, Arc<NodeResult>>,
        fn((NodeId, Arc<NodeResult>)) -> (NodeId, NodeResult),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.0
            .into_iter()
            .map(|(id, r)| (id, Arc::unwrap_or_clone(r)))
    }
}

impl FromIterator<(NodeId, NodeResult)> for Outputs {
    fn from_iter<I: IntoIterator<Item = (NodeId, NodeResult)>>(iter: I) -> Self {
        Self(iter.into_iter().map(|(id, r)| (id, Arc::new(r))).collect())
    }
}

impl Extend<(NodeId, NodeResult)> for Outputs {
    fn extend<I: IntoIterator<Item = (NodeId, NodeResult)>>(&mut self, iter: I) {
        self.0
            .extend(iter.into_iter().map(|(id, r)| (id, Arc::new(r))));
    }
}

impl From<BTreeMap<NodeId, NodeResult>> for Outputs {
    fn from(map: BTreeMap<NodeId, NodeResult>) -> Self {
        map.into_iter().collect()
    }
}

impl<const N: usize> From<[(NodeId, NodeResult); N]> for Outputs {
    fn from(items: [(NodeId, NodeResult); N]) -> Self {
        items.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value;

    #[test]
    fn writes_copy_instead_of_changing_a_shared_result() {
        let shared = Arc::new(Ok(Tree::single(Value::Number(1.))));
        let mut a = Outputs::new();
        a.insert_shared(7, Arc::clone(&shared));
        let mut b = a.clone();
        assert!(Arc::ptr_eq(
            a.get_shared(&7).unwrap(),
            b.get_shared(&7).unwrap()
        ));
        if let Some(Ok(tree)) = a.get_mut(&7) {
            *tree = Tree::single(Value::Number(2.));
        }
        assert_eq!(b[&7], Ok(Tree::single(Value::Number(1.))));
        assert_eq!(*shared, Ok(Tree::single(Value::Number(1.))));
        assert_eq!(a[&7], Ok(Tree::single(Value::Number(2.))));
        // Removing a shared entry returns a copy and leaves the other owner intact.
        assert_eq!(a.remove(&7), Some(Ok(Tree::single(Value::Number(2.)))));
        assert_eq!(b.remove(&7).unwrap(), *shared);
    }

    #[test]
    fn debug_text_matches_a_plain_map() {
        let plain: BTreeMap<NodeId, NodeResult> = BTreeMap::from([
            (1, Ok(Tree::single(Value::Number(-0.)))),
            (2, Err("x".into())),
        ]);
        let outputs = Outputs::from(plain.clone());
        assert_eq!(format!("{outputs:?}"), format!("{plain:?}"));
        assert_eq!(format!("{outputs:#?}"), format!("{plain:#?}"));
        assert_eq!(outputs.into_iter().collect::<BTreeMap<_, _>>(), plain);
    }
}
