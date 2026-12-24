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

/// Legacy truthiness: only `undef`, `""` and `"0"` are falsy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Truthiness {
    Falsy,
    Truthy,
}

/// Node classification used by legacy shape rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeClass {
    Map,
    Array,
    Undef,
    FalsyScalar,
    TruthyScalar,
}

impl NodeClass {
    pub fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Array => "array",
            Self::Undef => "undef",
            Self::FalsyScalar => "falsy scalar",
            Self::TruthyScalar => "scalar",
        }
    }

    pub fn accepts(self, kind: ContainerKind) -> bool {
        matches!(
            (self, kind.shape()),
            (Self::Map, NodeShape::Map) | (Self::Array, NodeShape::Array)
        )
    }

    pub fn is_replaceable(self) -> bool {
        matches!(self, Self::Undef | Self::FalsyScalar)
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

    fn matches(self, shape: NodeShape) -> bool {
        self.shape() == shape
    }

    fn alloc(self, tree: &mut Tree, origin: Option<Loc>) -> NodeId {
        match self {
            Self::Map => tree.alloc_map(origin),
            Self::Array => tree.alloc_array(origin),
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

/// Result of preparing a slot as a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerPreparation {
    Ready(NodeId),
    Conflict(NodeClass),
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

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn origin(&self, id: NodeId) -> Option<&Loc> {
        self.node(id).and_then(|node| node.origin.as_ref())
    }

    pub fn shape(&self, id: NodeId) -> Option<NodeShape> {
        self.node(id).map(|node| match &node.kind {
            NodeKind::Map(_) => NodeShape::Map,
            NodeKind::Array(_) => NodeShape::Array,
            NodeKind::Scalar(_) => NodeShape::Scalar,
            NodeKind::Undef => NodeShape::Undef,
        })
    }

    pub fn shape_name(&self, id: NodeId) -> &'static str {
        self.shape(id).map_or("missing node", NodeShape::name)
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

    pub fn node_class(&self, id: NodeId) -> Option<NodeClass> {
        Some(match self.shape(id)? {
            NodeShape::Map => NodeClass::Map,
            NodeShape::Array => NodeClass::Array,
            NodeShape::Undef => NodeClass::Undef,
            NodeShape::Scalar => match self.legacy_truthiness(id)? {
                Truthiness::Falsy => NodeClass::FalsyScalar,
                Truthiness::Truthy => NodeClass::TruthyScalar,
            },
        })
    }

    pub fn legacy_truthiness(&self, id: NodeId) -> Option<Truthiness> {
        Some(match &self.node(id)?.kind {
            NodeKind::Map(_) | NodeKind::Array(_) => Truthiness::Truthy,
            NodeKind::Undef => Truthiness::Falsy,
            NodeKind::Scalar(scalar) if is_legacy_falsy_text(&scalar.text) => Truthiness::Falsy,
            NodeKind::Scalar(_) => Truthiness::Truthy,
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

    pub fn slot_set(
        &mut self,
        slot: &ChildSlot,
        value: NodeId,
    ) -> Result<Option<NodeId>, TreeError> {
        match slot {
            ChildSlot::MapKey { map, key } => self.map_insert(*map, key.as_str(), value),
            ChildSlot::ArrayIndex { array, index } => self.array_set(*array, *index, value),
        }
    }

    /// Prepare `slot` as a container of `kind`.
    ///
    /// Missing slots are created, matching containers are reused, and legacy
    /// falsy values (`undef`, `""`, `"0"`) are replaced by the container.
    /// Other shapes are preserved and reported as a conflict.
    pub fn ensure_container(
        &mut self,
        slot: &ChildSlot,
        kind: ContainerKind,
        origin: Option<Loc>,
    ) -> Result<ContainerPreparation, TreeError> {
        self.validate_slot_parent(slot)?;
        if let Some(existing) = self.slot_get(slot) {
            let class = self
                .node_class(existing)
                .ok_or(TreeError::InvalidNode(existing))?;
            if class.accepts(kind) {
                return Ok(ContainerPreparation::Ready(existing));
            }
            if !class.is_replaceable() {
                return Ok(ContainerPreparation::Conflict(class));
            }
        }
        let container = kind.alloc(self, origin);
        self.slot_set(slot, container)?;
        Ok(ContainerPreparation::Ready(container))
    }

    /// Return the map child of `kind`, creating it when absent.
    ///
    /// Unlike [`Tree::ensure_container`], resolution preserves any existing
    /// child of another shape for validation instead of replacing legacy-falsy
    /// scalars, and yields `None` for it.
    pub fn ensure_child_container(
        &mut self,
        parent: NodeId,
        key: &str,
        kind: ContainerKind,
        origin: Option<Loc>,
    ) -> Result<Option<NodeId>, TreeError> {
        match self.node(parent) {
            None => return Err(TreeError::InvalidNode(parent)),
            Some(node) if !matches!(node.kind, NodeKind::Map(_)) => {
                return Err(TreeError::NotAMap(parent));
            }
            Some(_) => {}
        }
        if let Some(existing) = self.map_get(parent, key) {
            let shape = self
                .shape(existing)
                .ok_or(TreeError::InvalidNode(existing))?;
            return Ok(kind.matches(shape).then_some(existing));
        }
        let container = kind.alloc(self, origin);
        self.map_insert(parent, key, container)?;
        Ok(Some(container))
    }

    fn validate_slot_parent(&self, slot: &ChildSlot) -> Result<(), TreeError> {
        match slot {
            ChildSlot::MapKey { map, .. } => match self.node(*map) {
                None => Err(TreeError::InvalidNode(*map)),
                Some(node) if !matches!(node.kind, NodeKind::Map(_)) => {
                    Err(TreeError::NotAMap(*map))
                }
                Some(_) => Ok(()),
            },
            ChildSlot::ArrayIndex { array, .. } => match self.node(*array) {
                None => Err(TreeError::InvalidNode(*array)),
                Some(node) if !matches!(node.kind, NodeKind::Array(_)) => {
                    Err(TreeError::NotAnArray(*array))
                }
                Some(_) => Ok(()),
            },
        }
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

fn is_legacy_falsy_text(text: &str) -> bool {
    text.is_empty() || text == "0"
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

        assert!(tree.is_map(map));
        assert!(!tree.is_array(map));
        assert_eq!(tree.map_entries(map), Some(&[][..]));
        assert_eq!(tree.view(map), Some(NodeView::Map(&[])));
        assert!(tree.is_array(array));
        assert!(!tree.is_map(array));
        assert_eq!(tree.view(array), Some(NodeView::Array(&[])));
        assert_eq!(tree.shape(array), Some(NodeShape::Array));
        assert_eq!(tree.view(undef), Some(NodeView::Undef));
        assert_eq!(tree.shape(undef), Some(NodeShape::Undef));
        assert_eq!(tree.origin(undef), origin.as_ref());
    }

    #[test]
    fn legacy_truthiness_and_classes_match_perl_semantics() {
        let mut tree = Tree::new();
        let empty = tree.alloc_scalar("", ScalarDisplay::Text, None);
        let zero = tree.alloc_scalar("0", ScalarDisplay::Text, None);
        let leading_zero = tree.alloc_scalar("00", ScalarDisplay::Text, None);
        let value = tree.alloc_scalar("1", ScalarDisplay::Text, None);
        let map = tree.alloc_map(None);
        let array = tree.alloc_array(None);
        let undef = tree.alloc_undef(None);

        assert_eq!(tree.legacy_truthiness(empty), Some(Truthiness::Falsy));
        assert_eq!(tree.legacy_truthiness(zero), Some(Truthiness::Falsy));
        assert_eq!(tree.legacy_truthiness(undef), Some(Truthiness::Falsy));
        assert_eq!(
            tree.legacy_truthiness(leading_zero),
            Some(Truthiness::Truthy)
        );
        assert_eq!(tree.legacy_truthiness(value), Some(Truthiness::Truthy));
        assert_eq!(tree.legacy_truthiness(map), Some(Truthiness::Truthy));
        assert_eq!(tree.legacy_truthiness(array), Some(Truthiness::Truthy));
        assert_eq!(tree.legacy_truthiness(tree.node_count()), None);

        assert_eq!(tree.node_class(empty), Some(NodeClass::FalsyScalar));
        assert_eq!(tree.node_class(zero), Some(NodeClass::FalsyScalar));
        assert_eq!(tree.node_class(undef), Some(NodeClass::Undef));
        assert_eq!(tree.node_class(value), Some(NodeClass::TruthyScalar));
        assert_eq!(tree.node_class(map), Some(NodeClass::Map));
        assert_eq!(tree.node_class(array), Some(NodeClass::Array));
        assert_eq!(tree.node_class(tree.node_count()), None);

        assert!(NodeClass::Map.accepts(ContainerKind::Map));
        assert!(!NodeClass::Map.accepts(ContainerKind::Array));
        assert!(NodeClass::Array.accepts(ContainerKind::Array));
        assert!(NodeClass::Undef.is_replaceable());
        assert!(NodeClass::FalsyScalar.is_replaceable());
        assert!(!NodeClass::TruthyScalar.is_replaceable());
        assert_eq!(NodeClass::FalsyScalar.name(), "falsy scalar");
        assert_eq!(NodeShape::Undef.name(), "undef");
        assert_eq!(tree.shape_name(tree.node_count()), "missing node");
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
        assert_eq!(tree.slot_get(&map_slot), None);
        assert_eq!(tree.slot_set(&map_slot, first), Ok(None));
        assert_eq!(tree.slot_get(&map_slot), Some(first));
        assert_eq!(tree.slot_set(&map_slot, replacement), Ok(Some(first)));
        assert_eq!(tree.slot_set(&array_slot, replacement), Ok(None));
        assert_eq!(tree.slot_get(&array_slot), Some(replacement));
    }

    #[test]
    fn ensure_container_replaces_only_legacy_falsy_values() {
        let mut tree = Tree::new();
        let root = tree.root();
        let origin = Some(Loc::new("test.conf", 4));

        let map_slot = ChildSlot::map_key(root, "daemon");
        let daemon = match tree.ensure_container(&map_slot, ContainerKind::Map, origin.clone()) {
            Ok(ContainerPreparation::Ready(id)) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert_eq!(tree.slot_get(&map_slot), Some(daemon));
        assert_eq!(tree.origin(daemon), origin.as_ref());
        assert_eq!(
            tree.ensure_container(&map_slot, ContainerKind::Map, None),
            Ok(ContainerPreparation::Ready(daemon))
        );

        let falsy = tree.alloc_scalar("0", ScalarDisplay::Text, origin.clone());
        tree.map_insert(daemon, "falsy", falsy).unwrap();
        let falsy_slot = ChildSlot::map_key(daemon, "falsy");
        let replacement_origin = Some(Loc::new("test.conf", 5));
        let replacement = match tree.ensure_container(
            &falsy_slot,
            ContainerKind::Array,
            replacement_origin.clone(),
        ) {
            Ok(ContainerPreparation::Ready(id)) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert_ne!(replacement, falsy);
        assert!(tree.is_array(replacement));
        assert_eq!(tree.origin(replacement), replacement_origin.as_ref());

        let undef = tree.alloc_undef(None);
        tree.map_insert(daemon, "undef", undef).unwrap();
        let undef_slot = ChildSlot::map_key(daemon, "undef");
        let map = match tree.ensure_container(&undef_slot, ContainerKind::Map, None) {
            Ok(ContainerPreparation::Ready(id)) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert!(tree.is_map(map));

        let truthy = tree.alloc_scalar("1", ScalarDisplay::Text, None);
        tree.map_insert(daemon, "truthy", truthy).unwrap();
        let truthy_slot = ChildSlot::map_key(daemon, "truthy");
        assert_eq!(
            tree.ensure_container(&truthy_slot, ContainerKind::Map, None),
            Ok(ContainerPreparation::Conflict(NodeClass::TruthyScalar))
        );
        assert_eq!(tree.map_get(daemon, "truthy"), Some(truthy));

        let array = tree.alloc_array(None);
        tree.map_insert(daemon, "array", array).unwrap();
        let array_slot = ChildSlot::map_key(daemon, "array");
        assert_eq!(
            tree.ensure_container(&array_slot, ContainerKind::Map, None),
            Ok(ContainerPreparation::Conflict(NodeClass::Array))
        );
        assert_eq!(tree.map_get(daemon, "array"), Some(array));

        let items = tree.alloc_array(None);
        let falsy_item = tree.alloc_scalar("", ScalarDisplay::Text, None);
        tree.array_push(items, falsy_item).unwrap();
        let item_slot = ChildSlot::array_index(items, 0);
        let item_map = match tree.ensure_container(&item_slot, ContainerKind::Map, None) {
            Ok(ContainerPreparation::Ready(id)) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert_ne!(item_map, falsy_item);
        assert!(tree.is_map(item_map));
        assert_eq!(tree.array_get(items, 0), Some(item_map));
    }

    #[test]
    fn ensure_container_rejects_invalid_or_wrong_kind_slot_parents() {
        let mut tree = Tree::new();
        let scalar = tree.alloc_scalar("value", ScalarDisplay::Text, None);

        assert_eq!(
            tree.ensure_container(&ChildSlot::map_key(scalar, "key"), ContainerKind::Map, None),
            Err(TreeError::NotAMap(scalar))
        );
        assert_eq!(
            tree.ensure_container(
                &ChildSlot::array_index(scalar, 0),
                ContainerKind::Array,
                None
            ),
            Err(TreeError::NotAnArray(scalar))
        );
        assert_eq!(
            tree.ensure_container(
                &ChildSlot::map_key(tree.node_count(), "key"),
                ContainerKind::Map,
                None
            ),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
        assert_eq!(
            tree.ensure_container(
                &ChildSlot::array_index(tree.node_count(), 0),
                ContainerKind::Array,
                None
            ),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
    }

    #[test]
    fn ensure_child_container_creates_matching_children_and_preserves_other_shapes() {
        let mut tree = Tree::new();
        let root = tree.root();
        let origin = Some(Loc::new("test.conf", 3));
        let created = tree
            .ensure_child_container(root, "web", ContainerKind::Map, origin.clone())
            .unwrap()
            .unwrap();
        assert!(tree.is_map(created));
        assert_eq!(tree.map_get(root, "web"), Some(created));
        assert_eq!(tree.origin(created), origin.as_ref());

        let reused = tree
            .ensure_child_container(root, "web", ContainerKind::Map, None)
            .unwrap();
        assert_eq!(reused, Some(created));

        let scalar = tree.alloc_scalar("value", ScalarDisplay::Text, None);
        tree.map_insert(root, "scalar", scalar).unwrap();
        assert_eq!(
            tree.ensure_child_container(root, "scalar", ContainerKind::Array, None),
            Ok(None)
        );
        assert_eq!(tree.map_get(root, "scalar"), Some(scalar));

        let not_a_map = tree
            .ensure_child_container(scalar, "child", ContainerKind::Map, None)
            .unwrap_err();
        assert_eq!(not_a_map, TreeError::NotAMap(scalar));
        let invalid = tree
            .ensure_child_container(tree.node_count(), "child", ContainerKind::Map, None)
            .unwrap_err();
        assert_eq!(invalid, TreeError::InvalidNode(tree.node_count()));
    }
}
