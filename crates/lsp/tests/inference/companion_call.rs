use lsp::indexer::WorkspaceIndex;
use lsp::inference::infer_variable_type;
use lsp::inference::types::KotlinType;
use tower_lsp::lsp_types::{Position, Url};

#[test]
fn companion_factory_method_call() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/CompanionFactory.kt").unwrap();
    let code = r#"
package test.companion

class Service {
    companion object {
        fun create(): Service = TODO()
    }
}

fun test() {
    val service = Service.create()
}
"#;
    index.index_source(url.clone(), code);

    let pos = Position::new(10, 8);
    let inferred = infer_variable_type(&index, &url, "service", pos, code, None);
    assert_eq!(
        inferred,
        Some(KotlinType::simple_class("test.companion.Service"))
    );
}

#[test]
fn non_companion_nested_object_not_resolved_on_outer_class() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/NestedObject.kt").unwrap();
    let code = r#"
package test.companion

class Outer {
    object Helpers {
        fun util(): Int = 1
    }
    companion object Factory {
        fun build(): Outer = TODO()
    }
}

fun test() {
    val bad = Outer.util()
    val good = Outer.build()
    val x = 1
}
"#;
    index.index_source(url.clone(), code);

    let pos = Position::new(15, 4);
    assert_eq!(
        infer_variable_type(&index, &url, "bad", pos, code, None),
        None
    );
    assert_eq!(
        infer_variable_type(&index, &url, "good", pos, code, None),
        Some(KotlinType::simple_class("test.companion.Outer"))
    );
}

#[test]
fn infer_type_value_expression_resolves_companion_object_type() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/CompanionValue.kt").unwrap();
    let code = r#"
package com.example.companion

class Plain

class Config {
    companion object {
        val id: Int = 1
    }
}

interface Job {
    companion object Key
}

fun main(instance: Config) {
    val configObj = Config
    val configId = configObj.id
    val jobKeyObj = Job
    val alias = instance
    val plain = Plain
}
"#;
    index.index_source(url.clone(), code);

    let config_obj =
        infer_variable_type(&index, &url, "configObj", Position::new(16, 8), code, None);
    assert_eq!(
        config_obj,
        Some(KotlinType::simple_class(
            "com.example.companion.Config.Companion"
        ))
    );
    let config_id = infer_variable_type(&index, &url, "configId", Position::new(17, 8), code, None);
    assert_eq!(config_id, Some(KotlinType::INT));
    let job_key_obj =
        infer_variable_type(&index, &url, "jobKeyObj", Position::new(18, 8), code, None);
    assert_eq!(
        job_key_obj,
        Some(KotlinType::simple_class("com.example.companion.Job.Key"))
    );
    let alias = infer_variable_type(&index, &url, "alias", Position::new(19, 8), code, None);
    assert_eq!(
        alias,
        Some(KotlinType::simple_class("com.example.companion.Config"))
    );
    let plain = infer_variable_type(&index, &url, "plain", Position::new(20, 8), code, None);
    assert_eq!(
        plain,
        Some(KotlinType::simple_class("com.example.companion.Plain"))
    );
}

#[test]
fn infer_nested_companion_promotion_and_supertype_qualification() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/NestedCompanion.kt").unwrap();
    let code = r#"
package com.example.companion

interface Base<T>
class Handler : Base<() -> Int> {
    fun get(): () -> Int = TODO()
}

interface Context {
    interface Key<E : Element>
    interface Element : Context
    interface Sub : Element
    operator fun <E : Element> get(key: Key<E>): E?
}

object Outer {
    interface Job : Context.Sub {
        companion object Key : Context.Key<Job>
    }
}

class Holder(val config: Config)
class Config {
    companion object
}

fun main(ctx: Context, holder: Holder) {
    val nestedKey = Outer.Job
    val nestedJob = ctx[Outer.Job]
    val fromProp = holder.config
}
"#;
    index.index_source(url.clone(), code);

    let nested_key =
        infer_variable_type(&index, &url, "nestedKey", Position::new(27, 8), code, None);
    assert_eq!(
        nested_key,
        Some(KotlinType::simple_class(
            "com.example.companion.Outer.Job.Key"
        ))
    );
    let nested_job =
        infer_variable_type(&index, &url, "nestedJob", Position::new(28, 8), code, None);
    assert_eq!(
        nested_job,
        Some(KotlinType::simple_class("com.example.companion.Outer.Job").nullable())
    );
    let from_prop = infer_variable_type(&index, &url, "fromProp", Position::new(29, 8), code, None);
    assert_eq!(
        from_prop,
        Some(KotlinType::simple_class("com.example.companion.Config"))
    );

    let handler_supers = index.get_all_supertypes("com.example.companion.Handler");
    assert!(
        handler_supers.contains(&"com.example.companion.Base<() -> Int>".to_string()),
        "Expected intact function type arg in supertype, got: {:?}",
        handler_supers
    );
    let sub_supers = index.get_all_supertypes("com.example.companion.Context.Sub");
    assert!(
        sub_supers.contains(&"com.example.companion.Context.Element".to_string()),
        "Expected sibling nested supertype Context.Element, got: {:?}",
        sub_supers
    );
}

#[test]
fn infer_invoke_scope_isolation_with_unrelated_method_and_local_function() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/InvokeScopeIsolation.kt").unwrap();
    let code = r#"
package com.example.companion

interface Context {
    operator fun invoke(): Int
}

class Other {
    fun context(): String = ""
}

val context: Context = TODO()
val helper: Context = TODO()

fun main() {
    fun helper(): String = ""
    val topInvoke = context()
    val localFn = helper()
}
"#;
    index.index_source(url.clone(), code);

    let top_invoke =
        infer_variable_type(&index, &url, "topInvoke", Position::new(16, 8), code, None);
    assert_eq!(top_invoke, Some(KotlinType::INT));
    let local_fn = infer_variable_type(&index, &url, "localFn", Position::new(17, 8), code, None);
    assert_eq!(local_fn, Some(KotlinType::STRING));
}
