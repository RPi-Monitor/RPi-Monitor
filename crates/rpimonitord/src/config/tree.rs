use std::fmt;

/// Address of a node in a configuration [`Tree`].
pub type NodeId = usize;

/// Source location of a value or container in a configuration file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loc {
    pub file: String,
    pub line: usize,
}

impl Loc {
    pub fn new(file: impl Into<String>, line: usize) -> Self {
        Self {
            file: file.into(),
            line,
        }
    }
}

impl fmt::Display for Loc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// How a scalar should be rendered by the legacy `Data::Dumper` output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarDisplay {
    /// A string scalar, rendered quoted.
    Text,
    /// A numeric scalar, rendered without quotes.
    Number,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scalar {
    pub text: String,
    pub display: ScalarDisplay,
}

impl Scalar {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            display: ScalarDisplay::Text,
        }
    }

    pub fn number(value: impl ToString) -> Self {
        Self {
            text: value.to_string(),
            display: ScalarDisplay::Number,
        }
    }
}

/// An ordered value node. Shared references are represented by reusing the
/// same [`NodeId`] in more than one map or array slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Map(Vec<(String, NodeId)>),
    Array(Vec<Option<NodeId>>),
    Scalar(Scalar),
    Undef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    /// Provenance of the node. Scalars carry the assignment location here;
    /// containers carry the location where they were first created.
    pub origin: Option<Loc>,
}

/// Format-independent ordered configuration tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    nodes: Vec<Node>,
    root: NodeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeError {
    InvalidNode(NodeId),
    NotAMap(NodeId),
    NotAnArray(NodeId),
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeError::InvalidNode(id) => write!(f, "invalid configuration node {}", id),
            TreeError::NotAMap(id) => write!(f, "configuration node {} is not a map", id),
            TreeError::NotAnArray(id) => write!(f, "configuration node {} is not an array", id),
        }
    }
}

impl std::error::Error for TreeError {}

impl Tree {
    pub fn new() -> Self {
        let root = 0;
        Self {
            nodes: vec![Node {
                kind: NodeKind::Map(Vec::new()),
                origin: None,
            }],
            root,
        }
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn origin(&self, id: NodeId) -> Option<&Loc> {
        self.node(id).and_then(|node| node.origin.as_ref())
    }

    pub fn alloc_node(&mut self, kind: NodeKind, origin: Option<Loc>) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { kind, origin });
        id
    }

    pub fn alloc_map(&mut self, origin: Option<Loc>) -> NodeId {
        self.alloc_node(NodeKind::Map(Vec::new()), origin)
    }

    pub fn alloc_array(&mut self, origin: Option<Loc>) -> NodeId {
        self.alloc_node(NodeKind::Array(Vec::new()), origin)
    }

    pub fn alloc_scalar(
        &mut self,
        text: impl Into<String>,
        display: ScalarDisplay,
        origin: Option<Loc>,
    ) -> NodeId {
        self.alloc_node(
            NodeKind::Scalar(Scalar {
                text: text.into(),
                display,
            }),
            origin,
        )
    }

    pub fn alloc_undef(&mut self, origin: Option<Loc>) -> NodeId {
        self.alloc_node(NodeKind::Undef, origin)
    }

    pub fn is_map(&self, id: NodeId) -> bool {
        matches!(self.node(id).map(|node| &node.kind), Some(NodeKind::Map(_)))
    }

    pub fn is_array(&self, id: NodeId) -> bool {
        matches!(
            self.node(id).map(|node| &node.kind),
            Some(NodeKind::Array(_))
        )
    }

    pub fn map_entries(&self, id: NodeId) -> Option<&[(String, NodeId)]> {
        match &self.node(id)?.kind {
            NodeKind::Map(entries) => Some(entries),
            _ => None,
        }
    }

    pub fn map_get(&self, map: NodeId, key: &str) -> Option<NodeId> {
        self.map_entries(map)?
            .iter()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, value)| *value)
    }

    pub fn map_keys(&self, map: NodeId) -> Vec<String> {
        self.map_entries(map)
            .map(|entries| entries.iter().map(|(key, _)| key.clone()).collect())
            .unwrap_or_default()
    }

    /// Insert or replace `key` in `map`. Replacing an existing key keeps its
    /// original position in the ordered map.
    pub fn map_insert(
        &mut self,
        map: NodeId,
        key: impl Into<String>,
        value: NodeId,
    ) -> Result<Option<NodeId>, TreeError> {
        let key = key.into();
        match &mut self
            .nodes
            .get_mut(map)
            .ok_or(TreeError::InvalidNode(map))?
            .kind
        {
            NodeKind::Map(entries) => {
                if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| *k == key) {
                    let previous = *existing;
                    *existing = value;
                    Ok(Some(previous))
                } else {
                    entries.push((key, value));
                    Ok(None)
                }
            }
            _ => Err(TreeError::NotAMap(map)),
        }
    }

    pub fn array_items(&self, id: NodeId) -> Option<&[Option<NodeId>]> {
        match &self.node(id)?.kind {
            NodeKind::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn array_get(&self, array: NodeId, index: usize) -> Option<NodeId> {
        self.array_items(array)?.get(index).copied().flatten()
    }

    /// Set an array slot, extending the array with `None` holes when needed.
    pub fn array_set(
        &mut self,
        array: NodeId,
        index: usize,
        value: NodeId,
    ) -> Result<Option<NodeId>, TreeError> {
        match &mut self
            .nodes
            .get_mut(array)
            .ok_or(TreeError::InvalidNode(array))?
            .kind
        {
            NodeKind::Array(items) => {
                if index >= items.len() {
                    items.resize(index + 1, None);
                }
                let previous = items[index];
                items[index] = Some(value);
                Ok(previous)
            }
            _ => Err(TreeError::NotAnArray(array)),
        }
    }

    pub fn scalar(&self, id: NodeId) -> Option<&Scalar> {
        match &self.node(id)?.kind {
            NodeKind::Scalar(scalar) => Some(scalar),
            _ => None,
        }
    }

    pub fn scalar_text(&self, id: NodeId) -> Option<&str> {
        self.scalar(id).map(|scalar| scalar.text.as_str())
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_maps_preserve_order_and_replace_in_place() {
        let mut tree = Tree::new();
        let root = tree.root();
        let first = tree.alloc_scalar("one", ScalarDisplay::Text, None);
        let second = tree.alloc_scalar("two", ScalarDisplay::Text, None);
        let replacement = tree.alloc_scalar("replacement", ScalarDisplay::Text, None);

        assert_eq!(tree.map_insert(root, "first", first), Ok(None));
        assert_eq!(tree.map_insert(root, "second", second), Ok(None));
        assert_eq!(tree.map_insert(root, "first", replacement), Ok(Some(first)));

        assert_eq!(tree.map_keys(root), vec!["first", "second"]);
        assert_eq!(tree.map_get(root, "first"), Some(replacement));
        assert_eq!(tree.map_get(root, "second"), Some(second));
    }

    #[test]
    fn sparse_arrays_keep_holes_and_can_replace_slots() {
        let mut tree = Tree::new();
        let array = tree.alloc_array(None);
        let third = tree.alloc_scalar("third", ScalarDisplay::Text, None);
        let first = tree.alloc_scalar("first", ScalarDisplay::Text, None);

        assert_eq!(tree.array_set(array, 2, third), Ok(None));
        assert_eq!(tree.array_items(array).unwrap().len(), 3);
        assert_eq!(tree.array_get(array, 0), None);
        assert_eq!(tree.array_get(array, 1), None);
        assert_eq!(tree.array_get(array, 2), Some(third));

        assert_eq!(tree.array_set(array, 0, first), Ok(None));
        assert_eq!(tree.array_get(array, 0), Some(first));
        assert_eq!(
            tree.array_items(array),
            Some(&[Some(first), None, Some(third)][..])
        );
    }

    #[test]
    fn scalars_keep_text_number_style_and_provenance() {
        let mut tree = Tree::new();
        let loc = Loc::new("test.conf", 7);
        let text = tree.alloc_scalar("42", ScalarDisplay::Text, Some(loc.clone()));
        let number = tree.alloc_scalar("42", ScalarDisplay::Number, None);

        assert_eq!(tree.scalar_text(text), Some("42"));
        assert_eq!(
            tree.node(text),
            Some(&Node {
                kind: NodeKind::Scalar(Scalar {
                    text: "42".to_string(),
                    display: ScalarDisplay::Text,
                }),
                origin: Some(loc),
            })
        );
        assert_eq!(tree.scalar(number).unwrap().display, ScalarDisplay::Number);
        assert_eq!(tree.origin(number), None);
    }

    #[test]
    fn undef_and_container_nodes_are_representable() {
        let mut tree = Tree::new();
        let origin = Some(Loc::new("test.conf", 2));
        let map = tree.alloc_map(origin.clone());
        let array = tree.alloc_array(origin.clone());
        let undef = tree.alloc_undef(origin.clone());

        assert!(tree.is_map(map));
        assert!(!tree.is_array(map));
        assert_eq!(tree.map_entries(map), Some(&[][..]));
        assert!(tree.is_array(array));
        assert!(!tree.is_map(array));
        assert!(matches!(tree.node(array).unwrap().kind, NodeKind::Array(_)));
        assert_eq!(tree.node(undef).unwrap().kind, NodeKind::Undef);
        assert_eq!(tree.origin(undef), origin.as_ref());
    }

    #[test]
    fn a_node_id_can_be_shared_between_maps_and_arrays() {
        let mut tree = Tree::new();
        let map = tree.alloc_map(None);
        let array = tree.alloc_array(None);
        let shared = tree.alloc_scalar("shared", ScalarDisplay::Text, None);
        let count_before_links = tree.node_count();

        tree.map_insert(map, "direct", shared).unwrap();
        tree.map_insert(map, "also", shared).unwrap();
        tree.array_set(array, 1, shared).unwrap();

        assert_eq!(tree.map_get(map, "direct"), Some(shared));
        assert_eq!(tree.map_get(map, "also"), Some(shared));
        assert_eq!(tree.array_get(array, 1), Some(shared));
        assert_eq!(tree.node_count(), count_before_links);
    }

    #[test]
    fn invalid_node_kinds_return_typed_errors() {
        let mut tree = Tree::new();
        let scalar = tree.alloc_scalar("value", ScalarDisplay::Text, None);

        assert_eq!(
            tree.map_insert(scalar, "key", scalar),
            Err(TreeError::NotAMap(scalar))
        );
        assert_eq!(
            tree.array_set(scalar, 0, scalar),
            Err(TreeError::NotAnArray(scalar))
        );
        assert_eq!(
            tree.map_insert(tree.node_count(), "key", scalar),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
    }
}
