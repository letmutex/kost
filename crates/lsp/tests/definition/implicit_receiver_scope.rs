use lsp::features::definition::find_definition;
use lsp::indexer::WorkspaceIndex;
use tower_lsp::lsp_types::{Position, Url};

#[test]
fn non_companion_nested_object_member_not_resolved_as_implicit_class_member() {
    let mut index = WorkspaceIndex::new();
    let top_level_url = Url::parse("file:///project/Parser.kt").unwrap();
    let top_level_code = r#"package com.example

fun parse(s: String): Int = s.length
"#;
    let service_url = Url::parse("file:///project/Service.kt").unwrap();
    let service_code = r#"package com.example

class Service {
    object Internal {
        fun parse(s: String): String = s
    }

    fun run() {
        parse("42")
    }
}
"#;
    index.index_source(top_level_url.clone(), top_level_code);
    index.index_source(service_url.clone(), service_code);

    let pos = Position::new(8, 8);
    let def = find_definition(&index, &service_url, "parse", pos, service_code)
        .expect("Unqualified parse(\"42\") should resolve to top-level parse");

    assert_eq!(
        def.uri, top_level_url,
        "Nested object Internal.parse should not hijack unqualified call to top-level parse, got {:?}",
        def
    );
}

#[test]
fn lambda_receiver_companion_member_not_resolved_as_implicit_receiver_member() {
    let mut index = WorkspaceIndex::new();
    let scope_url = Url::parse("file:///project/CompanionScope.kt").unwrap();
    let scope_code = r#"package com.example

class CompanionScope {
    companion object {
        fun runCode(code: String): Int = 0
    }
}

fun withCompanionScope(block: CompanionScope.() -> Unit) {}
"#;
    let host_url = Url::parse("file:///project/CompanionHost.kt").unwrap();
    let host_code = r#"package com.example

class CompanionHost {
    fun runCode(code: String): String = code

    fun execute() {
        withCompanionScope {
            runCode("a")
        }
    }
}
"#;
    index.index_source(scope_url, scope_code);
    index.index_source(host_url.clone(), host_code);

    let pos = Position::new(7, 12);
    let def = find_definition(&index, &host_url, "runCode", pos, host_code)
        .expect("runCode(\"a\") should resolve to outer CompanionHost.runCode");

    assert_eq!(
        def.uri, host_url,
        "CompanionScope.Companion.runCode is not implicitly in scope inside lambda receiver, got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 3);
}

#[test]
fn function_typed_property_on_implicit_receiver_matches_by_arity() {
    let mut index = WorkspaceIndex::new();
    let scope_url = Url::parse("file:///project/EventScope.kt").unwrap();
    let scope_code = r#"package com.example

interface EventScope {
    val onEvent: (String) -> Unit
}

fun withEvents(block: EventScope.() -> Unit) {}
"#;
    let host_url = Url::parse("file:///project/EventHost.kt").unwrap();
    let host_code = r#"package com.example

class EventHost {
    fun onEvent() {}
    fun onEvent(msg: String) {}

    fun run() {
        withEvents {
            onEvent("hello")
            onEvent()
        }
    }
}
"#;
    index.index_source(scope_url.clone(), scope_code);
    index.index_source(host_url.clone(), host_code);

    let one_arg_def = find_definition(
        &index,
        &host_url,
        "onEvent",
        Position::new(8, 12),
        host_code,
    )
    .expect("onEvent(\"hello\") should resolve");
    assert_eq!(
        one_arg_def.uri, scope_url,
        "1-arg call should resolve to EventScope.onEvent: (String) -> Unit, got {:?}",
        one_arg_def
    );

    let zero_arg_def = find_definition(
        &index,
        &host_url,
        "onEvent",
        Position::new(9, 12),
        host_code,
    )
    .expect("onEvent() should resolve");
    assert_eq!(
        zero_arg_def.uri, host_url,
        "0-arg call should not be shadowed by 1-arg property EventScope.onEvent, got {:?}",
        zero_arg_def
    );
    assert_eq!(zero_arg_def.range.start.line, 3);
}

#[test]
fn non_primitive_argument_mismatch_on_inner_receiver_falls_through_to_outer_member() {
    let mut index = WorkspaceIndex::new();
    let scope_url = Url::parse("file:///project/AlphaScope.kt").unwrap();
    let scope_code = r#"package com.example

class Alpha
class Beta

interface AlphaScope {
    fun process(item: Alpha): Int
}

fun withAlphaScope(block: AlphaScope.() -> Unit) {}
"#;
    let host_url = Url::parse("file:///project/BetaHost.kt").unwrap();
    let host_code = r#"package com.example

class BetaHost {
    fun process(item: Beta): String = ""

    fun execute(b: Beta) {
        withAlphaScope {
            process(b)
        }
    }
}
"#;
    index.index_source(scope_url, scope_code);
    index.index_source(host_url.clone(), host_code);

    let def = find_definition(
        &index,
        &host_url,
        "process",
        Position::new(7, 12),
        host_code,
    )
    .expect("process(b) should resolve to compatible outer BetaHost.process(Beta)");
    assert_eq!(
        def.uri, host_url,
        "Mismatched AlphaScope.process(Alpha) should fall through to BetaHost.process(Beta), got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 3);
}

#[test]
fn unqualified_property_callable_reference_resolves_on_implicit_lambda_receiver() {
    let mut index = WorkspaceIndex::new();
    let scope_url = Url::parse("file:///project/NamedScope.kt").unwrap();
    let scope_code = r#"package com.example

interface NamedScope {
    val label: String
}

fun withNamedScope(block: NamedScope.() -> Unit) {}
"#;
    let host_url = Url::parse("file:///project/NamedHost.kt").unwrap();
    let host_code = r#"package com.example

class NamedHost {
    val label: String = ""

    fun execute() {
        withNamedScope {
            val ref = ::label
        }
    }
}
"#;
    index.index_source(scope_url.clone(), scope_code);
    index.index_source(host_url.clone(), host_code);

    let def = find_definition(&index, &host_url, "label", Position::new(7, 24), host_code)
        .expect("::label inside receiver lambda should resolve");
    assert_eq!(
        def.uri, scope_url,
        "::label should resolve to inner receiver property NamedScope.label, got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 3);
}

#[test]
fn partial_in_scope_call_not_overridden_by_unimported_global_function() {
    let mut index = WorkspaceIndex::new();
    let unrelated_url = Url::parse("file:///project/Unrelated.kt").unwrap();
    let unrelated_code = r#"package com.unrelated.other

fun helper(code: String): Unit {}
"#;
    let host_url = Url::parse("file:///project/PartialHost.kt").unwrap();
    let host_code = r#"package com.example

class PartialHost {
    private fun helper(code: String, timeout: Long): Unit {}

    fun execute() {
        helper("x")
    }
}
"#;
    index.index_source(unrelated_url, unrelated_code);
    index.index_source(host_url.clone(), host_code);

    let def = find_definition(&index, &host_url, "helper", Position::new(6, 8), host_code)
        .expect("Partial call helper(\"x\") should resolve to in-scope PartialHost.helper");
    assert_eq!(
        def.uri, host_url,
        "Unimported com.unrelated.other.helper should not override in-scope partial call, got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 3);
}
