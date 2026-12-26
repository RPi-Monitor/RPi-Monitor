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

/// Structural shape of a configuration node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeShape {
    Map,
    Array,
    Scalar,
    Undef,
}

impl NodeShape {
    pub fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Array => "array",
            Self::Scalar => "scalar",
            Self::Undef => "undef",
        }
    }
}

/// Container kind requested while building or resolving a configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerKind {
    Map,
    Array,
}

impl ContainerKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Array => "array",
        }
    }

    pub fn shape(self) -> NodeShape {
        match self {
            Self::Map => NodeShape::Map,
            Self::Array => NodeShape::Array,
        }
    }
}

/// Read-only view of a scalar stored in a [`Tree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScalarView<'a> {
    pub text: &'a str,
    pub display: ScalarDisplay,
}

/// Read-only view of a node stored in a [`Tree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeView<'a> {
    Map(&'a [(String, NodeId)]),
    Array(&'a [Option<NodeId>]),
    Scalar(ScalarView<'a>),
    Undef,
}

/// Address of a child slot in a map or array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildSlot {
    MapKey { map: NodeId, key: String },
    ArrayIndex { array: NodeId, index: usize },
}

impl ChildSlot {
    pub fn map_key(map: NodeId, key: impl Into<String>) -> Self {
        Self::MapKey {
            map,
            key: key.into(),
        }
    }

    pub fn array_index(array: NodeId, index: usize) -> Self {
        Self::ArrayIndex { array, index }
    }
}

impl fmt::Display for ChildSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MapKey { key, .. } => write!(f, "key '{}'", key),
            Self::ArrayIndex { index, .. } => write!(f, "array index {}", index + 1),
        }
    }
}

impl ChildSlot {
    fn parent(&self) -> NodeId {
        match self {
            Self::MapKey { map, .. } => *map,
            Self::ArrayIndex { array, .. } => *array,
        }
    }

    fn parent_kind(&self) -> ContainerKind {
        match self {
            Self::MapKey { .. } => ContainerKind::Map,
            Self::ArrayIndex { .. } => ContainerKind::Array,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scalar {
    text: String,
    display: ScalarDisplay,
}

/// An ordered value node. Shared references are represented by reusing the
/// same [`NodeId`] in more than one map or array slot.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NodeKind {
    Map(Vec<(String, NodeId)>),
    Array(Vec<Option<NodeId>>),
    Scalar(Scalar),
    Undef,
}

impl NodeKind {
    fn shape(&self) -> NodeShape {
        match self {
            Self::Map(_) => NodeShape::Map,
            Self::Array(_) => NodeShape::Array,
            Self::Scalar(_) => NodeShape::Scalar,
            Self::Undef => NodeShape::Undef,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Node {
    kind: NodeKind,
    /// Provenance of the node. Scalars carry the assignment location here;
    /// containers carry the location where they were first created.
    origin: Option<Loc>,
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
    /// A slot parent exists but is not the container kind required by the slot.
    SlotParent {
        slot: ChildSlot,
        expected: ContainerKind,
        found: NodeShape,
    },
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeError::InvalidNode(id) => write!(f, "invalid configuration node {}", id),
            TreeError::NotAMap(id) => write!(f, "configuration node {} is not a map", id),
            TreeError::NotAnArray(id) => write!(f, "configuration node {} is not an array", id),
            TreeError::SlotParent {
                slot,
                expected,
                found,
            } => write!(
                f,
                "configuration slot {} requires a {} parent but found {}",
                slot,
                expected.name(),
                found.name()
            ),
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

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn origin(&self, id: NodeId) -> Option<&Loc> {
        self.node(id).and_then(|node| node.origin.as_ref())
    }

    pub fn shape(&self, id: NodeId) -> Option<NodeShape> {
        self.node(id).map(|node| node.kind.shape())
    }

    pub fn view(&self, id: NodeId) -> Option<NodeView<'_>> {
        self.node(id).map(|node| match &node.kind {
            NodeKind::Map(entries) => NodeView::Map(entries),
            NodeKind::Array(items) => NodeView::Array(items),
            NodeKind::Scalar(scalar) => NodeView::Scalar(ScalarView {
                text: &scalar.text,
                display: scalar.display,
            }),
            NodeKind::Undef => NodeView::Undef,
        })
    }

    fn alloc_node(&mut self, kind: NodeKind, origin: Option<Loc>) -> NodeId {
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

    pub fn alloc_container(&mut self, kind: ContainerKind, origin: Option<Loc>) -> NodeId {
        match kind {
            ContainerKind::Map => self.alloc_map(origin),
            ContainerKind::Array => self.alloc_array(origin),
        }
    }

    pub fn is_map(&self, id: NodeId) -> bool {
        self.shape(id) == Some(NodeShape::Map)
    }

    pub fn is_array(&self, id: NodeId) -> bool {
        self.shape(id) == Some(NodeShape::Array)
    }

    pub fn map_entries(&self, id: NodeId) -> Option<&[(String, NodeId)]> {
        match self.view(id)? {
            NodeView::Map(entries) => Some(entries),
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
        match self.view(id)? {
            NodeView::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn array_len(&self, id: NodeId) -> Option<usize> {
        self.array_items(id).map(<[Option<NodeId>]>::len)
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

    /// Append a value after the last existing slot, preserving holes.
    pub fn array_push(&mut self, array: NodeId, value: NodeId) -> Result<usize, TreeError> {
        let index = match self.node(array) {
            None => return Err(TreeError::InvalidNode(array)),
            Some(node) => match &node.kind {
                NodeKind::Array(items) => items.len(),
                _ => return Err(TreeError::NotAnArray(array)),
            },
        };
        self.array_set(array, index, value)?;
        Ok(index)
    }

    pub fn scalar(&self, id: NodeId) -> Option<ScalarView<'_>> {
        match self.view(id)? {
            NodeView::Scalar(scalar) => Some(scalar),
            _ => None,
        }
    }

    pub fn scalar_text(&self, id: NodeId) -> Option<&str> {
        self.scalar(id).map(|scalar| scalar.text)
    }

    pub fn scalar_display(&self, id: NodeId) -> Option<ScalarDisplay> {
        self.scalar(id).map(|scalar| scalar.display)
    }

    pub fn slot_get(&self, slot: &ChildSlot) -> Option<NodeId> {
        match slot {
            ChildSlot::MapKey { map, key } => self.map_get(*map, key),
            ChildSlot::ArrayIndex { array, index } => self.array_get(*array, *index),
        }
    }

    /// Write `value` into `slot` after validating its parent kind.
    ///
    /// A missing parent returns [`TreeError::InvalidNode`]; an existing parent
    /// of the wrong container kind returns [`TreeError::SlotParent`].
    pub fn slot_set(
        &mut self,
        slot: &ChildSlot,
        value: NodeId,
    ) -> Result<Option<NodeId>, TreeError> {
        self.validate_slot_parent(slot)?;
        match slot {
            ChildSlot::MapKey { map, key } => self.map_insert(*map, key.as_str(), value),
            ChildSlot::ArrayIndex { array, index } => self.array_set(*array, *index, value),
        }
    }

    /// Allocate a scalar and write it into `slot` once its parent is validated.
    ///
    /// The scalar is not allocated when the parent is missing or has the wrong
    /// container kind, preserving the tree unchanged on [`TreeError`].
    pub fn slot_set_scalar(
        &mut self,
        slot: &ChildSlot,
        text: impl Into<String>,
        display: ScalarDisplay,
        origin: Option<Loc>,
    ) -> Result<Option<NodeId>, TreeError> {
        self.validate_slot_parent(slot)?;
        let scalar = self.alloc_scalar(text, display, origin);
        self.slot_set(slot, scalar)
    }

    /// Validate that the parent of `slot` exists and has the kind required by the slot.
    pub fn validate_slot_parent(&self, slot: &ChildSlot) -> Result<(), TreeError> {
        let parent = slot.parent();
        let expected = slot.parent_kind();
        match self.node(parent) {
            None => Err(TreeError::InvalidNode(parent)),
            Some(node) if node.kind.shape() != expected.shape() => Err(TreeError::SlotParent {
                slot: slot.clone(),
                expected,
                found: node.kind.shape(),
            }),
            Some(_) => Ok(()),
        }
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
        assert_eq!(tree.array_len(array), Some(3));
        assert_eq!(tree.array_get(array, 0), None);
        assert_eq!(tree.array_get(array, 1), None);
        assert_eq!(tree.array_get(array, 2), Some(third));

        assert_eq!(tree.array_set(array, 0, first), Ok(None));
        assert_eq!(tree.array_get(array, 0), Some(first));
        assert_eq!(
            tree.array_items(array),
            Some(&[Some(first), None, Some(third)][..])
        );

        let fourth = tree.alloc_scalar("fourth", ScalarDisplay::Text, None);
        assert_eq!(tree.array_push(array, fourth), Ok(3));
        assert_eq!(tree.array_get(array, 3), Some(fourth));
    }

    #[test]
    fn scalars_keep_text_number_style_and_provenance() {
        let mut tree = Tree::new();
        let loc = Loc::new("test.conf", 7);
        let text = tree.alloc_scalar("42", ScalarDisplay::Text, Some(loc.clone()));
        let number = tree.alloc_scalar("42", ScalarDisplay::Number, None);

        assert_eq!(tree.scalar_text(text), Some("42"));
        assert_eq!(tree.scalar_display(text), Some(ScalarDisplay::Text));
        assert_eq!(
            tree.view(text),
            Some(NodeView::Scalar(ScalarView {
                text: "42",
                display: ScalarDisplay::Text,
            }))
        );
        assert_eq!(tree.scalar(number).unwrap().display, ScalarDisplay::Number);
        assert_eq!(tree.origin(text), Some(&loc));
        assert_eq!(tree.origin(number), None);
    }

    #[test]
    fn undef_and_container_nodes_expose_read_only_views() {
        let mut tree = Tree::new();
        let origin = Some(Loc::new("test.conf", 2));
        let map = tree.alloc_map(origin.clone());
        let array = tree.alloc_array(origin.clone());
        let undef = tree.alloc_undef(origin.clone());
        let allocated_map = tree.alloc_container(ContainerKind::Map, origin.clone());
        let allocated_array = tree.alloc_container(ContainerKind::Array, None);

        assert!(tree.is_map(map));
        assert!(tree.is_map(allocated_map));
        assert!(tree.is_array(allocated_array));
        assert!(!tree.is_array(map));
        assert_eq!(tree.map_entries(map), Some(&[][..]));
        assert_eq!(tree.view(map), Some(NodeView::Map(&[])));
        assert!(tree.is_array(array));
        assert!(!tree.is_map(array));
        assert_eq!(tree.view(array), Some(NodeView::Array(&[])));
        assert_eq!(tree.shape(array), Some(NodeShape::Array));
        assert_eq!(tree.view(undef), Some(NodeView::Undef));
        assert_eq!(tree.shape(undef), Some(NodeShape::Undef));
        assert_eq!(NodeShape::Undef.name(), "undef");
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
            tree.array_push(scalar, scalar),
            Err(TreeError::NotAnArray(scalar))
        );
        assert_eq!(
            tree.map_insert(tree.node_count(), "key", scalar),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
        assert_eq!(
            tree.array_push(tree.node_count(), scalar),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
    }

    #[test]
    fn child_slots_read_and_write_map_entries_and_array_indices() {
        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let first = tree.alloc_scalar("first", ScalarDisplay::Text, None);
        let replacement = tree.alloc_scalar("replacement", ScalarDisplay::Text, None);
        let map_slot = ChildSlot::map_key(root, "field");
        let array_slot = ChildSlot::array_index(array, 1);

        assert_eq!(map_slot.to_string(), "key 'field'");
        assert_eq!(array_slot.to_string(), "array index 2");
        assert_eq!(map_slot.parent(), root);
        assert_eq!(map_slot.parent_kind(), ContainerKind::Map);
        assert_eq!(array_slot.parent(), array);
        assert_eq!(array_slot.parent_kind(), ContainerKind::Array);
        assert_eq!(tree.slot_get(&map_slot), None);
        assert_eq!(tree.slot_set(&map_slot, first), Ok(None));
        assert_eq!(tree.slot_get(&map_slot), Some(first));
        assert_eq!(tree.slot_set(&map_slot, replacement), Ok(Some(first)));
        assert_eq!(tree.slot_set(&array_slot, replacement), Ok(None));
        assert_eq!(tree.slot_get(&array_slot), Some(replacement));
    }

    #[test]
    fn slot_writes_report_parent_shape_before_allocating() {
        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let loc = Some(Loc::new("test.conf", 9));
        let wrong_key_slot = ChildSlot::map_key(array, "field");
        let before = tree.node_count();
        let wrong_scalar =
            tree.slot_set_scalar(&wrong_key_slot, "value", ScalarDisplay::Text, loc.clone());
        assert_eq!(
            wrong_scalar,
            Err(TreeError::SlotParent {
                slot: wrong_key_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeShape::Array,
            })
        );
        assert_eq!(tree.node_count(), before);

        let scalar = tree.alloc_scalar("value", ScalarDisplay::Text, None);
        assert_eq!(
            tree.slot_set(&wrong_key_slot, scalar),
            Err(TreeError::SlotParent {
                slot: wrong_key_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeShape::Array,
            })
        );

        let wrong_index_slot = ChildSlot::array_index(root, 0);
        assert_eq!(
            tree.slot_set_scalar(&wrong_index_slot, "value", ScalarDisplay::Text, None),
            Err(TreeError::SlotParent {
                slot: wrong_index_slot.clone(),
                expected: ContainerKind::Array,
                found: NodeShape::Map,
            })
        );
        assert_eq!(tree.node_count(), before + 1);

        let map = tree.alloc_map(None);
        let ok_slot = ChildSlot::map_key(map, "field");
        assert_eq!(
            tree.slot_set_scalar(&ok_slot, "first", ScalarDisplay::Number, loc.clone()),
            Ok(None)
        );
        let stored = tree.slot_get(&ok_slot).expect("scalar stored in slot");
        assert_eq!(tree.scalar_text(stored), Some("first"));
        assert_eq!(tree.scalar_display(stored), Some(ScalarDisplay::Number));
        assert_eq!(tree.origin(stored), loc.as_ref());
        assert_eq!(
            tree.slot_set_scalar(&ok_slot, "second", ScalarDisplay::Text, None),
            Ok(Some(stored))
        );
        let replaced = tree.slot_get(&ok_slot).expect("replacement scalar stored");
        assert_eq!(tree.scalar_text(replaced), Some("second"));
        assert_eq!(tree.scalar_display(replaced), Some(ScalarDisplay::Text));
    }

    #[test]
    fn slot_parent_errors_display_expected_and_found_shapes() {
        let error = TreeError::SlotParent {
            slot: ChildSlot::map_key(0, "field"),
            expected: ContainerKind::Map,
            found: NodeShape::Array,
        };
        assert_eq!(
            error.to_string(),
            "configuration slot key 'field' requires a map parent but found array"
        );
    }
}
