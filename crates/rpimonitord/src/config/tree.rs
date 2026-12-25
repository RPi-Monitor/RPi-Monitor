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

/// Policy for preparing a slot as a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerIntent {
    /// Replace absent, `undef`, or legacy-falsy scalar slots and report any
    /// other incompatible shape as a conflict.
    ReplaceLegacyFalsy,
    /// Create only absent slots and preserve every existing incompatible shape.
    PreserveIncompatible,
}

/// Structured details of an incompatible slot found while preparing a container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerConflict {
    /// Slot whose parent or existing value does not match the requested container.
    pub slot: ChildSlot,
    /// Container kind the caller requested.
    pub expected: ContainerKind,
    /// Legacy class of the conflicting parent or slot value.
    pub found: NodeClass,
}

/// Result of preparing a slot as a container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainerPreparation {
    /// The slot already held the requested container or now holds a new one.
    Ready(NodeId),
    /// An existing incompatible shape was preserved under [`ContainerIntent::PreserveIncompatible`].
    Preserved(NodeId),
    /// A shape conflict was found under [`ContainerIntent::ReplaceLegacyFalsy`].
    Conflict(ContainerConflict),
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

    fn class(&self) -> NodeClass {
        match self {
            Self::Map(_) => NodeClass::Map,
            Self::Array(_) => NodeClass::Array,
            Self::Undef => NodeClass::Undef,
            Self::Scalar(scalar) if is_legacy_falsy_text(&scalar.text) => NodeClass::FalsyScalar,
            Self::Scalar(_) => NodeClass::TruthyScalar,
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

    pub fn node_class(&self, id: NodeId) -> Option<NodeClass> {
        self.node(id).map(|node| node.kind.class())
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

    /// Prepare `slot` as a container of `kind` according to `intent`.
    ///
    /// Missing slots are created and matching containers are reused. Under
    /// [`ContainerIntent::ReplaceLegacyFalsy`], `undef` and legacy-falsy scalar
    /// values (`""`, `"0"`) are replaced while every other incompatible shape,
    /// including a wrong-kind parent, is reported as a
    /// [`ContainerPreparation::Conflict`]. Under
    /// [`ContainerIntent::PreserveIncompatible`], every existing incompatible
    /// shape is left untouched and reported as [`ContainerPreparation::Preserved`],
    /// while a wrong-kind parent returns [`TreeError::SlotParent`]. A missing
    /// parent returns [`TreeError::InvalidNode`].
    pub fn prepare_container(
        &mut self,
        slot: &ChildSlot,
        kind: ContainerKind,
        intent: ContainerIntent,
        origin: Option<Loc>,
    ) -> Result<ContainerPreparation, TreeError> {
        let parent = slot.parent();
        let parent_kind = slot.parent_kind();
        let Some(parent_node) = self.node(parent) else {
            return Err(TreeError::InvalidNode(parent));
        };
        if parent_node.kind.shape() != parent_kind.shape() {
            return match intent {
                ContainerIntent::ReplaceLegacyFalsy => {
                    Ok(ContainerPreparation::Conflict(ContainerConflict {
                        slot: slot.clone(),
                        expected: kind,
                        found: parent_node.kind.class(),
                    }))
                }
                ContainerIntent::PreserveIncompatible => Err(TreeError::SlotParent {
                    slot: slot.clone(),
                    expected: parent_kind,
                    found: parent_node.kind.shape(),
                }),
            };
        }
        if let Some(existing) = self.slot_get(slot) {
            let Some(existing_node) = self.node(existing) else {
                return Err(TreeError::InvalidNode(existing));
            };
            let class = existing_node.kind.class();
            if class.accepts(kind) {
                return Ok(ContainerPreparation::Ready(existing));
            }
            match intent {
                ContainerIntent::PreserveIncompatible => {
                    return Ok(ContainerPreparation::Preserved(existing));
                }
                ContainerIntent::ReplaceLegacyFalsy => {
                    if !class.is_replaceable() {
                        return Ok(ContainerPreparation::Conflict(ContainerConflict {
                            slot: slot.clone(),
                            expected: kind,
                            found: class,
                        }));
                    }
                }
            }
        }
        let container = kind.alloc(self, origin);
        self.slot_set(slot, container)?;
        Ok(ContainerPreparation::Ready(container))
    }

    fn validate_slot_parent(&self, slot: &ChildSlot) -> Result<(), TreeError> {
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
    fn prepare_container_replaces_only_legacy_falsy_under_strict_intent() {
        let mut tree = Tree::new();
        let root = tree.root();
        let origin = Some(Loc::new("test.conf", 4));

        let map_slot = ChildSlot::map_key(root, "daemon");
        let daemon = match tree
            .prepare_container(
                &map_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                origin.clone(),
            )
            .unwrap()
        {
            ContainerPreparation::Ready(id) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert_eq!(tree.slot_get(&map_slot), Some(daemon));
        assert_eq!(tree.origin(daemon), origin.as_ref());
        assert_eq!(
            tree.prepare_container(
                &map_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Ok(ContainerPreparation::Ready(daemon))
        );

        let falsy = tree.alloc_scalar("0", ScalarDisplay::Text, origin.clone());
        tree.map_insert(daemon, "falsy", falsy).unwrap();
        let falsy_slot = ChildSlot::map_key(daemon, "falsy");
        let replacement_origin = Some(Loc::new("test.conf", 5));
        let replacement = match tree
            .prepare_container(
                &falsy_slot,
                ContainerKind::Array,
                ContainerIntent::ReplaceLegacyFalsy,
                replacement_origin.clone(),
            )
            .unwrap()
        {
            ContainerPreparation::Ready(id) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert_ne!(replacement, falsy);
        assert!(tree.is_array(replacement));
        assert_eq!(tree.origin(replacement), replacement_origin.as_ref());

        let undef = tree.alloc_undef(None);
        tree.map_insert(daemon, "undef", undef).unwrap();
        let undef_slot = ChildSlot::map_key(daemon, "undef");
        let map = match tree
            .prepare_container(
                &undef_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            )
            .unwrap()
        {
            ContainerPreparation::Ready(id) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert!(tree.is_map(map));

        let truthy = tree.alloc_scalar("1", ScalarDisplay::Text, None);
        tree.map_insert(daemon, "truthy", truthy).unwrap();
        let truthy_slot = ChildSlot::map_key(daemon, "truthy");
        assert_eq!(
            tree.prepare_container(
                &truthy_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Ok(ContainerPreparation::Conflict(ContainerConflict {
                slot: truthy_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeClass::TruthyScalar,
            }))
        );
        assert_eq!(tree.map_get(daemon, "truthy"), Some(truthy));

        let array = tree.alloc_array(None);
        tree.map_insert(daemon, "array", array).unwrap();
        let array_slot = ChildSlot::map_key(daemon, "array");
        assert_eq!(
            tree.prepare_container(
                &array_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Ok(ContainerPreparation::Conflict(ContainerConflict {
                slot: array_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeClass::Array,
            }))
        );
        assert_eq!(tree.map_get(daemon, "array"), Some(array));

        let items = tree.alloc_array(None);
        let falsy_item = tree.alloc_scalar("", ScalarDisplay::Text, None);
        tree.array_push(items, falsy_item).unwrap();
        let item_slot = ChildSlot::array_index(items, 0);
        let item_map = match tree
            .prepare_container(
                &item_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            )
            .unwrap()
        {
            ContainerPreparation::Ready(id) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert_ne!(item_map, falsy_item);
        assert!(tree.is_map(item_map));
        assert_eq!(tree.array_get(items, 0), Some(item_map));
    }

    #[test]
    fn prepare_container_reports_parent_conflicts_and_invalid_parents() {
        let mut tree = Tree::new();
        let scalar = tree.alloc_scalar("value", ScalarDisplay::Text, None);
        let key_slot = ChildSlot::map_key(scalar, "key");
        assert_eq!(
            tree.prepare_container(
                &key_slot,
                ContainerKind::Array,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Ok(ContainerPreparation::Conflict(ContainerConflict {
                slot: key_slot.clone(),
                expected: ContainerKind::Array,
                found: NodeClass::TruthyScalar,
            }))
        );

        let array_slot = ChildSlot::array_index(scalar, 0);
        assert_eq!(
            tree.prepare_container(
                &array_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Ok(ContainerPreparation::Conflict(ContainerConflict {
                slot: array_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeClass::TruthyScalar,
            }))
        );

        let root = tree.root();
        let root_array_slot = ChildSlot::array_index(root, 0);
        assert_eq!(
            tree.prepare_container(
                &root_array_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Ok(ContainerPreparation::Conflict(ContainerConflict {
                slot: root_array_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeClass::Map,
            }))
        );

        let missing_key_slot = ChildSlot::map_key(tree.node_count(), "key");
        assert_eq!(
            tree.prepare_container(
                &missing_key_slot,
                ContainerKind::Map,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
        let missing_array_slot = ChildSlot::array_index(tree.node_count(), 0);
        assert_eq!(
            tree.prepare_container(
                &missing_array_slot,
                ContainerKind::Array,
                ContainerIntent::ReplaceLegacyFalsy,
                None,
            ),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
    }

    #[test]
    fn prepare_container_preserves_incompatible_shapes_under_resolution_intent() {
        let mut tree = Tree::new();
        let root = tree.root();
        let origin = Some(Loc::new("test.conf", 3));
        let web_slot = ChildSlot::map_key(root, "web");
        let created = match tree
            .prepare_container(
                &web_slot,
                ContainerKind::Map,
                ContainerIntent::PreserveIncompatible,
                origin.clone(),
            )
            .unwrap()
        {
            ContainerPreparation::Ready(id) => id,
            other => panic!("unexpected preparation: {:?}", other),
        };
        assert!(tree.is_map(created));
        assert_eq!(tree.map_get(root, "web"), Some(created));
        assert_eq!(tree.origin(created), origin.as_ref());
        assert_eq!(
            tree.prepare_container(
                &web_slot,
                ContainerKind::Map,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Ok(ContainerPreparation::Ready(created))
        );

        let scalar = tree.alloc_scalar("value", ScalarDisplay::Text, None);
        tree.map_insert(root, "scalar", scalar).unwrap();
        let scalar_slot = ChildSlot::map_key(root, "scalar");
        assert_eq!(
            tree.prepare_container(
                &scalar_slot,
                ContainerKind::Array,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Ok(ContainerPreparation::Preserved(scalar))
        );
        assert_eq!(tree.map_get(root, "scalar"), Some(scalar));

        let falsy = tree.alloc_scalar("0", ScalarDisplay::Text, None);
        tree.map_insert(root, "falsy", falsy).unwrap();
        let falsy_slot = ChildSlot::map_key(root, "falsy");
        assert_eq!(
            tree.prepare_container(
                &falsy_slot,
                ContainerKind::Map,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Ok(ContainerPreparation::Preserved(falsy))
        );
        assert_eq!(tree.map_get(root, "falsy"), Some(falsy));

        let array = tree.alloc_array(None);
        tree.map_insert(root, "array", array).unwrap();
        let array_slot = ChildSlot::map_key(root, "array");
        assert_eq!(
            tree.prepare_container(
                &array_slot,
                ContainerKind::Map,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Ok(ContainerPreparation::Preserved(array))
        );
        assert_eq!(tree.map_get(root, "array"), Some(array));

        let not_a_map_slot = ChildSlot::map_key(scalar, "child");
        assert_eq!(
            tree.prepare_container(
                &not_a_map_slot,
                ContainerKind::Map,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Err(TreeError::SlotParent {
                slot: not_a_map_slot.clone(),
                expected: ContainerKind::Map,
                found: NodeShape::Scalar,
            })
        );
        let not_an_array_slot = ChildSlot::array_index(scalar, 0);
        assert_eq!(
            tree.prepare_container(
                &not_an_array_slot,
                ContainerKind::Array,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Err(TreeError::SlotParent {
                slot: not_an_array_slot.clone(),
                expected: ContainerKind::Array,
                found: NodeShape::Scalar,
            })
        );

        let missing_slot = ChildSlot::map_key(tree.node_count(), "child");
        assert_eq!(
            tree.prepare_container(
                &missing_slot,
                ContainerKind::Map,
                ContainerIntent::PreserveIncompatible,
                None,
            ),
            Err(TreeError::InvalidNode(tree.node_count()))
        );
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
