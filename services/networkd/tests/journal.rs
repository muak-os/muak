#![cfg(feature = "link-resource")]

//! Journal publication tests for the link controller.

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::{Instant, SystemTime};

    use net_controller::logic::FINALIZER;
    use net_resource::definition::DEFINITIONS;
    use net_resource::model::{LinkKind, LinkSpec, LinkStatus};
    use net_resource::strings;
    use net_resource::wire::{LINK_SPEC_JSON, LINK_STATUS_JSON, SPECS, STATUSES};
    use net_runtime::mock::Mock;
    use networkd::link::controller;
    use reconcile_api::remote::Client;
    use reconcile_api::specs::{SpecJson as _, StatusJson as _};
    use reconcile_api::wire::{
        ActionSummaryJson, DocumentJson, JournalOutcomeJson, JournalRecordJson, KeyJson,
        StatusUpdateJson,
    };
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_core::text::{Message, Reason};
    use reconcile_test::Server;

    const NAME: &str = "muak-dummy0";
    const ZERO: Timestamp = Timestamp::new(0);
    static FINALIZERS: [&str; 1] = [FINALIZER];

    #[tokio::test]
    async fn journal_records_each_reconcile() {
        // ARRANGE
        let server = Server::start(Registry::new(DEFINITIONS), &SPECS, &STATUSES, &FINALIZERS)
            .await
            .expect("test server");
        let client = server.client().await.expect("test client");
        let generation = apply_link(&client).await;
        let runtime = Mock::new(Instant::now(), SystemTime::UNIX_EPOCH);
        runtime.set_link(dummy_link());
        let socket = server
            .socket()
            .to_str()
            .expect("socket path is utf-8")
            .to_owned();
        let task = tokio::spawn(run_controller(socket, runtime));

        // ACT
        let records = wait_for_journal(&client, 2).await;

        // ASSERT
        assert_eq!(records.len(), 2, "one record per completed reconcile");
        let first = &records[0];
        assert_eq!(first.controller, "link");
        assert_eq!(
            first.key,
            KeyJson {
                namespace: String::from("default"),
                kind: String::from("Link"),
                name: String::from(NAME),
            }
        );
        assert_eq!(first.generation, generation);
        assert_eq!(first.observed_generation, generation);
        assert_eq!(first.outcome, JournalOutcomeJson::Done);
        assert!(first.duration_ms < 1_000);
        assert_eq!(
            first.actions,
            vec![ActionSummaryJson {
                action: String::from("add-finalizer"),
                value: String::from(FINALIZER),
            }]
        );
        assert_eq!(first.effects, Vec::new());
        let second = &records[1];
        assert_eq!(second.controller, "link");
        assert_eq!(second.key, first.key);
        assert_eq!(second.outcome, JournalOutcomeJson::Done);
        assert!(second.reconcile_id > first.reconcile_id);

        task.abort();
    }

    async fn apply_link(client: &Client) -> u64 {
        let spec = LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: Some(1500),
        };
        let document = DocumentJson {
            api_version: String::from("muak.dev/v1"),
            kind: String::from("Link"),
            name: String::from(NAME),
            spec: LINK_SPEC_JSON.encode(&spec).expect("encodable spec"),
        };
        let _applied = client
            .apply("links", &[document])
            .await
            .expect("applied link");
        let view = client.get("links", NAME).await.expect("stored link");
        let generation = view.generation;
        let status = LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions: converged(generation),
        };
        let update = StatusUpdateJson {
            observed_generation: generation,
            status: LINK_STATUS_JSON.encode(&status).expect("encodable status"),
        };
        let _written = client
            .update_status("links", NAME, &update)
            .await
            .expect("written status");

        generation
    }

    fn converged(generation: u64) -> Set {
        let mut conditions = Set::default();
        for (type_, state) in [
            (Type::READY, State::True),
            (Type::PROGRESSING, State::False),
            (Type::DEGRADED, State::False),
        ] {
            assert!(conditions.set(condition(type_, state, generation), ZERO));
        }

        conditions
    }

    const fn condition(type_: Type, state: State, generation: u64) -> Condition {
        Condition {
            type_,
            status: state,
            reason: Reason::new(strings::CONVERGED),
            message: Message::new(strings::CONVERGED_MESSAGE),
            observed_generation: Generation::new(generation),
            last_transition_time: ZERO,
        }
    }

    fn dummy_link() -> netmodel::Link {
        netmodel::Link {
            name: netmodel::Name::new(NAME).expect("valid interface name"),
            index: 7,
            mac: mac::Mac::default(),
            mtu: 1500,
            admin: netmodel::AdminState::Up,
            carrier: netmodel::CarrierState::Up,
            is_virtual: true,
            master: None,
            bond: None,
        }
    }

    async fn run_controller(socket: String, runtime: Mock) -> anyhow::Result<()> {
        controller::run(&socket, runtime).await
    }

    async fn wait_for_journal(client: &Client, expected: usize) -> Vec<JournalRecordJson> {
        let mut records = Vec::new();
        let mut attempts = 0_u8;
        while records.len() < expected && attempts < 100_u8 {
            records = client
                .journal("links", NAME)
                .await
                .expect("journal records");
            attempts = attempts.saturating_add(1);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        records
    }
}
