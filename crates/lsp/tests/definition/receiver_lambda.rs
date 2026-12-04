use lsp::features::definition::find_definition;
use lsp::indexer::WorkspaceIndex;
use tower_lsp::lsp_types::{Position, Url};

#[test]
fn definition_implicit_lambda_receiver_member_shadows_enclosing_class_member() {
    let mut index = WorkspaceIndex::new();
    let platform_runner_url = Url::parse("file:///project/PlatformRunner.kt").unwrap();
    let platform_runner_code = r#"package com.example

interface PlatformRunner {
    fun runCode(
        code: String,
        onStdout: (String) -> Unit,
        onStderr: (String) -> Unit,
    )
}

class PlatformRunnerImpl : PlatformRunner {
    override fun runCode(
        code: String,
        onStdout: (String) -> Unit,
        onStderr: (String) -> Unit,
    ) {
        runInternal()
    }

    private fun runInternal() {
        withNativeRunner {
            val code = ""
            val timeout = 1_000L
            val result = runCode<Any?>(code, timeout)
        }
    }
}
"#;

    let code_runner_url = Url::parse("file:///project/CodeRunner.kt").unwrap();
    let code_runner_code = r#"package com.example

interface CodeRunner {
    fun <T> runCode(code: String, timeout: Long): T
}

fun withNativeRunner(block: CodeRunner.() -> Unit): Nothing = TODO()
"#;

    index.index_source(platform_runner_url.clone(), platform_runner_code);
    index.index_source(code_runner_url.clone(), code_runner_code);

    // Position on `runCode` in `val result = runCode<Any?>(code, timeout)` (line 23, col 25)
    let pos = Position::new(23, 25);
    let def = find_definition(
        &index,
        &platform_runner_url,
        "runCode",
        pos,
        platform_runner_code,
    )
    .expect("Definition for runCode inside receiver lambda should resolve");

    assert_eq!(
        def.uri, code_runner_url,
        "runCode<Any?>(code, timeout) inside receiver lambda should resolve to CodeRunner.runCode in CodeRunner.kt, got {:?}",
        def
    );
    assert_eq!(
        def.range.start.line, 3,
        "runCode<Any?>(code, timeout) should resolve to line 3 of CodeRunner.kt"
    );
}

#[test]
fn definition_implicit_lambda_receiver_shadows_same_signature_enclosing_member() {
    let mut index = WorkspaceIndex::new();
    let host_url = Url::parse("file:///project/Host.kt").unwrap();
    let host_code = r#"class Host {
    fun runCode(code: String, timeout: Long): String = ""

    fun execute() {
        withScope {
            runCode("x", 10L)
        }
    }
}
"#;
    let scope_url = Url::parse("file:///project/Scope.kt").unwrap();
    let scope_code = r#"interface Scope {
    fun runCode(code: String, timeout: Long): Int
}

fun withScope(block: Scope.() -> Unit) {}
"#;

    index.index_source(host_url.clone(), host_code);
    index.index_source(scope_url.clone(), scope_code);

    let pos = Position::new(5, 12);
    let def = find_definition(&index, &host_url, "runCode", pos, host_code)
        .expect("Definition for shadowed runCode inside receiver lambda should resolve");

    assert_eq!(
        def.uri, scope_url,
        "Inner lambda receiver Scope.runCode should shadow Host.runCode, got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 1);
}

#[test]
fn definition_incompatible_inner_lambda_receiver_falls_through_to_outer_member() {
    let mut index = WorkspaceIndex::new();
    let host_url = Url::parse("file:///project/HostFallback.kt").unwrap();
    let host_code = r#"package com.example

class HostFallback {
    fun runCode(code: String, timeout: Long): String = ""

    fun execute() {
        withStrictScope {
            runCode("x", 10L)
        }
    }
}
"#;
    let scope_url = Url::parse("file:///project/StrictScope.kt").unwrap();
    let scope_code = r#"package com.example

interface StrictScope {
    fun runCode(code: String, timeout: Long, retries: Int): Int
}

fun withStrictScope(block: StrictScope.() -> Unit) {}
"#;

    index.index_source(host_url.clone(), host_code);
    index.index_source(scope_url, scope_code);

    let pos = Position::new(7, 12);
    let def = find_definition(&index, &host_url, "runCode", pos, host_code)
        .expect("Definition should fall through to outer compatible runCode");

    assert_eq!(
        def.uri, host_url,
        "Incompatible 3-param StrictScope.runCode should fall through to 2-param HostFallback.runCode, got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 3);
}

#[test]
fn definition_implicit_lambda_receiver_default_parameter_shadows_outer_member() {
    let mut index = WorkspaceIndex::new();
    let host_url = Url::parse("file:///project/HostDefault.kt").unwrap();
    let host_code = r#"package com.example

class HostDefault {
    fun runCode(code: String): String = ""

    fun execute() {
        withDefaultScope {
            runCode("x")
        }
    }
}
"#;
    let scope_url = Url::parse("file:///project/DefaultScope.kt").unwrap();
    let scope_code = r#"package com.example

interface DefaultScope {
    fun runCode(code: String, timeout: Long = 1_000L): Int
}

fun withDefaultScope(block: DefaultScope.() -> Unit) {}
"#;

    index.index_source(host_url.clone(), host_code);
    index.index_source(scope_url.clone(), scope_code);

    let pos = Position::new(7, 12);
    let def = find_definition(&index, &host_url, "runCode", pos, host_code)
        .expect("Definition for runCode with defaulted parameter should resolve");

    assert_eq!(
        def.uri, scope_url,
        "DefaultScope.runCode(code, timeout = ...) satisfies 1-arg call and should shadow HostDefault.runCode, got {:?}",
        def
    );
    assert_eq!(def.range.start.line, 3);
}
