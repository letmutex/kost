use tree_sitter::Node;

use super::chain_call::{
    ChainAnalysis, LastCallData, analyze_chain, format_elvis_receiver, format_last_call,
    is_receiver_on_rhs, should_prefix_continue,
};
use super::chain_format::{
    format_string_receiver_single_step, lower_step_call, lower_step_post_ops, lower_step_selector,
};
use super::chain_step::{ChainLink, ChainStep, SpineSegment, assemble_chain_steps};
use crate::doc::Doc;
use crate::lower::context::LowerContext;

pub(super) struct ChainLayout<'a, 's> {
    pub receiver: Node<'a>,
    pub steps: &'s [ChainStep<'a>],
    pub analysis: ChainAnalysis,
    pub is_on_rhs: Option<bool>,
}

struct ChainStepState<'a> {
    in_prefix: bool,
    prefix_doc: Doc<'a>,
    tail_docs: Vec<Doc<'a>>,
    last_call: Option<LastCallData<'a>>,
    last_call_prefix_gid: Option<crate::doc::GroupId>,
    previous: ChainLink<'a>,
}

fn format_single_chain_step<'a>(
    chain: &ChainLayout<'a, '_>,
    idx: usize,
    state: &mut ChainStepState<'a>,
    ctx: &LowerContext<'a, '_>,
    lower_fn: &dyn Fn(Node<'a>, &LowerContext<'a, '_>) -> Doc<'a>,
) {
    let step = &chain.steps[idx];
    let analysis = &chain.analysis;
    let current = ChainLink {
        name: step
            .lead_op
            .as_ref()
            .map(|(_, _, target)| ctx.node_text(target)),
        op: step.lead_op.as_ref().map(|(op, _, _)| *op),
        is_call: step.call.is_some(),
        is_super_or_this: false,
    };
    if state.in_prefix && !should_prefix_continue(chain, idx, state.previous, current, ctx) {
        state.in_prefix = false;
    }

    let selector_docs = lower_step_selector(
        step,
        state.in_prefix,
        analysis.has_comments,
        analysis.has_intermediate_lambda,
        ctx,
        lower_fn,
    );
    let mut call_docs = lower_step_call(
        chain,
        idx,
        state.in_prefix,
        &mut state.last_call,
        ctx,
        lower_fn,
    );
    call_docs.extend(lower_step_post_ops(
        step,
        state.in_prefix,
        idx + 1 == chain.steps.len(),
        ctx,
        lower_fn,
    ));
    accumulate_chain_step(chain, idx, state, selector_docs, call_docs, ctx);
    state.previous = current;
}

fn accumulate_chain_step<'a>(
    chain: &ChainLayout<'a, '_>,
    idx: usize,
    state: &mut ChainStepState<'a>,
    selector_docs: Vec<Doc<'a>>,
    call_docs: Vec<Doc<'a>>,
    ctx: &LowerContext<'a, '_>,
) {
    let step = &chain.steps[idx];
    let total_steps = chain.steps.len();
    let prefix_doc = &mut state.prefix_doc;
    if state.in_prefix {
        if (idx == 0 && step.lead_op.is_none())
            || (total_steps == 1
                && chain.analysis.has_trailing_lambda
                && !chain.analysis.has_intermediate_break)
            || (total_steps == 1
                && step.call.is_none()
                && matches!(
                    crate::engine::node_kind(chain.receiver),
                    "when_expression" | "if_expression" | "try_expression" | "lambda_literal"
                ))
        {
            let prev = std::mem::replace(prefix_doc, Doc::empty());
            *prefix_doc = Doc::concat(vec![
                prev,
                Doc::concat(selector_docs),
                Doc::concat(call_docs),
            ]);
        } else if step.call.is_none() {
            let mut step_docs = selector_docs;
            step_docs.extend(call_docs);
            let prev = std::mem::replace(prefix_doc, Doc::empty());
            *prefix_doc = Doc::group(Doc::concat(vec![
                prev,
                Doc::continuation_indent(Doc::concat(vec![Doc::SoftLine, Doc::concat(step_docs)])),
            ]));
        } else {
            let pgid = ctx.next_group_id();
            if idx + 1 == total_steps {
                state.last_call_prefix_gid = Some(pgid);
            }
            let prev = std::mem::replace(prefix_doc, Doc::empty());
            *prefix_doc = Doc::group_with_id(
                pgid,
                Doc::concat(vec![
                    prev,
                    Doc::continuation_indent(Doc::concat(vec![
                        Doc::SoftLine,
                        Doc::concat(selector_docs),
                    ])),
                ]),
            );
            if !call_docs.is_empty() {
                let prev_grouped = std::mem::replace(prefix_doc, Doc::empty());
                *prefix_doc = Doc::concat(vec![prev_grouped, Doc::concat(call_docs)]);
            }
        }
    } else {
        state.tail_docs.extend(selector_docs);
        state.tail_docs.extend(call_docs);
    }
}

pub(crate) fn format_chain_body<'a>(
    receiver: Node<'a>,
    receiver_doc: Doc<'a>,
    steps: &[ChainStep<'a>],
    is_on_rhs: Option<bool>,
    ctx: &LowerContext<'a, '_>,
    lower_fn: &dyn Fn(Node<'a>, &LowerContext<'a, '_>) -> Doc<'a>,
) -> (
    Doc<'a>,
    Vec<Doc<'a>>,
    Option<LastCallData<'a>>,
    Option<crate::doc::GroupId>,
) {
    let chain = ChainLayout {
        receiver,
        steps,
        analysis: analyze_chain(steps, &receiver, ctx),
        is_on_rhs,
    };
    let recv_kind = crate::engine::node_kind(receiver);
    let mut state = ChainStepState {
        in_prefix: true,
        prefix_doc: receiver_doc,
        tail_docs: Vec::new(),
        last_call: None,
        last_call_prefix_gid: None,
        previous: ChainLink {
            name: (recv_kind == "simple_identifier").then(|| ctx.node_text(&receiver)),
            is_super_or_this: matches!(recv_kind, "this_expression" | "super_expression"),
            ..ChainLink::default()
        },
    };

    for idx in 0..steps.len() {
        format_single_chain_step(&chain, idx, &mut state, ctx, lower_fn);
    }

    (
        state.prefix_doc,
        state.tail_docs,
        state.last_call,
        state.last_call_prefix_gid,
    )
}

pub fn format_chain_spine<'a>(
    receiver: Node<'a>,
    segments: Vec<SpineSegment<'a>>,
    ctx: &LowerContext<'a, '_>,
    lower_fn: &dyn Fn(Node<'a>, &LowerContext<'a, '_>) -> Doc<'a>,
) -> Doc<'a> {
    let receiver_kind = crate::engine::node_kind(receiver);
    if matches!(receiver_kind, "infix_expression" | "elvis_expression")
        && !segments.is_empty()
        && let Some(doc) = format_elvis_receiver(receiver, segments.clone(), ctx, lower_fn)
    {
        return doc;
    }
    let mut receiver_doc = lower_fn(receiver, ctx);
    if segments.is_empty() {
        return receiver_doc;
    }
    let mut is_on_rhs = None;
    if matches!(
        receiver_kind,
        "if_expression" | "when_expression" | "try_expression"
    ) {
        let rhs = is_receiver_on_rhs(receiver);
        is_on_rhs = Some(rhs);
        if rhs {
            receiver_doc = Doc::continuation_indent(receiver_doc);
        }
    }

    let steps = assemble_chain_steps(segments);
    if matches!(receiver_kind, "string_literal" | "multiline_string_literal")
        && steps.len() == 1
        && let Some(doc) =
            format_string_receiver_single_step(receiver_doc.clone(), &steps[0], ctx, lower_fn)
    {
        return doc;
    }
    let (prefix_doc, tail_docs, last_call, last_call_prefix_gid) =
        format_chain_body(receiver, receiver_doc, &steps, is_on_rhs, ctx, lower_fn);

    let gid = ctx.next_group_id();
    let has_tail = !tail_docs.is_empty();
    let chain_group = if !has_tail {
        Doc::group_with_id(gid, prefix_doc)
    } else {
        Doc::group_with_id(
            gid,
            Doc::concat(vec![
                prefix_doc,
                Doc::continuation_indent(Doc::concat(tail_docs)),
            ]),
        )
    };

    if let Some(last_call_data) = last_call {
        format_last_call(
            chain_group,
            last_call_data,
            has_tail,
            gid,
            last_call_prefix_gid,
            ctx,
            lower_fn,
        )
    } else {
        chain_group
    }
}
