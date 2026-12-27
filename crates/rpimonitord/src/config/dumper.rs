use serde_json::{Map, Value};

use super::tree::{NodeId, NodeView, Tree};

#[derive(Debug, thiserror::Error)]
pub enum DumperError {
    #[error("failed to serialize configuration tree: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// Render a configuration tree as pretty-printed JSON.
///
/// The function is pure: it performs no I/O and leaves the tree unchanged.
/// Scalars are rendered as JSON strings, `undef` and sparse array holes as
/// `null`, and shared nodes are expanded at each occurrence.
pub fn render(tree: &Tree) -> Result<String, DumperError> {
    let value = to_value(tree, tree.root());
    let mut output = serde_json::to_string_pretty(&value)?;
    output.push('\n');
    Ok(output)
}

fn to_value(tree: &Tree, id: NodeId) -> Value {
    // Invariant: `id` is the root or a child read from a valid node of
    // `tree`, so its view always exists.
    let Some(view) = tree.view(id) else {
        unreachable!("configuration node {id} must exist in the rendered tree");
    };
    match view {
        NodeView::Map(entries) => {
            let mut map = Map::with_capacity(entries.len());
            for (key, child) in entries {
                map.insert(key.clone(), to_value(tree, *child));
            }
            Value::Object(map)
        }
        NodeView::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| match item {
                    Some(child) => to_value(tree, *child),
                    None => Value::Null,
                })
                .collect(),
        ),
        NodeView::Scalar(scalar) => Value::String(scalar.text.to_string()),
        NodeView::Undef => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::ScalarDisplay;

    #[test]
    fn renders_ordered_maps_as_json() {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = tree.alloc_map(None);
        let port = tree.alloc_scalar("8888", ScalarDisplay::Number, None);
        let user = tree.alloc_scalar("pi", ScalarDisplay::Text, None);
        tree.map_insert(daemon, "port", port).unwrap();
        tree.map_insert(daemon, "user", user).unwrap();
        tree.map_insert(root, "daemon", daemon).unwrap();

        let expected = r#"{
  "daemon": {
    "port": "8888",
    "user": "pi"
  }
}
"#;
        assert_eq!(render(&tree).unwrap(), expected);
    }

    #[test]
    fn renders_arrays_sparse_holes_undef_empty_collections_and_scalars_as_strings() {
        let mut tree = Tree::new();
        let root = tree.root();
        let list = tree.alloc_array(None);
        let entry = tree.alloc_map(None);
        let name = tree.alloc_scalar("load", ScalarDisplay::Text, None);
        tree.map_insert(entry, "name", name).unwrap();
        let text_zero = tree.alloc_scalar("0", ScalarDisplay::Text, None);
        let number = tree.alloc_scalar("42", ScalarDisplay::Number, None);
        tree.array_set(list, 0, entry).unwrap();
        tree.array_set(list, 2, text_zero).unwrap();
        tree.array_set(list, 4, number).unwrap();
        let empty_map = tree.alloc_map(None);
        let empty_list = tree.alloc_array(None);
        let undef_value = tree.alloc_undef(None);
        let text_number = tree.alloc_scalar("42", ScalarDisplay::Text, None);
        let number = tree.alloc_scalar("42", ScalarDisplay::Number, None);
        tree.map_insert(root, "list", list).unwrap();
        tree.map_insert(root, "empty_map", empty_map).unwrap();
        tree.map_insert(root, "empty_list", empty_list).unwrap();
        tree.map_insert(root, "undef_value", undef_value).unwrap();
        tree.map_insert(root, "text_number", text_number).unwrap();
        tree.map_insert(root, "number", number).unwrap();

        let expected = r#"{
  "list": [
    {
      "name": "load"
    },
    null,
    "0",
    null,
    "42"
  ],
  "empty_map": {},
  "empty_list": [],
  "undef_value": null,
  "text_number": "42",
  "number": "42"
}
"#;
        assert_eq!(render(&tree).unwrap(), expected);
    }

    #[test]
    fn escapes_json_strings_in_keys_and_values() {
        let mut tree = Tree::new();
        let root = tree.root();
        let value = tree.alloc_scalar("x'y\\z=# still comment", ScalarDisplay::Text, None);
        tree.map_insert(root, "a'b\\c", value).unwrap();

        let expected = r#"{
  "a'b\\c": "x'y\\z=# still comment"
}
"#;
        assert_eq!(render(&tree).unwrap(), expected);
    }

    #[test]
    fn renders_an_empty_configuration_as_an_empty_object() {
        let tree = Tree::new();
        assert_eq!(render(&tree).unwrap(), "{}\n");
    }

    #[test]
    fn expands_shared_rrd_entries_at_each_occurrence() {
        let mut tree = Tree::new();
        let root = tree.root();
        let static_entries = tree.alloc_array(None);
        let static_entry = tree.alloc_map(None);
        let static_name = tree.alloc_scalar("static_metric", ScalarDisplay::Text, None);
        let static_rrd = tree.alloc_scalar("GAUGE", ScalarDisplay::Text, None);
        tree.map_insert(static_entry, "name", static_name).unwrap();
        tree.map_insert(static_entry, "rrd", static_rrd).unwrap();
        tree.array_set(static_entries, 0, static_entry).unwrap();

        let dynamic_entries = tree.alloc_array(None);
        let dynamic_entry = tree.alloc_map(None);
        let dynamic_name = tree.alloc_scalar("dynamic_metric", ScalarDisplay::Text, None);
        let dynamic_rrd = tree.alloc_scalar("COUNTER", ScalarDisplay::Text, None);
        tree.map_insert(dynamic_entry, "name", dynamic_name)
            .unwrap();
        tree.map_insert(dynamic_entry, "rrd", dynamic_rrd).unwrap();
        tree.array_set(dynamic_entries, 0, dynamic_entry).unwrap();

        let rrd_entries = tree.alloc_array(None);
        tree.array_set(rrd_entries, 0, static_entry).unwrap();
        tree.array_set(rrd_entries, 1, dynamic_entry).unwrap();

        tree.map_insert(root, "static", static_entries).unwrap();
        tree.map_insert(root, "dynamic", dynamic_entries).unwrap();
        tree.map_insert(root, "rrd", rrd_entries).unwrap();

        let expected = r#"{
  "static": [
    {
      "name": "static_metric",
      "rrd": "GAUGE"
    }
  ],
  "dynamic": [
    {
      "name": "dynamic_metric",
      "rrd": "COUNTER"
    }
  ],
  "rrd": [
    {
      "name": "static_metric",
      "rrd": "GAUGE"
    },
    {
      "name": "dynamic_metric",
      "rrd": "COUNTER"
    }
  ]
}
"#;
        assert_eq!(render(&tree).unwrap(), expected);
    }

    #[test]
    fn expands_shared_nodes_at_each_occurrence() {
        let mut tree = Tree::new();
        let root = tree.root();
        let first = tree.alloc_map(None);
        let deep = tree.alloc_array(None);
        let shared = tree.alloc_map(None);
        let value = tree.alloc_scalar("x", ScalarDisplay::Text, None);
        tree.map_insert(shared, "value", value).unwrap();
        tree.array_set(deep, 0, shared).unwrap();
        tree.map_insert(first, "deep", deep).unwrap();
        let later = tree.alloc_array(None);
        tree.array_set(later, 0, shared).unwrap();
        tree.array_set(later, 1, shared).unwrap();
        tree.map_insert(root, "first'key", first).unwrap();
        tree.map_insert(root, "later", later).unwrap();

        let expected = r#"{
  "first'key": {
    "deep": [
      {
        "value": "x"
      }
    ]
  },
  "later": [
    {
      "value": "x"
    },
    {
      "value": "x"
    }
  ]
}
"#;
        assert_eq!(render(&tree).unwrap(), expected);
    }

    #[test]
    fn render_is_pure_and_reusable() {
        let mut tree = Tree::new();
        let root = tree.root();
        let value = tree.alloc_scalar("value", ScalarDisplay::Text, None);
        tree.map_insert(root, "key", value).unwrap();
        let before = tree.clone();

        let first = render(&tree).unwrap();
        let second = render(&tree).unwrap();

        assert_eq!(first, second);
        assert_eq!(tree, before);
    }
}
