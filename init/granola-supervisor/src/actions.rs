//! Queued supervisor actions and their rendering.

use alloc::collections::BTreeMap;
use alloc::string::String;

use crate::runtime::{Effect, Step};
use crate::service;

#[derive(Debug)]
pub(super) enum Action {
    Spawn(String),
    ReleaseCgroup(String),
    PublishStatus,
}

pub(super) fn render<'a>(
    services: &'a BTreeMap<String, service::State>,
    action: Option<&'a Action>,
) -> Step<'a> {
    let Some(action) = action else {
        return Step::Wait;
    };

    match *action {
        Action::Spawn(ref name) => match services.get(name.as_str()) {
            Some(state) => Step::Effect(Effect::Spawn {
                name: state.service.name.as_str(),
                command: state.service.command.as_str(),
            }),
            None => Step::Wait,
        },
        Action::ReleaseCgroup(ref name) => Step::Effect(Effect::ReleaseCgroup {
            name: name.as_str(),
        }),
        Action::PublishStatus => Step::Effect(Effect::PublishStatus),
    }
}
