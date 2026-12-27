use tree_sitter::Node;

use super::chain::ChainLayout;
use super::chain_step::{ChainLink, SpineSegment};
use crate::doc::Doc;
use crate::lower::context::LowerContext;

pub type LastCallData<'a> = (Option<Node<'a>>, Option<Node<'a>>, Option<Node<'a>>);

pub fn is_receiver_on_rhs(receiver: Node<'_>) -> bool {
    let mut curr = receiver;
    while let Some(p) = curr.parent() {
        if matches!(p.kind(), "block" | "statements" | "source_file") {
            break;
        }
        if matches!(p.kind(), "property_declaration" | "assignment") {
            return true;
        }
        if p.kind() == "function_body" && p.children(&mut p.walk()).any(|c| c.kind() == "=") {
            return true;
        }
        curr = p;
    }
    matches!(
        curr.kind(),
        "property_declaration" | "assignment" | "function_body"
    )
}

pub fn format_elvis_receiver<'a>(
    receiver: Node<'a>,
    segments: Vec<SpineSegment<'a>>,
    ctx: &LowerContext<'a, '_>,
    lower_fn: &dyn Fn(Node<'a>, &LowerContext<'a, '_>) -> Doc<'a>,
) -> Option<Doc<'a>> {
    if receiver.kind() == "infix_expression" && !segments.is_empty() {
        let l = receiver.child(0)?;
        let op = receiver.child(1)?;
        let r = receiver.child(2)?;
        let left_doc = lower_fn(l, ctx);
        let op_text = ctx.node_text(&op);
        let (inner_recv, mut inner_segs) = super::chain_step::flatten_spine(r, ctx);
        inner_segs.extend(segments);
        let right_doc = super::chain::format_chain_spine(inner_recv, inner_segs, ctx, lower_fn);
        let gid = ctx.next_group_id();
        return Some(Doc::group_with_id(
            gid,
            Doc::concat(vec![
                left_doc,
                Doc::space(),
                Doc::text(op_text),
                Doc::indent_if_group_breaks(
                    gid,
                    crate::doc::IndentKind::Continuation,
                    Doc::concat(vec![Doc::Line, Doc::fits_first_line(right_doc)]),
                ),
            ]),
        ));
    }
    if receiver.kind() != "elvis_expression" || segments.is_empty() {
        return None;
    }
    let (l, r) = (receiver.child(0)?, receiver.child(2)?);
    let left_doc = lower_fn(l, ctx);
    let (inner_recv, mut inner_segs) = super::chain_step::flatten_spine(r, ctx);
    inner_segs.extend(segments);
    let right_doc = super::chain::format_chain_spine(inner_recv, inner_segs, ctx, lower_fn);
    let gid = ctx.next_group_id();
    Some(Doc::group_with_id(
        gid,
        Doc::concat(vec![
            left_doc,
            Doc::indent_if_group_breaks(
                gid,
                crate::doc::IndentKind::Continuation,
                Doc::concat(vec![Doc::Line, Doc::text("?:"), Doc::space(), right_doc]),
            ),
        ]),
    ))
}

use super::chain_step::{ChainStep, should_break_scoping_root, should_step_group_with_previous};

pub(crate) struct ChainAnalysis {
    pub(crate) multiple_calls: bool,
    pub(crate) keep_last_lambda_in_group: bool,
    pub(crate) has_comments: bool,
    pub(crate) break_scoping_root: bool,
    pub(crate) has_intermediate_lambda: bool,
    pub(crate) has_intermediate_break: bool,
    pub(crate) has_trailing_lambda: bool,
}

pub(crate) fn analyze_chain<'a>(
    steps: &[ChainStep<'a>],
    receiver: &Node<'a>,
    ctx: &LowerContext<'a, '_>,
) -> ChainAnalysis {
    let total_steps = steps.len();
    let has_comments = steps.iter().any(|s| !s.comments.is_empty());
    let is_scoping_chain = total_steps > 1
        && steps[0].lead_op.is_none()
        && steps[0]
            .call
            .as_ref()
            .is_some_and(|c| c.1.is_none() && c.2.is_some());
    let break_scoping_root = is_scoping_chain
        && steps[0].call.as_ref().is_some_and(|c| {
            c.2.as_ref()
                .is_some_and(|tl| should_break_scoping_root(receiver, tl, ctx))
        });
    let preceding = &steps[..total_steps.saturating_sub(1)];
    let trailing_lambda = steps.last().and_then(|step| step.call?.2);
    let has_trailing_lambda = trailing_lambda.is_some();
    let multiple_calls = steps
        .iter()
        .filter(|step| step.call.is_some())
        .nth(1)
        .is_some();
    let mut earlier_lambdas = preceding.iter().filter_map(|step| step.call?.2).peekable();
    let multiple_lambdas = has_trailing_lambda && earlier_lambdas.peek().is_some();
    let earlier_multiline = earlier_lambdas.any(super::chain_format::is_lambda_multiline);
    let keep_last_lambda_in_group = multiple_lambdas
        && !earlier_multiline
        && !trailing_lambda.is_some_and(super::chain_format::is_lambda_multiline);
    let has_intermediate_lambda = break_scoping_root
        || earlier_multiline
        || (multiple_lambdas
            && (ctx.style.preset != crate::options::StylePreset::Kotlinlang
                || !keep_last_lambda_in_group));
    let has_intermediate_break = has_intermediate_lambda
        || preceding.iter().any(|s| {
            !s.comments.is_empty()
                || s.call
                    .as_ref()
                    .is_some_and(|c| c.1.is_some_and(|va| ctx.node_text(&va).contains('\n')))
        });

    ChainAnalysis {
        multiple_calls,
        keep_last_lambda_in_group,
        has_comments,
        break_scoping_root,
        has_intermediate_lambda,
        has_intermediate_break,
        has_trailing_lambda,
    }
}

pub(super) fn should_prefix_continue<'a>(
    chain: &ChainLayout<'a, '_>,
    idx: usize,
    previous: ChainLink<'a>,
    current: ChainLink<'a>,
    ctx: &LowerContext<'a, '_>,
) -> bool {
    let step = &chain.steps[idx];
    let total_steps = chain.steps.len();
    let receiver = chain.receiver;
    let analysis = &chain.analysis;

    if matches!(
        receiver.kind(),
        "when_expression" | "if_expression" | "try_expression"
    ) && current.is_call
    {
        return false;
    }
    if receiver.kind() == "callable_reference" {
        return false;
    }
    if idx == 0 && step.lead_op.is_none() {
        return true;
    }
    if !step.comments.is_empty() {
        return false;
    }
    if total_steps == 1 && analysis.has_trailing_lambda && !analysis.has_intermediate_break {
        let recv_len = previous.name.map(|n| n.len()).unwrap_or(0);
        let target_len = current.name.map(|n| n.len()).unwrap_or(0);
        return recv_len + 1 + target_len + 2 <= ctx.options.max_width;
    }
    if !analysis.multiple_calls
        && analysis.has_trailing_lambda
        && !analysis.has_intermediate_break
        && !previous.is_call
    {
        return true;
    }
    if total_steps == 1
        && previous.name.is_some()
        && step
            .call
            .as_ref()
            .is_some_and(|c| c.1.is_none() && c.2.is_some())
        && current.name.is_some_and(|t| {
            let recv_len = previous.name.map(|n| n.len()).unwrap_or(0);
            recv_len + 1 + t.len() + 2 <= ctx.options.max_width
        })
    {
        return true;
    }
    if total_steps == 1 && !current.is_call && !analysis.has_comments {
        return true;
    }
    should_step_group_with_previous(idx, previous, current, ctx.options.continuation_indent)
}

pub fn format_last_call<'a>(
    chain_group: Doc<'a>,
    last_call: LastCallData<'a>,
    has_tail: bool,
    gid: crate::doc::GroupId,
    last_call_prefix_gid: Option<crate::doc::GroupId>,
    ctx: &LowerContext<'a, '_>,
    lower_fn: &dyn Fn(Node<'a>, &LowerContext<'a, '_>) -> Doc<'a>,
) -> Doc<'a> {
    let (ta, va, tl) = last_call;
    let mut result = chain_group;
    let mut va_break_gid = None;
    let ta_gid = ctx.next_group_id();
    if let Some(ta_node) = ta {
        result = Doc::concat(vec![
            result,
            Doc::group_with_id(ta_gid, lower_fn(ta_node, ctx)),
        ]);
    }
    if let Some(va_node) = va {
        let v_gid = ctx.next_group_id();
        va_break_gid = Some((va_node, v_gid));
        let mut va_doc = lower_fn(va_node, ctx);
        if ta.is_some() {
            va_doc = Doc::if_group_break(
                ta_gid,
                super::params::lower_value_arguments_multiline(va_node, ctx, lower_fn),
                va_doc,
            );
        }
        if has_tail {
            va_doc = Doc::indent_if_group_breaks(gid, crate::doc::IndentKind::Continuation, va_doc);
        } else if let Some(pgid) = last_call_prefix_gid {
            va_doc =
                Doc::indent_if_group_breaks(pgid, crate::doc::IndentKind::Continuation, va_doc);
        }
        result = Doc::concat(vec![result, Doc::group_with_id(v_gid, va_doc)]);
    }
    if let Some(tl_node) = tl {
        let mut tl_doc = lower_fn(tl_node, ctx);
        if ctx.style.indent_trailing_lambda_after_broken_args
            && let Some((va_node, va_gid)) = va_break_gid
            && !ctx.has_trailing_comma(&va_node)
        {
            tl_doc =
                Doc::indent_if_group_breaks(va_gid, crate::doc::IndentKind::Continuation, tl_doc);
        }
        tl_doc = Doc::indent_if_group_breaks(gid, crate::doc::IndentKind::Continuation, tl_doc);
        result = Doc::concat(vec![result, Doc::space(), tl_doc]);
    }
    result
}
