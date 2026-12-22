//! Attaches the final size and name to every stream before any pipe exists.

use crate::error::Result;
use crate::nodes;
use crate::pipeline::context::Inputs;
use crate::pipeline::graph::Graph;
use crate::pipeline::node::Id;
use crate::progress::Event;

/// Attaches the final size and name to every stream in the planned graph.
///
/// # Errors
///
/// Returns an error when a source metadata query or size computation fails,
/// or when any stream ended up unnamed.
pub(crate) fn preflight(graph: Graph, ctx: &Inputs<'_, '_>) -> Result<Graph> {
    let mut graph = graph;

    ctx.progress.report(Event::Started {
        label: "Preparing artifacts",
    });
    for index in 0..graph.nodes().len() {
        let kind = graph.node(Id(index))?.kind;
        let node = nodes::descriptor(kind);
        let label = format!("Preparing {}", kind.title());
        ctx.progress.report(Event::Note {
            node: None,
            message: &label,
            detail: true,
        });
        (node.preflight)(&mut graph, Id(index), ctx)?;
    }
    ctx.progress.report(Event::Completed {
        label: "Preparing artifacts",
    });

    graph.assert_named()?;

    Ok(graph)
}
