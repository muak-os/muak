//! Executes link effects through the network runtime.

use core::hash::BuildHasher;
use std::collections::HashMap;
use std::io::ErrorKind;

use net_controller::effects::{EffectId, LinkEffect};
use net_resource::model::{LinkSpec, LinkStatus};
use net_resource::strings;
use net_runtime::error::RuntimeError;
use net_runtime::{Link as _, Runtime};
use reconcile_core::key::Key;
use reconcile_core::text::Reason;
use reconcile_runtime::effects::EffectResult;
use reconcile_runtime::outcome::RetryClass;
use reconcile_runtime::stages::StepBuffer;

/// Applies one link effect and classifies the result.
pub async fn execute<R: Runtime>(runtime: &R, effect: &LinkEffect) -> EffectResult {
    let Ok(name) = netmodel::Name::new(effect.name().as_str()) else {
        return EffectResult::Failed {
            reason: Reason::new(strings::INVALID_NAME),
            class: RetryClass::Permanent,
        };
    };

    if let Ok(Some(link)) = runtime.link().link(&name).await
        && !link.is_virtual
    {
        return EffectResult::Failed {
            reason: Reason::new(strings::UNSUPPORTED_KIND),
            class: RetryClass::Permanent,
        };
    }

    let result = match *effect {
        LinkEffect::EnsureDummy { .. } => {
            runtime
                .link()
                .ensure_link(&name, netmodel::LinkSpec::Dummy)
                .await
        }
        LinkEffect::SetUp { .. } => runtime.link().set_up(&name).await,
        LinkEffect::SetDown { .. } => runtime.link().set_down(&name).await,
        LinkEffect::SetMtu { mtu, .. } => runtime.link().set_mtu(&name, mtu).await,
        LinkEffect::Delete { .. } => delete(runtime, &name).await,
    };

    match result {
        Ok(()) => EffectResult::Succeeded,
        Err(_error) => EffectResult::Failed {
            reason: Reason::new(strings::IO_ERROR),
            class: RetryClass::Transient,
        },
    }
}

pub(crate) async fn apply_effects<R: Runtime, S: BuildHasher>(
    runtime: &R,
    key: &Key,
    effects: &mut HashMap<Key, (EffectId, EffectResult), S>,
    buffer: &StepBuffer<LinkSpec, LinkStatus, LinkEffect>,
) {
    for effect in buffer.effects() {
        let result = execute(runtime, effect).await;
        if let EffectResult::Failed { reason, .. } = result {
            kmsg::warn!(
                "link effect {:?} failed for {}: {reason}",
                effect.id(),
                key.name
            );
        }
        let _previous = effects.insert(*key, (effect.id(), result));
    }
}

async fn delete<R: Runtime>(runtime: &R, name: &netmodel::Name) -> Result<(), RuntimeError> {
    match runtime.link().delete(name).await {
        Ok(()) => Ok(()),
        Err(RuntimeError::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
