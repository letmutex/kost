use lsp::features::find_hover;
use lsp::indexer::WorkspaceIndex;
use tower_lsp::lsp_types::{HoverContents, MarkedString, Position, Url};

#[test]
fn hover_implicit_lambda_receiver_member_shadows_enclosing_class_member() {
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
    index.index_source(code_runner_url, code_runner_code);

    // Position on `runCode` in `val result = runCode<Any?>(code, timeout)` (line 23, col 25)
    let pos = Position::new(23, 25);
    let hover = find_hover(
        &index,
        &platform_runner_url,
        "runCode",
        pos,
        platform_runner_code,
    )
    .expect("Hover on runCode inside receiver lambda should resolve");

    if let HoverContents::Scalar(MarkedString::String(text)) = hover.contents {
        assert!(
            text.contains("fun <T> runCode(code: String, timeout: Long): T"),
            "Hover on runCode inside receiver lambda should show CodeRunner.runCode, got:\n{}",
            text
        );
        assert!(
            !text.contains("onStdout"),
            "Hover on runCode inside receiver lambda should not resolve to PlatformRunnerImpl.runCode, got:\n{}",
            text
        );
    } else {
        panic!("Expected scalar markdown hover contents");
    }
}

#[test]
fn hover_implicit_lambda_receiver_shadows_same_signature_enclosing_member() {
    let mut index = WorkspaceIndex::new();
    let host_url = Url::parse("file:///project/Host.kt").unwrap();
    let host_code = r#"package com.example

class Host {
    fun runCode(code: String, timeout: Long): String = ""

    fun execute() {
        withScope {
            runCode("x", 10L)
        }
    }
}
"#;
    let scope_url = Url::parse("file:///project/Scope.kt").unwrap();
    let scope_code = r#"package com.example

interface Scope {
    /** Runs code inside the inner scope. */
    fun runCode(code: String, timeout: Long): Int
}

fun withScope(block: Scope.() -> Unit) {}
"#;

    index.index_source(host_url.clone(), host_code);
    index.index_source(scope_url, scope_code);

    let pos = Position::new(7, 12);
    let hover = find_hover(&index, &host_url, "runCode", pos, host_code)
        .expect("Hover on shadowed runCode inside receiver lambda should resolve");

    if let HoverContents::Scalar(MarkedString::String(text)) = hover.contents {
        assert!(
            text.contains("fun runCode(code: String, timeout: Long): Int"),
            "Inner lambda receiver should shadow same-signature outer class member, got:\n{}",
            text
        );
        assert!(
            text.contains("Runs code inside the inner scope."),
            "Hover should include KDoc from Scope.runCode, got:\n{}",
            text
        );
    } else {
        panic!("Expected scalar markdown hover contents");
    }
}

#[test]
fn hover_incompatible_inner_lambda_receiver_falls_through_to_outer_member() {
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
    let hover = find_hover(&index, &host_url, "runCode", pos, host_code)
        .expect("Hover should fall through to outer compatible runCode");

    if let HoverContents::Scalar(MarkedString::String(text)) = hover.contents {
        assert!(
            text.contains("fun runCode(code: String, timeout: Long): String"),
            "Incompatible inner receiver overload should fall through to outer class member, got:\n{}",
            text
        );
    } else {
        panic!("Expected scalar markdown hover contents");
    }
}
