use lsp::indexer::WorkspaceIndex;
use lsp::inference::{KotlinType, infer_expression_type, infer_variable_type};
use tower_lsp::lsp_types::{Position, Url};

#[test]
fn infer_indexed_access_and_invoke_operator_return_types() {
    let mut index = WorkspaceIndex::new();
    let other_ctx_url = Url::parse("file:///project/ExternalContext.kt").unwrap();
    let other_ctx_code = r#"
package org.apache.velocity.context

interface Context {
    fun get(arg1: String): Any
}
"#;
    let stdlib_ctx_url = Url::parse("file:///project/KotlinContext.kt").unwrap();
    let stdlib_ctx_code = r#"
package kotlin

inline fun <A, R> context(with: A, block: (A) -> R): R = TODO()
"#;
    let url = Url::parse("file:///project/OperatorContext.kt").unwrap();
    let code = r#"
interface Context {
    operator fun get(key: Any?): Int
    operator fun invoke(): Int
}

fun main() {
    val context: Context = TODO()
    val element = context["KEY"]
    val result = context()
}
"#;
    index.index_source(other_ctx_url, other_ctx_code);
    index.index_source(stdlib_ctx_url, stdlib_ctx_code);
    index.index_source(url.clone(), code);

    let element_type =
        infer_variable_type(&index, &url, "element", Position::new(8, 8), code, None);
    let result_type = infer_variable_type(&index, &url, "result", Position::new(9, 8), code, None);
    assert_eq!(
        (element_type, result_type),
        (Some(KotlinType::INT), Some(KotlinType::INT))
    );
}

#[test]
fn infer_generic_overloaded_and_extension_get_and_invoke_operators() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/OperatorAdvanced.kt").unwrap();
    let code = r#"
package com.example.op

interface Key<T>
class Store {
    operator fun <T> get(key: Key<T>): T = TODO()
    operator fun get(index: Int): String = ""
    operator fun get(row: Int, col: Int): Double = 0.0
    operator fun <R> invoke(): R = TODO()
}

class Box<T>(val value: T)
operator fun <T> Box<T>.get(index: Int): T = value

class Tag
operator fun Tag?.invoke(): String = ""

fun main(store: Store, nullableStore: Store?, key: Key<Long>, box: Box<Char>, tag: Tag?) {
    val byKey = store[key]
    val byIndex = store[0]
    val byGrid = store[1, 2]
    val explicit = store<Boolean>()
    val extElement = box[0]
    val nullableExt = tag()
    val badGet = nullableStore[0]
    val badInvoke = nullableStore<Boolean>()
}
"#;
    index.index_source(url.clone(), code);

    let by_key = infer_variable_type(&index, &url, "byKey", Position::new(18, 8), code, None);
    assert_eq!(by_key, Some(KotlinType::LONG));
    let by_index = infer_variable_type(&index, &url, "byIndex", Position::new(19, 8), code, None);
    assert_eq!(by_index, Some(KotlinType::STRING));
    let by_grid = infer_variable_type(&index, &url, "byGrid", Position::new(20, 8), code, None);
    assert_eq!(by_grid, Some(KotlinType::DOUBLE));
    let explicit = infer_variable_type(&index, &url, "explicit", Position::new(21, 8), code, None);
    assert_eq!(explicit, Some(KotlinType::BOOLEAN));
    let ext_el = infer_variable_type(&index, &url, "extElement", Position::new(22, 8), code, None);
    assert_eq!(ext_el, Some(KotlinType::CHAR));
    let null_ext = infer_variable_type(
        &index,
        &url,
        "nullableExt",
        Position::new(23, 8),
        code,
        None,
    );
    assert_eq!(null_ext, Some(KotlinType::STRING));
    let bad_get = infer_variable_type(&index, &url, "badGet", Position::new(24, 8), code, None);
    assert_eq!(bad_get, None);
    let bad_call = infer_variable_type(&index, &url, "badInvoke", Position::new(25, 8), code, None);
    assert_eq!(bad_call, None);
}

#[test]
fn infer_property_chained_function_and_lambda_invoke_operators() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/OperatorInvokeForms.kt").unwrap();
    let code = r#"
package com.example.inv

interface Action {
    operator fun invoke(): Int
}

interface Table {
    operator fun get(key: String): Action
}

class Holder(val action: Action)

interface Runner {
    operator fun <R> invoke(block: () -> R): R
}

fun getAction(): Action = TODO()

fun main(
    holder: Holder,
    nullableHolder: Holder?,
    table: Table,
    runner: Runner,
    callback: () -> String,
    nullableCallback: (() -> String)?,
) {
    val fromProp = holder.action()
    val safeProp = nullableHolder?.action()
    val fromIndex = table["run"]()
    val chained = getAction()()
    val fromFn = callback()
    val safeFn = nullableCallback?.invoke()
    val badFn = nullableCallback()
    val fromLambda = runner { 42 }
}
"#;
    index.index_source(url.clone(), code);

    let from_prop = infer_variable_type(&index, &url, "fromProp", Position::new(27, 8), code, None);
    assert_eq!(from_prop, Some(KotlinType::INT));
    let safe_prop = infer_variable_type(&index, &url, "safeProp", Position::new(28, 8), code, None);
    assert_eq!(safe_prop, Some(KotlinType::INT.nullable()));
    let indexed = infer_variable_type(&index, &url, "fromIndex", Position::new(29, 8), code, None);
    assert_eq!(indexed, Some(KotlinType::INT));
    let chained = infer_variable_type(&index, &url, "chained", Position::new(30, 8), code, None);
    assert_eq!(chained, Some(KotlinType::INT));
    let from_fn = infer_variable_type(&index, &url, "fromFn", Position::new(31, 8), code, None);
    assert_eq!(from_fn, Some(KotlinType::STRING));
    let safe_fn = infer_variable_type(&index, &url, "safeFn", Position::new(32, 8), code, None);
    assert_eq!(safe_fn, Some(KotlinType::STRING.nullable()));
    let bad_fn = infer_variable_type(&index, &url, "badFn", Position::new(33, 8), code, None);
    assert_eq!(bad_fn, None);
    let lambda = infer_variable_type(&index, &url, "fromLambda", Position::new(34, 8), code, None);
    assert_eq!(lambda, Some(KotlinType::INT));
    let expr_ty = infer_expression_type(
        &index,
        &url,
        "table[\"run\"]",
        Position::new(29, 22),
        code,
        None,
    );
    assert_eq!(
        expr_ty,
        Some(KotlinType::simple_class("com.example.inv.Action"))
    );
}

#[test]
fn infer_higher_order_invoke_and_edge_case_operators() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/OperatorEdgeCases.kt").unwrap();
    let code = r#"
package com.example.edge

interface Runner {
    operator fun <R> invoke(block: (Int) -> R): R
}
class Text(val length: Int)
operator fun <R> Runner?.invoke(block: (Text) -> R): R = TODO()
fun <T> makeRunner(): Runner = TODO()

interface AnyInvoker {
    operator fun invoke(): String
    operator fun invoke(arg: Any): Int
}

fun expectedLeak(): () -> Unit = ({ { 42 } })()

fun main(nullableRunner: Runner?, invoker: AnyInvoker, callback: () -> String) {
    val fromGen = makeRunner<String>()({ 42 })
    val fromNull = nullableRunner { it.length }
    val fromAny = invoker { 42 }
    val nonCall = callback.invoke
}
"#;
    index.index_source(url.clone(), code);

    let from_gen = infer_variable_type(&index, &url, "fromGen", Position::new(18, 8), code, None);
    assert_eq!(from_gen, Some(KotlinType::INT));
    let from_null = infer_variable_type(&index, &url, "fromNull", Position::new(19, 8), code, None);
    assert_eq!(from_null, Some(KotlinType::INT));
    let from_any = infer_variable_type(&index, &url, "fromAny", Position::new(20, 8), code, None);
    assert_eq!(from_any, Some(KotlinType::INT));
    let non_call = infer_variable_type(&index, &url, "nonCall", Position::new(21, 8), code, None);
    assert_eq!(non_call, None);
    let leak_expr = infer_expression_type(
        &index,
        &url,
        "({ { 42 } })()",
        Position::new(15, 34),
        code,
        None,
    );
    assert_eq!(
        leak_expr,
        Some(KotlinType::function(None, vec![], KotlinType::INT, false))
    );
}

#[test]
fn infer_qualified_container_and_top_level_invoke_not_shadowed_by_external_symbols() {
    let mut index = WorkspaceIndex::new();
    let other_ctx_url = Url::parse("file:///project/VelocityContext.kt").unwrap();
    let other_ctx_code = r#"
package org.apache.velocity.context

interface Context {
    fun get(arg1: String): Any
}
"#;
    let stdlib_ctx_url = Url::parse("file:///project/StdlibContext.kt").unwrap();
    let stdlib_ctx_code = r#"
package kotlin

inline fun <A, R> context(with: A, block: (A) -> R): R = TODO()
"#;
    let url = Url::parse("file:///project/AppContext.kt").unwrap();
    let code = r#"
package com.example.app

interface Context {
    operator fun get(key: Any?): Int
    operator fun invoke(): Int
}

val context: Context = TODO()
fun helper(): String = ""

fun main() {
    val element = context["KEY"]
    val result = context()
    val helper = 123
    val fromFn = helper()
}
"#;
    index.index_source(other_ctx_url, other_ctx_code);
    index.index_source(stdlib_ctx_url, stdlib_ctx_code);
    index.index_source(url.clone(), code);

    let element_type =
        infer_variable_type(&index, &url, "element", Position::new(12, 8), code, None);
    assert_eq!(element_type, Some(KotlinType::INT));
    let result_type = infer_variable_type(&index, &url, "result", Position::new(13, 8), code, None);
    assert_eq!(result_type, Some(KotlinType::INT));
    let from_fn = infer_variable_type(&index, &url, "fromFn", Position::new(15, 8), code, None);
    assert_eq!(from_fn, Some(KotlinType::STRING));
}

#[test]
fn infer_indexed_access_with_companion_key_type_argument() {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/CompanionKeyGet.kt").unwrap();
    let code = r#"
package com.example.companion

interface Context {
    interface Key<E : Element>
    interface Element : Context
    operator fun <E : Element> get(key: Key<E>): E?
}

interface Job : Context.Element {
    companion object Key : Context.Key<Job>
}

interface Dispatcher : Context.Element {
    companion object Key : Context.Key<Dispatcher>
}

fun main(context: Context) {
    val job = context[Job]
    val dispatcher = context[Dispatcher]
}
"#;
    index.index_source(url.clone(), code);

    let job = infer_variable_type(&index, &url, "job", Position::new(18, 8), code, None);
    assert_eq!(
        job,
        Some(KotlinType::simple_class("com.example.companion.Job").nullable())
    );
    let dispatcher =
        infer_variable_type(&index, &url, "dispatcher", Position::new(19, 8), code, None);
    assert_eq!(
        dispatcher,
        Some(KotlinType::simple_class("com.example.companion.Dispatcher").nullable())
    );
}
