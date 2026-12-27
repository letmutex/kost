use lsp::features::find_references;
use lsp::indexer::WorkspaceIndex;
use tower_lsp::lsp_types::{Position, Url};

#[test]
fn unit_lambda_overloads_still_check_explicit_parameters() {
    let mut index = WorkspaceIndex::new();
    let uri = Url::parse("file:///project/Actions.kt").unwrap();
    let source = r#"fun act(block: () -> Unit) {}
fun act(block: (Int, Int) -> Unit) {}
fun use() {
    act { 42 }
    act { left: Int, right: Int -> left + right }
}
"#;
    index.index_source(uri.clone(), source);

    let refs = find_references(&index, &uri, "act", Position::new(0, 4), source, false);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].range.start, Position::new(3, 4));

    let refs = find_references(&index, &uri, "act", Position::new(1, 4), source, false);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].range.start, Position::new(4, 4));
}

#[test]
fn nested_receiver_calls_prefer_the_innermost_scope() {
    let mut index = WorkspaceIndex::new();
    let uri = Url::parse("file:///project/Scopes.kt").unwrap();
    let source = r#"class Outer {
    fun finish() {}
}
class Inner {
    fun finish() {}
}
fun use(outer: Outer, inner: Inner) {
    with(outer) {
        with(inner) { finish() }
        finish()
    }
}
"#;
    index.index_source(uri.clone(), source);

    let refs = find_references(&index, &uri, "finish", Position::new(1, 8), source, false);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].range.start, Position::new(9, 8));
}

#[test]
fn member_references_resolve_through_a_forwarding_lambda_overload() {
    let mut index = WorkspaceIndex::new();
    let uri = Url::parse("file:///project/Factory.kt").unwrap();
    let source = r#"class Resource {
    fun close() {}
}
fun build() = build { }
fun build(block: () -> Unit): Resource = Resource()
fun use() {
    build { }.close()
}
"#;
    index.index_source(uri.clone(), source);

    let refs = find_references(&index, &uri, "close", Position::new(1, 8), source, false);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].range.start, Position::new(6, 14));
}

#[test]
fn recursive_lambda_return_inference_keeps_other_member_references() {
    let mut index = WorkspaceIndex::new();
    let uri = Url::parse("file:///project/Recursive.kt").unwrap();
    let source = r#"class Resource {
    fun close() {}
}
fun repeatCall(block: () -> Unit) = repeatCall { }
fun use(resource: Resource) {
    repeatCall { }.close()
    resource.close()
}
"#;
    index.index_source(uri.clone(), source);

    let refs = find_references(&index, &uri, "close", Position::new(1, 8), source, false);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].range.start, Position::new(6, 13));
}
