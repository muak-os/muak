//! Concatenates two ordered initramfs members into one output.

use crate::artifact::Artifact;
use crate::error::{Result, WizardError};
use crate::nodes::initramfs::tail;
use crate::nodes::{NodeDescriptor, NodeKind, installer};
use crate::pipeline::context::Inputs;
use crate::pipeline::dependency::Dependency;
use crate::pipeline::execute::NodeReport;
use crate::pipeline::graph::Graph;
use crate::pipeline::node::{Id, PortId};
use crate::pipeline::runtime::NodePorts;

pub(crate) const FIRST: PortId = PortId(0);
pub(crate) const SECOND: PortId = PortId(1);
pub(crate) const OUTPUT: PortId = PortId(2);

pub(crate) const DESCRIPTOR: NodeDescriptor = NodeDescriptor {
    dependencies,
    produces,
    preflight,
    run,
};

/// The raw CPIO tail first, then the compressed installer base.
fn dependencies(_kind: NodeKind, _ctx: &Inputs<'_, '_>) -> Vec<Dependency> {
    vec![
        Dependency::new(NodeKind::InitramfsTail, tail::OUTPUT, FIRST),
        Dependency::new(NodeKind::InstallerPull, installer::INITRAMFS, SECOND),
    ]
}

/// The concatenated initramfs image.
fn produces(_kind: NodeKind, _ctx: &Inputs<'_, '_>) -> Vec<(PortId, Artifact)> {
    vec![(OUTPUT, Artifact::Initramfs)]
}

/// Concat size = first input + second input.
fn preflight(graph: &mut Graph, id: Id, _ctx: &Inputs<'_, '_>) -> Result<()> {
    let input_size = |port: PortId| -> Result<u64> {
        let sid = graph.node(id)?.input(port)?;
        Ok(graph.stream(sid)?.size)
    };
    let first = input_size(FIRST)?;
    let second = input_size(SECOND)?;
    let output = graph.stream_mut(graph.node(id)?.output(OUTPUT)?)?;
    output.size = first.saturating_add(second);
    "initramfs.img".clone_into(&mut output.name);

    Ok(())
}

/// Emits the first input stream followed by the second into one output.
fn run(
    _kind: NodeKind,
    ports: &mut NodePorts<'_, '_>,
    _ctx: &Inputs<'_, '_>,
) -> Result<NodeReport> {
    let mut first = ports.input(FIRST)?;
    let mut second = ports.input(SECOND)?;
    let mut output = ports.output(OUTPUT)?;

    std::io::copy(&mut first.reader, &mut output.writer)
        .map_err(|e| WizardError::BuildError(format!("concat stream: {e}")))?;
    std::io::copy(&mut second.reader, &mut output.writer)
        .map_err(|e| WizardError::BuildError(format!("concat stream: {e}")))?;

    Ok(None)
}
