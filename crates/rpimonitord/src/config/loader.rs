use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::tree::{Loc, NodeId, NodeKind, ScalarDisplay, Tree, TreeError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadEventKind {
    OpenFailed,
    MissingInclude,
    InvalidIncludeTarget,
    IncludeCycle,
    MalformedLine,
    MalformedKey,
    ShapeConflict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadEvent {
    pub kind: LoadEventKind,
    pub loc: Option<Loc>,
    pub message: String,
}

/// Result of loading configuration files.
///
/// On failure the loader stops at the first open, inclusion or structural
/// error; `events` then contains that single localized event and `tree` holds
/// the partial configuration built so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadOutcome {
    pub tree: Tree,
    pub events: Vec<LoadEvent>,
}

impl LoadOutcome {
    pub fn is_ok(&self) -> bool {
        self.events.is_empty()
    }
}

struct PendingFile {
    path: PathBuf,
    display_path: String,
    ancestors: Vec<PathBuf>,
    included_from: Option<Loc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RemapScope {
    page: usize,
    namespace: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RemapKey {
    scope: RemapScope,
    source_index: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Segment {
    Key(String),
    Index { raw: String, index: usize },
}

impl Segment {
    fn raw(&self) -> &str {
        match self {
            Segment::Key(key) => key,
            Segment::Index { raw, .. } => raw,
        }
    }

    fn is_index(&self) -> bool {
        matches!(self, Segment::Index { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContainerKind {
    Map,
    Array,
}

impl ContainerKind {
    fn name(self) -> &'static str {
        match self {
            ContainerKind::Map => "map",
            ContainerKind::Array => "array",
        }
    }

    fn alloc(self, tree: &mut Tree, origin: Option<Loc>) -> NodeId {
        match self {
            ContainerKind::Map => tree.alloc_map(origin),
            ContainerKind::Array => tree.alloc_array(origin),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotClass {
    Map,
    Array,
    Undef,
    FalsyScalar,
    TruthyScalar,
}

impl SlotClass {
    fn name(self) -> &'static str {
        match self {
            SlotClass::Map => "map",
            SlotClass::Array => "array",
            SlotClass::Undef => "undef",
            SlotClass::FalsyScalar => "falsy scalar",
            SlotClass::TruthyScalar => "scalar",
        }
    }

    fn accepts(self, kind: ContainerKind) -> bool {
        matches!(
            (self, kind),
            (SlotClass::Map, ContainerKind::Map) | (SlotClass::Array, ContainerKind::Array)
        )
    }

    fn is_replaceable(self) -> bool {
        matches!(self, SlotClass::Undef | SlotClass::FalsyScalar)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    MapKey { map: NodeId, key: String },
    ArrayIndex { array: NodeId, index: usize },
}

impl Slot {
    fn map_key(map: NodeId, key: &str) -> Self {
        Self::MapKey {
            map,
            key: key.to_string(),
        }
    }

    fn array_index(array: NodeId, index: usize) -> Self {
        Self::ArrayIndex { array, index }
    }

    fn description(&self) -> String {
        match self {
            Slot::MapKey { key, .. } => format!("key '{}'", key),
            Slot::ArrayIndex { index, .. } => format!("array index {}", index + 1),
        }
    }

    fn get(&self, tree: &Tree) -> Option<NodeId> {
        match self {
            Slot::MapKey { map, key } => tree.map_get(*map, key),
            Slot::ArrayIndex { array, index } => tree.array_get(*array, *index),
        }
    }

    fn set(&self, tree: &mut Tree, value: NodeId) -> Result<Option<NodeId>, TreeError> {
        match self {
            Slot::MapKey { map, key } => tree.map_insert(*map, key.as_str(), value),
            Slot::ArrayIndex { array, index } => tree.array_set(*array, *index, value),
        }
    }
}

struct FileContext<'a> {
    tree: &'a mut Tree,
    counters: &'a mut HashMap<RemapScope, usize>,
    remapped: HashMap<RemapKey, usize>,
}

impl FileContext<'_> {
    fn assign_line(
        &mut self,
        segments: &[Segment],
        value: &str,
        loc: &Loc,
    ) -> Result<(), LoadEvent> {
        debug_assert!(
            !segments.is_empty(),
            "parse_key never returns an empty path"
        );
        let mut node = self.tree.root();
        let mut namespace: Option<String> = None;
        let mut previous_segment: Option<String> = None;
        let mut page = 0usize;

        for (index, current) in segments.iter().enumerate() {
            if index + 1 == segments.len() {
                return assign_final(self.tree, node, current, value, loc);
            }
            let next = &segments[index + 1];
            let current_raw = current.raw();

            if namespace.is_none() {
                namespace = Some(current_raw.to_string());
            }
            if matches!(namespace.as_deref(), Some("alert") | Some("web")) {
                namespace = Some(current_raw.to_string());
            }

            node = if next.is_index() {
                match current {
                    Segment::Index { index, .. } => ensure_index_container(
                        self.tree,
                        node,
                        index - 1,
                        ContainerKind::Array,
                        loc,
                    )?,
                    Segment::Key(key) => {
                        ensure_child_container(self.tree, node, key, ContainerKind::Array, loc)?
                    }
                }
            } else {
                match current {
                    Segment::Index { raw, index } => {
                        let source_index = *index;
                        if matches!(
                            previous_segment.as_deref(),
                            Some("status") | Some("statistics")
                        ) {
                            page = source_index;
                        }
                        let namespace_name = namespace.as_deref().unwrap_or("");
                        let mapped_index =
                            if should_remap_index(namespace_name, previous_segment.as_deref()) {
                                self.remap_index(page, namespace_name, raw, loc)?
                            } else {
                                source_index
                            };
                        ensure_index_container(
                            self.tree,
                            node,
                            mapped_index - 1,
                            ContainerKind::Map,
                            loc,
                        )?
                    }
                    Segment::Key(key) => {
                        ensure_child_container(self.tree, node, key, ContainerKind::Map, loc)?
                    }
                }
            };

            previous_segment = Some(current_raw.to_string());
        }

        Ok(())
    }

    fn remap_index(
        &mut self,
        page: usize,
        namespace: &str,
        source_index: &str,
        loc: &Loc,
    ) -> Result<usize, LoadEvent> {
        let scope = RemapScope {
            page,
            namespace: namespace.to_string(),
        };
        let key = RemapKey {
            scope: scope.clone(),
            source_index: source_index.to_string(),
        };
        if let Some(existing) = self.remapped.get(&key) {
            return Ok(*existing);
        }

        let mapped_index = {
            let counter = self.counters.entry(scope).or_insert(0);
            *counter += 1;
            *counter
        };
        self.remapped.insert(key, mapped_index);
        // Legacy exposes these counters in the dumped configuration as a
        // sparse numeric array indexed by page.
        update_counter_tree(self.tree, page, namespace, mapped_index, loc)?;
        Ok(mapped_index)
    }
}

/// Load one or more legacy configuration files, including referenced files.
///
/// The loader stops at the first structural or include error and returns the
/// partial tree together with that localized event.
pub fn load_files<I, P>(files: I) -> LoadOutcome
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let mut tree = Tree::new();
    let mut queue = VecDeque::new();
    for path in files {
        let path = path.as_ref().to_path_buf();
        let display_path = path.to_string_lossy().into_owned();
        let ancestors = fs::canonicalize(&path)
            .map(|canonical| vec![canonical])
            .unwrap_or_default();
        queue.push_back(PendingFile {
            path,
            display_path,
            ancestors,
            included_from: None,
        });
    }

    let mut counters = HashMap::new();
    while let Some(item) = queue.pop_front() {
        let bytes = match fs::read(&item.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                let event = LoadEvent {
                    kind: LoadEventKind::OpenFailed,
                    loc: item.included_from,
                    message: format!(
                        "Error while openning configuration file \"{}\" because {}",
                        item.display_path, error
                    ),
                };
                return LoadOutcome {
                    tree,
                    events: vec![event],
                };
            }
        };
        let content = String::from_utf8_lossy(&bytes);
        if let Err(event) = load_file_content(
            &mut tree,
            &mut counters,
            &item,
            content.as_ref(),
            &mut queue,
        ) {
            return LoadOutcome {
                tree,
                events: vec![event],
            };
        }
    }

    LoadOutcome {
        tree,
        events: Vec::new(),
    }
}

fn load_file_content(
    tree: &mut Tree,
    counters: &mut HashMap<RemapScope, usize>,
    item: &PendingFile,
    content: &str,
    queue: &mut VecDeque<PendingFile>,
) -> Result<(), LoadEvent> {
    let mut context = FileContext {
        tree,
        counters,
        remapped: HashMap::new(),
    };
    for (zero_index, line) in content.lines().enumerate() {
        let loc = Loc {
            file: item.display_path.clone(),
            line: zero_index + 1,
        };
        if is_ignored_line(line) {
            continue;
        }
        if let Some(include_path) = line.strip_prefix("include=") {
            handle_include(item, include_path, &loc, queue)?;
            continue;
        }
        let Some(equals) = line.find('=') else {
            return Err(LoadEvent {
                kind: LoadEventKind::MalformedLine,
                loc: Some(loc),
                message: "malformed configuration line: missing '='".to_string(),
            });
        };
        let key = &line[..equals];
        let value = &line[equals + 1..];
        let segments = parse_key(key, &loc)?;
        context.assign_line(&segments, value, &loc)?;
    }
    Ok(())
}

fn is_ignored_line(line: &str) -> bool {
    line.trim().is_empty() || line.trim_start().starts_with('#')
}

fn handle_include(
    current: &PendingFile,
    include_path: &str,
    loc: &Loc,
    queue: &mut VecDeque<PendingFile>,
) -> Result<(), LoadEvent> {
    let path = PathBuf::from(include_path);
    match fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(LoadEvent {
                kind: LoadEventKind::InvalidIncludeTarget,
                loc: Some(loc.clone()),
                message: format!(
                    "included configuration file \"{}\" is not a regular file",
                    include_path
                ),
            });
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(LoadEvent {
                kind: LoadEventKind::MissingInclude,
                loc: Some(loc.clone()),
                message: format!(
                    "included configuration file \"{}\" does not exist",
                    include_path
                ),
            });
        }
        Err(error) => {
            return Err(LoadEvent {
                kind: LoadEventKind::InvalidIncludeTarget,
                loc: Some(loc.clone()),
                message: format!(
                    "included configuration file \"{}\" cannot be accessed because {}",
                    include_path, error
                ),
            });
        }
    }

    let canonical = fs::canonicalize(&path).ok();
    if let Some(canonical) = &canonical {
        if current
            .ancestors
            .iter()
            .any(|ancestor| ancestor == canonical)
        {
            return Err(LoadEvent {
                kind: LoadEventKind::IncludeCycle,
                loc: Some(loc.clone()),
                message: format!("include cycle detected for \"{}\"", include_path),
            });
        }
    }

    let mut ancestors = current.ancestors.clone();
    if let Some(canonical) = canonical {
        ancestors.push(canonical);
    }
    queue.push_back(PendingFile {
        path,
        display_path: include_path.to_string(),
        ancestors,
        included_from: Some(loc.clone()),
    });
    Ok(())
}

fn parse_key(key: &str, loc: &Loc) -> Result<Vec<Segment>, LoadEvent> {
    if key.is_empty() {
        return Err(LoadEvent {
            kind: LoadEventKind::MalformedKey,
            loc: Some(loc.clone()),
            message: "empty configuration key".to_string(),
        });
    }
    if key
        .split('.')
        .any(|part| part.is_empty() || part.chars().any(char::is_whitespace))
    {
        return Err(LoadEvent {
            kind: LoadEventKind::MalformedKey,
            loc: Some(loc.clone()),
            message: format!("malformed configuration key '{}'", key),
        });
    }

    let mut segments = Vec::new();
    for part in key.split('.') {
        if part.bytes().all(|byte| byte.is_ascii_digit()) {
            let index = part.parse::<usize>().map_err(|_| LoadEvent {
                kind: LoadEventKind::MalformedKey,
                loc: Some(loc.clone()),
                message: format!(
                    "malformed configuration key '{}': invalid array index '{}'",
                    key, part
                ),
            })?;
            if index == 0 {
                return Err(LoadEvent {
                    kind: LoadEventKind::MalformedKey,
                    loc: Some(loc.clone()),
                    message: format!(
                        "malformed configuration key '{}': array indices start at 1",
                        key
                    ),
                });
            }
            segments.push(Segment::Index {
                raw: part.to_string(),
                index,
            });
        } else {
            segments.push(Segment::Key(part.to_string()));
        }
    }
    Ok(segments)
}

fn should_remap_index(namespace: &str, previous_segment: Option<&str>) -> bool {
    matches!(namespace, "addons" | "static" | "dynamic")
        || (matches!(namespace, "status" | "statistics") && previous_segment == Some("content"))
}

fn ensure_child_container(
    tree: &mut Tree,
    parent: NodeId,
    key: &str,
    kind: ContainerKind,
    loc: &Loc,
) -> Result<NodeId, LoadEvent> {
    if !tree.is_map(parent) {
        return Err(shape_conflict(
            format!("key '{}'", key),
            kind.name(),
            kind_name(tree, parent),
            loc,
        ));
    }
    let slot = Slot::map_key(parent, key);
    ensure_container(tree, &slot, kind, loc)
}

fn ensure_index_container(
    tree: &mut Tree,
    array: NodeId,
    index: usize,
    kind: ContainerKind,
    loc: &Loc,
) -> Result<NodeId, LoadEvent> {
    if !tree.is_array(array) {
        return Err(shape_conflict(
            format!("array index {}", index + 1),
            kind.name(),
            kind_name(tree, array),
            loc,
        ));
    }
    let slot = Slot::array_index(array, index);
    ensure_container(tree, &slot, kind, loc)
}

fn ensure_container(
    tree: &mut Tree,
    slot: &Slot,
    kind: ContainerKind,
    loc: &Loc,
) -> Result<NodeId, LoadEvent> {
    if let Some(existing) = slot.get(tree) {
        let class = slot_class(tree, existing).map_err(|error| tree_failure(error, loc))?;
        if class.accepts(kind) {
            return Ok(existing);
        }
        if class.is_replaceable() {
            let replacement = kind.alloc(tree, Some(loc.clone()));
            slot.set(tree, replacement)
                .map_err(|error| tree_failure(error, loc))?;
            return Ok(replacement);
        }
        return Err(shape_conflict(
            slot.description(),
            kind.name(),
            class.name(),
            loc,
        ));
    }

    let id = kind.alloc(tree, Some(loc.clone()));
    slot.set(tree, id)
        .map_err(|error| tree_failure(error, loc))?;
    Ok(id)
}

fn assign_final(
    tree: &mut Tree,
    parent: NodeId,
    segment: &Segment,
    value: &str,
    loc: &Loc,
) -> Result<(), LoadEvent> {
    let slot = match segment {
        Segment::Key(key) => {
            if !tree.is_map(parent) {
                return Err(shape_conflict(
                    format!("key '{}'", key),
                    "map",
                    kind_name(tree, parent),
                    loc,
                ));
            }
            Slot::map_key(parent, key)
        }
        Segment::Index { index, .. } => {
            if !tree.is_array(parent) {
                return Err(shape_conflict(
                    format!("array index {}", index),
                    "array",
                    kind_name(tree, parent),
                    loc,
                ));
            }
            Slot::array_index(parent, index - 1)
        }
    };
    let scalar = tree.alloc_scalar(value.to_string(), ScalarDisplay::Text, Some(loc.clone()));
    slot.set(tree, scalar)
        .map_err(|error| tree_failure(error, loc))?;
    Ok(())
}

fn update_counter_tree(
    tree: &mut Tree,
    page: usize,
    namespace: &str,
    count: usize,
    loc: &Loc,
) -> Result<(), LoadEvent> {
    let root = tree.root();
    let counter_array = ensure_child_container(tree, root, "counter", ContainerKind::Array, loc)?;
    let page_map = ensure_index_container(tree, counter_array, page, ContainerKind::Map, loc)?;
    let scalar = tree.alloc_scalar(count.to_string(), ScalarDisplay::Number, None);
    tree.map_insert(page_map, namespace, scalar)
        .map_err(|error| tree_failure(error, loc))?;
    Ok(())
}

fn is_falsy_text(text: &str) -> bool {
    text.is_empty() || text == "0"
}

fn slot_class(tree: &Tree, id: NodeId) -> Result<SlotClass, TreeError> {
    let node = tree.node(id).ok_or(TreeError::InvalidNode(id))?;
    Ok(match &node.kind {
        NodeKind::Map(_) => SlotClass::Map,
        NodeKind::Array(_) => SlotClass::Array,
        NodeKind::Undef => SlotClass::Undef,
        NodeKind::Scalar(scalar) if is_falsy_text(&scalar.text) => SlotClass::FalsyScalar,
        NodeKind::Scalar(_) => SlotClass::TruthyScalar,
    })
}

fn kind_name(tree: &Tree, id: NodeId) -> &'static str {
    match tree.node(id).map(|node| &node.kind) {
        Some(NodeKind::Map(_)) => "map",
        Some(NodeKind::Array(_)) => "array",
        Some(NodeKind::Scalar(_)) => "scalar",
        Some(NodeKind::Undef) => "undef",
        None => "missing node",
    }
}

fn shape_conflict(context: String, expected: &str, found: &str, loc: &Loc) -> LoadEvent {
    LoadEvent {
        kind: LoadEventKind::ShapeConflict,
        loc: Some(loc.clone()),
        message: format!(
            "conflicting configuration shape for {}: expected {} but found {}",
            context, expected, found
        ),
    }
}

fn tree_failure(error: TreeError, loc: &Loc) -> LoadEvent {
    LoadEvent {
        kind: LoadEventKind::ShapeConflict,
        loc: Some(loc.clone()),
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::{NodeKind, ScalarDisplay};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_FIXTURE_ID: AtomicUsize = AtomicUsize::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let id = NEXT_FIXTURE_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "rpimonitord-config-test-{}-{}-{}",
                std::process::id(),
                name,
                id
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create test fixture directory");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write(&self, name: &str, content: &str) -> PathBuf {
            let path = self.path.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create fixture parent directory");
            }
            fs::write(&path, content).expect("write fixture file");
            path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn load_one(path: &Path) -> LoadOutcome {
        load_files([path])
    }

    fn array_root(tree: &Tree, key: &str) -> NodeId {
        tree.map_get(tree.root(), key)
            .unwrap_or_else(|| panic!("missing root array '{}'", key))
    }

    fn entry(tree: &Tree, root_key: &str, index: usize) -> NodeId {
        let array = array_root(tree, root_key);
        tree.array_get(array, index)
            .unwrap_or_else(|| panic!("missing {}[{}]", root_key, index))
    }

    fn field_text(tree: &Tree, parent: NodeId, key: &str) -> String {
        let id = tree
            .map_get(parent, key)
            .unwrap_or_else(|| panic!("missing field '{}'", key));
        tree.scalar_text(id)
            .unwrap_or_else(|| panic!("field '{}' is not a scalar", key))
            .to_string()
    }

    fn assert_scalar(
        tree: &Tree,
        id: NodeId,
        text: &str,
        display: ScalarDisplay,
        loc: Option<(&str, usize)>,
    ) {
        let node = tree.node(id).expect("scalar node exists");
        match &node.kind {
            NodeKind::Scalar(scalar) => {
                assert_eq!(scalar.text, text);
                assert_eq!(scalar.display, display);
            }
            other => panic!("expected scalar, found {:?}", other),
        }
        match loc {
            Some((file, line)) => {
                assert_eq!(
                    node.origin,
                    Some(Loc {
                        file: file.to_string(),
                        line
                    })
                );
            }
            None => assert_eq!(node.origin, None),
        }
    }

    #[test]
    fn parses_comments_blank_lines_and_first_equals() {
        let fixture = TestDir::new("syntax");
        let path = fixture.write(
            "syntax.conf",
            "# comment\n   # indented comment\n\nweb.page.title=Monitor=Status\ndynamic.1.name=load\ndynamic.1.postprocess=$1==0?1:2\ndynamic.1.source=printf a=b\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let file = path.to_string_lossy();
        let web = tree.map_get(tree.root(), "web").unwrap();
        let page = tree.map_get(web, "page").unwrap();
        let title = tree.map_get(page, "title").unwrap();
        assert_scalar(
            tree,
            title,
            "Monitor=Status",
            ScalarDisplay::Text,
            Some((&file, 4)),
        );

        let dynamic = entry(tree, "dynamic", 0);
        let name = tree.map_get(dynamic, "name").unwrap();
        assert_scalar(tree, name, "load", ScalarDisplay::Text, Some((&file, 5)));
        let postprocess = tree.map_get(dynamic, "postprocess").unwrap();
        assert_scalar(
            tree,
            postprocess,
            "$1==0?1:2",
            ScalarDisplay::Text,
            Some((&file, 6)),
        );
        let source = tree.map_get(dynamic, "source").unwrap();
        assert_scalar(
            tree,
            source,
            "printf a=b",
            ScalarDisplay::Text,
            Some((&file, 7)),
        );
    }

    #[test]
    fn groups_dotted_fields_under_one_indexed_entry() {
        let fixture = TestDir::new("grouping");
        let path = fixture.write(
            "group.conf",
            "dynamic.1.name=load\ndynamic.1.source=/proc/loadavg\ndynamic.1.regexp=(\\S+)\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let dynamic = array_root(tree, "dynamic");
        assert_eq!(tree.array_items(dynamic).unwrap().len(), 1);
        let item = entry(tree, "dynamic", 0);
        assert_eq!(tree.map_keys(item), vec!["name", "source", "regexp"]);
        assert_eq!(field_text(tree, item, "name"), "load");
        assert_eq!(field_text(tree, item, "source"), "/proc/loadavg");
        assert_eq!(field_text(tree, item, "regexp"), "(\\S+)");
    }

    #[test]
    fn preserves_sparse_one_based_indices_and_nested_numeric_paths() {
        let fixture = TestDir::new("sparse-nested");
        let path = fixture.write(
            "nested.conf",
            "web.status.2.title=Second\nweb.status.1.content.1.1=First detail\nweb.status.1.content.1.2=Second detail\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        assert_eq!(tree.array_items(status).unwrap().len(), 2);
        assert!(tree.array_get(status, 0).is_some());
        assert!(tree.array_get(status, 1).is_some());
        assert_eq!(
            field_text(tree, tree.array_get(status, 1).unwrap(), "title"),
            "Second"
        );

        let first_status = tree.array_get(status, 0).unwrap();
        let content = tree.map_get(first_status, "content").unwrap();
        let nested = tree.array_get(content, 0).unwrap();
        assert!(matches!(
            tree.node(nested).unwrap().kind,
            NodeKind::Array(_)
        ));
        let nested = match &tree.node(nested).unwrap().kind {
            NodeKind::Array(items) => items,
            _ => unreachable!(),
        };
        assert_eq!(nested.len(), 2);
        assert_eq!(tree.scalar_text(nested[0].unwrap()), Some("First detail"));
        assert_eq!(tree.scalar_text(nested[1].unwrap()), Some("Second detail"));
    }

    #[test]
    fn remaps_first_appearance_per_root_and_web_content_page() {
        let fixture = TestDir::new("remap");
        let path = fixture.write(
            "remap.conf",
            "dynamic.3.name=first\ndynamic.3.source=source1\ndynamic.1.name=second\nstatic.5.name=static_first\nstatic.2.name=static_second\nweb.status.1.content.3.title=content_first\nweb.status.1.content.1.title=content_second\nweb.addons.4.title=addon_first\nweb.addons.2.title=addon_second\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;

        assert_eq!(field_text(tree, entry(tree, "dynamic", 0), "name"), "first");
        assert_eq!(
            field_text(tree, entry(tree, "dynamic", 0), "source"),
            "source1"
        );
        assert_eq!(
            field_text(tree, entry(tree, "dynamic", 1), "name"),
            "second"
        );
        assert_eq!(
            field_text(tree, entry(tree, "static", 0), "name"),
            "static_first"
        );
        assert_eq!(
            field_text(tree, entry(tree, "static", 1), "name"),
            "static_second"
        );

        let web = tree.map_get(tree.root(), "web").unwrap();
        let addons = tree.map_get(web, "addons").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(addons, 0).unwrap(), "title"),
            "addon_first"
        );
        assert_eq!(
            field_text(tree, tree.array_get(addons, 1).unwrap(), "title"),
            "addon_second"
        );

        let status = tree.map_get(web, "status").unwrap();
        let status_entry = tree.array_get(status, 0).unwrap();
        let content = tree.map_get(status_entry, "content").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(content, 0).unwrap(), "title"),
            "content_first"
        );
        assert_eq!(
            field_text(tree, tree.array_get(content, 1).unwrap(), "title"),
            "content_second"
        );

        let counter = tree.map_get(tree.root(), "counter").unwrap();
        let page0 = tree.array_get(counter, 0).unwrap();
        assert_eq!(field_text(tree, page0, "dynamic"), "2");
        assert_eq!(field_text(tree, page0, "static"), "2");
        assert_eq!(field_text(tree, page0, "addons"), "2");
        let page1 = tree.array_get(counter, 1).unwrap();
        assert_eq!(field_text(tree, page1, "status"), "2");
        let counter_scalar = tree.map_get(page0, "dynamic").unwrap();
        assert_eq!(
            tree.scalar(counter_scalar).unwrap().display,
            ScalarDisplay::Number
        );
    }

    #[test]
    fn first_appearance_counters_continue_across_files() {
        let fixture = TestDir::new("cross-file-counters");
        let first = fixture.write(
            "first.conf",
            "dynamic.1.name=first\ndynamic.2.name=second\n",
        );
        let second = fixture.write(
            "second.conf",
            "dynamic.1.name=third\nweb.status.1.content.1.title=A\n",
        );
        let outcome = load_files([&first, &second]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let dynamic = tree.map_get(tree.root(), "dynamic").unwrap();
        assert_eq!(tree.array_items(dynamic).unwrap().len(), 3);
        assert_eq!(field_text(tree, entry(tree, "dynamic", 0), "name"), "first");
        assert_eq!(
            field_text(tree, entry(tree, "dynamic", 1), "name"),
            "second"
        );
        assert_eq!(field_text(tree, entry(tree, "dynamic", 2), "name"), "third");

        let counter = tree.map_get(tree.root(), "counter").unwrap();
        let page0 = tree.array_get(counter, 0).unwrap();
        assert_eq!(field_text(tree, page0, "dynamic"), "3");
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        let item = tree.array_get(status, 0).unwrap();
        let content = tree.map_get(item, "content").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(content, 0).unwrap(), "title"),
            "A"
        );
    }

    #[test]
    fn includes_load_after_the_current_file_in_queue_order() {
        let fixture = TestDir::new("include-order");
        let grandchild = fixture.write("grandchild.conf", "dynamic.1.name=grandchild\n");
        let child = fixture.write(
            "child.conf",
            &format!("dynamic.1.name=child\ninclude={}\n", grandchild.display()),
        );
        let second_initial = fixture.write("second.conf", "dynamic.1.name=second_initial\n");
        let main = fixture.write(
            "main.conf",
            &format!("include={}\ndynamic.1.name=main\n", child.display()),
        );

        let outcome = load_files([&main, &second_initial]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let names: Vec<String> = (0..4)
            .map(|index| field_text(tree, entry(tree, "dynamic", index), "name"))
            .collect();
        assert_eq!(names, vec!["main", "second_initial", "child", "grandchild"]);
        assert!(tree.map_get(tree.root(), "include").is_none());
    }

    #[test]
    fn missing_include_is_localized_and_stops_loading() {
        let fixture = TestDir::new("missing-include");
        let path = fixture.write(
            "main.conf",
            "dynamic.1.name=before\ninclude=does-not-exist.conf\ndynamic.1.source=after\n",
        );
        let outcome = load_one(&path);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::MissingInclude);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: path.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert!(event.message.contains("does-not-exist.conf"));
        let tree = &outcome.tree;
        let dynamic = entry(tree, "dynamic", 0);
        assert_eq!(field_text(tree, dynamic, "name"), "before");
        assert!(tree.map_get(dynamic, "source").is_none());
        assert!(tree.map_get(tree.root(), "include").is_none());
    }

    #[test]
    fn include_target_that_is_not_a_regular_file_is_reported() {
        let fixture = TestDir::new("directory-include");
        fs::create_dir(fixture.path().join("folder")).expect("create included directory");
        let folder = fixture.path().join("folder");
        let path = fixture.write("main.conf", &format!("include={}\n", folder.display()));
        let outcome = load_one(&path);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::InvalidIncludeTarget);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: path.to_string_lossy().into_owned(),
                line: 1,
            })
        );
        assert!(event.message.contains("not a regular file"));
        assert!(outcome
            .tree
            .map_entries(outcome.tree.root())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn include_cycle_is_reported_at_the_offending_include_line() {
        let fixture = TestDir::new("include-cycle");
        let a = fixture.path().join("a.conf");
        let b = fixture.path().join("b.conf");
        fixture.write(
            "a.conf",
            &format!("include={}\ndynamic.1.name=a\n", b.display()),
        );
        fixture.write(
            "b.conf",
            &format!("# cycle\ninclude={}\ndynamic.1.name=b\n", a.display()),
        );

        let outcome = load_one(&a);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::IncludeCycle);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: b.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert!(event.message.contains("include cycle"));
        assert_eq!(
            field_text(&outcome.tree, entry(&outcome.tree, "dynamic", 0), "name"),
            "a"
        );
        assert_eq!(
            outcome
                .tree
                .array_items(array_root(&outcome.tree, "dynamic"))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn missing_primary_file_preserves_legacy_open_error_wording() {
        let fixture = TestDir::new("missing-primary");
        let missing = fixture.path().join("missing.conf");
        let outcome = load_one(&missing);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::OpenFailed);
        assert_eq!(event.loc, None);
        let prefix = format!(
            "Error while openning configuration file \"{}\" because ",
            missing.display()
        );
        assert!(
            event.message.starts_with(&prefix),
            "unexpected message: {}",
            event.message
        );
        assert_eq!(outcome.tree, Tree::new());
    }

    #[test]
    fn malformed_lines_and_keys_are_localized() {
        let fixture = TestDir::new("malformed");
        let cases = [
            (
                "line.conf",
                "dynamic.1.name=ok\nnot a setting\n",
                LoadEventKind::MalformedLine,
                2,
            ),
            ("empty.conf", "=value\n", LoadEventKind::MalformedKey, 1),
            (
                "double-dot.conf",
                "daemon..port=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "leading-dot.conf",
                ".daemon.port=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "trailing-dot.conf",
                "daemon.port.=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "space.conf",
                "daemon. port=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "zero-index.conf",
                "dynamic.0.name=x\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "overflow-index.conf",
                "dynamic.999999999999999999999999999999.name=x\n",
                LoadEventKind::MalformedKey,
                1,
            ),
        ];

        for (name, content, expected_kind, expected_line) in cases {
            let path = fixture.write(name, content);
            let outcome = load_one(&path);
            assert_eq!(outcome.events.len(), 1, "case {}", name);
            let event = &outcome.events[0];
            assert_eq!(event.kind, expected_kind, "case {}: {:?}", name, event);
            assert_eq!(
                event.loc,
                Some(Loc {
                    file: path.to_string_lossy().into_owned(),
                    line: expected_line,
                }),
                "case {}",
                name
            );
        }
    }

    #[test]
    fn shape_conflicts_report_the_second_line() {
        let fixture = TestDir::new("shape-conflicts");
        let scalar_then_map =
            fixture.write("scalar-map.conf", "daemon.port=1\ndaemon.port.value=2\n");
        let outcome = load_one(&scalar_then_map);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::ShapeConflict);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: scalar_then_map.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert!(event.message.contains("daemon") || event.message.contains("port"));

        let array_vs_map = fixture.write(
            "array-map.conf",
            "web.status.1=scalar\nweb.status.1.title=hello\n",
        );
        let outcome = load_one(&array_vs_map);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::ShapeConflict);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: array_vs_map.to_string_lossy().into_owned(),
                line: 2,
            })
        );
    }

    #[test]
    fn falsy_scalars_can_be_replaced_by_expected_containers() {
        let fixture = TestDir::new("falsy-container");
        let path = fixture.write(
            "falsy.conf",
            "daemon.delay=0\ndaemon.delay.value=1\ndaemon.port=\ndaemon.port.number=8888\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let daemon = tree.map_get(tree.root(), "daemon").unwrap();
        let delay = tree.map_get(daemon, "delay").unwrap();
        assert_eq!(field_text(tree, delay, "value"), "1");
        let port = tree.map_get(daemon, "port").unwrap();
        assert_eq!(field_text(tree, port, "number"), "8888");
    }

    #[test]
    fn final_assignments_replace_existing_containers() {
        let fixture = TestDir::new("replace-container");
        let path = fixture.write(
            "replace.conf",
            "web.status.1.content.1.title=A\nweb.status.1.content=hello\nweb.status.1=scalar\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        let item = tree.array_get(status, 0).unwrap();
        let scalar = tree.scalar_text(item).unwrap().to_string();
        assert_eq!(scalar, "scalar");
    }

    #[test]
    fn keeps_gaps_for_unmapped_web_page_indices() {
        let fixture = TestDir::new("sparse-page");
        let path = fixture.write("sparse.conf", "web.status.3.title=Third\n");
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        let items = tree.array_items(status).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], None);
        assert_eq!(items[1], None);
        assert_eq!(
            field_text(tree, tree.array_get(status, 2).unwrap(), "title"),
            "Third"
        );
    }

    #[test]
    fn remaps_web_statistics_content_independently_from_status_pages() {
        let fixture = TestDir::new("statistics-content");
        let first = fixture.write(
            "first.conf",
            "web.statistics.2.content.5.title=First\ndynamic.1.name=load\n",
        );
        let second = fixture.write(
            "second.conf",
            "web.statistics.2.content.5.title=Second\nweb.status.1.content.5.title=Status\n",
        );
        let outcome = load_files([&first, &second]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let statistics = tree.map_get(web, "statistics").unwrap();
        let page = tree.array_get(statistics, 1).unwrap();
        let content = tree.map_get(page, "content").unwrap();
        assert_eq!(tree.array_items(content).unwrap().len(), 2);
        assert_eq!(
            field_text(tree, tree.array_get(content, 0).unwrap(), "title"),
            "First"
        );
        assert_eq!(
            field_text(tree, tree.array_get(content, 1).unwrap(), "title"),
            "Second"
        );

        let status = tree.map_get(web, "status").unwrap();
        let status_page = tree.array_get(status, 0).unwrap();
        let status_content = tree.map_get(status_page, "content").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(status_content, 0).unwrap(), "title"),
            "Status"
        );

        let counter = tree.map_get(tree.root(), "counter").unwrap();
        let statistics_counter = tree.array_get(counter, 2).unwrap();
        assert_eq!(field_text(tree, statistics_counter, "statistics"), "2");
        assert!(tree.array_get(statistics_counter, 1).is_none());
    }

    #[test]
    fn numeric_looking_values_stay_text_scalars() {
        let fixture = TestDir::new("text-numbers");
        let path = fixture.write(
            "numbers.conf",
            "dynamic.1.interval=10\ndynamic.1.default=0\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let entry = entry(tree, "dynamic", 0);
        for field in ["interval", "default"] {
            let id = tree.map_get(entry, field).unwrap();
            assert_eq!(tree.scalar(id).unwrap().display, ScalarDisplay::Text);
        }
        assert_eq!(field_text(tree, entry, "default"), "0");
    }

    #[test]
    fn shipped_configuration_templates_load_without_structural_errors() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let source_root = manifest_dir.join("../../src/etc/rpimonitor");
        let fixture = TestDir::new("shipped");
        let local_root = fixture.path().to_path_buf();

        let mut sources = Vec::new();
        sources.push(PathBuf::from("daemon.conf"));
        for entry in fs::read_dir(source_root.join("template")).expect("read templates") {
            let entry = entry.expect("read template entry");
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) == Some("conf") {
                sources.push(PathBuf::from("template").join(entry.file_name()));
            }
        }
        assert!(!sources.is_empty());

        for relative in &sources {
            let content = fs::read_to_string(source_root.join(relative)).expect("read template");
            let rewritten = content.replace(
                "include=/etc/rpimonitor/",
                &format!("include={}/", local_root.display()),
            );
            fixture.write(relative.to_str().expect("UTF-8 template path"), &rewritten);
        }

        for relative in &sources {
            let path = local_root.join(relative);
            let outcome = load_one(&path);
            assert!(
                outcome.is_ok(),
                "shipped template {} failed to load: {:?}",
                relative.display(),
                outcome.events
            );
        }
    }

    #[test]
    fn whitespace_only_lines_are_treated_as_blank() {
        let fixture = TestDir::new("whitespace-lines");
        let path = fixture.write("whitespace.conf", "   \n\t\ndynamic.1.name=load\n");
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        assert_eq!(
            field_text(&outcome.tree, entry(&outcome.tree, "dynamic", 0), "name"),
            "load"
        );
    }

    #[test]
    fn empty_files_produce_an_empty_tree() {
        let fixture = TestDir::new("empty");
        let path = fixture.write("empty.conf", "");
        let outcome = load_one(&path);
        assert!(outcome.is_ok());
        let tree = &outcome.tree;
        assert!(tree.map_entries(tree.root()).unwrap().is_empty());
    }

    #[test]
    fn slot_class_rejects_invalid_node_ids() {
        let tree = Tree::new();
        assert_eq!(slot_class(&tree, 42), Err(TreeError::InvalidNode(42)));
    }
}
