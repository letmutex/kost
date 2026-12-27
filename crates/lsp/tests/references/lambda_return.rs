use lsp::features::find_references;
use lsp::indexer::WorkspaceIndex;
use tower_lsp::lsp_types::{Position, Url};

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
