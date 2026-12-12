use lsp::indexer::WorkspaceIndex;
use lsp::inference::{KotlinType, infer_variable_type};
use tower_lsp::lsp_types::{Position, Url};

fn infer_initializer(expression: &str) -> Option<KotlinType> {
    let mut index = WorkspaceIndex::new();
    let url = Url::parse("file:///project/Expressions.kt").unwrap();
    let code = format!(
        r#"package sample
class Box<out T>(val value: T)
class Token {{
    operator fun plus(other: String): Token = this
    operator fun rangeTo(other: Token): Token = this
    fun <T> second(flag: Boolean, item: T): T = item
}}
fun <T> second(flag: Boolean, item: T): T = item
fun String?.label(): Int = 0
val String?.labelSize: Int get() = 0
fun probe(flag: Boolean, a: Box<String>, b: Box<String?>, token: Token, s: String?) {{
    val result = {expression}
}}
"#
    );
    index.index_source(url.clone(), &code);
    infer_variable_type(&index, &url, "result", Position::new(11, 8), &code, None)
}

#[test]
fn comparison_argument_preserves_following_generic_binding() {
    for expression in [
        r#"second(1 < 2, "abc")"#,
        r#"token.second(1 < 2, "abc")"#,
        r#"second(flag = 1 < 2, item = "a,b")"#,
    ] {
        assert_eq!(
            infer_initializer(expression),
            Some(KotlinType::STRING),
            "{expression}"
        );
    }
}

#[test]
fn nullable_extension_return_is_lifted_only_for_safe_access() {
    for expression in ["s.label()", "s.labelSize"] {
        assert_eq!(
            infer_initializer(expression),
            Some(KotlinType::INT),
            "{expression}"
        );
    }
    for expression in ["s?.label()", "s?.labelSize"] {
        assert_eq!(
            infer_initializer(expression),
            Some(KotlinType::INT.make_nullable()),
            "{expression}"
        );
    }
}

#[test]
fn string_argument_preserves_overloaded_plus_return() {
    assert_eq!(
        infer_initializer(r#"token + "x""#),
        Some(KotlinType::simple_class("sample.Token"))
    );
}

#[test]
fn custom_range_uses_range_to_return() {
    assert_eq!(
        infer_initializer("token..token"),
        Some(KotlinType::simple_class("sample.Token"))
    );
}

#[test]
fn when_null_branch_excludes_null_from_else() {
    assert_eq!(
        infer_initializer(r#"when (val value = s) { null -> "x"; else -> value }"#),
        Some(KotlinType::STRING)
    );
    assert_eq!(
        infer_initializer(r#"when (s) { null -> null; else -> s }"#),
        Some(KotlinType::STRING.make_nullable())
    );
    assert_eq!(
        infer_initializer(r#"when (s) { null -> "x"; else -> s }"#),
        Some(KotlinType::STRING)
    );
}

#[test]
fn covariant_branch_join_preserves_nullable_argument() {
    for expression in ["if (flag) a else b", "if (flag) b else a"] {
        assert_eq!(
            infer_initializer(expression),
            Some(KotlinType::parse("sample.Box<String?>").unwrap()),
            "{expression}"
        );
    }
}

#[test]
fn integer_width_follows_magnitude_and_suffix() {
    for expression in ["2147483648", "0xFFFF_FFFF", "2_147_483_648"] {
        assert_eq!(
            infer_initializer(expression),
            Some(KotlinType::LONG),
            "{expression}"
        );
    }
    assert_eq!(infer_initializer("4294967296u"), Some(KotlinType::ULONG));
    assert_eq!(infer_initializer("4294967295u"), Some(KotlinType::UINT));
    assert_eq!(infer_initializer("1uL"), Some(KotlinType::ULONG));
    assert_eq!(
        infer_initializer("0b10000000000000000000000000000000"),
        Some(KotlinType::LONG)
    );
    assert_eq!(infer_initializer("2147483647"), Some(KotlinType::INT));
    assert_eq!(infer_initializer("-2147483648"), Some(KotlinType::INT));
}

#[test]
fn unsigned_arithmetic_preserves_operand_width() {
    assert_eq!(infer_initializer("1u + 2u"), Some(KotlinType::UINT));
    assert_eq!(infer_initializer("1uL * 2u"), Some(KotlinType::ULONG));
}
