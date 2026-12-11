//! Integration tests for the resource commands against a real socket server.

mod common;

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::io::Write as _;

    use muakctl::commands::resources::{OutputFormat, apply, delete, describe, get, lookup, watch};
    use net_resource::model::LinkStatus;
    use net_resource::wire::LINK_STATUS_JSON;
    use reconcile_api::specs::StatusJson as _;
    use reconcile_api::wire::{
        ActionSummaryJson, EffectSummaryJson, JournalOutcomeJson, JournalRecordJson, KeyJson,
        StatusUpdateJson, WatchEventJson,
    };
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::text::{Message, Reason};
    use tui::console::Console;
    use tui::output::Flags;
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use crate::common::{link, start};

    const WAIT: Duration = Duration::from_secs(5);

    const RESOURCES: &str = r#"api_version = "muak.dev/v1"

[[link]]
name = "muak-dummy0"
kind = "dummy"
up = true
mtu = 1500
"#;

    fn table_view(view: get::View) -> tui::table::Table {
        match view {
            get::View::Table(table) => table,
            get::View::Json(_) | get::View::Empty(_) => panic!("expected a table view"),
        }
    }

    fn json_view(view: get::View) -> String {
        match view {
            get::View::Json(json) => json,
            get::View::Table(_) | get::View::Empty(_) => panic!("expected a JSON view"),
        }
    }

    fn empty_view(view: get::View) -> String {
        match view {
            get::View::Empty(message) => message,
            get::View::Table(_) | get::View::Json(_) => panic!("expected an empty view"),
        }
    }

    #[test]
    fn load_parses_a_link_document() {
        // ARRANGE
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(RESOURCES.as_bytes()).unwrap();

        // ACT
        let documents = apply::load(file.path()).unwrap();

        // ASSERT
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].kind, "Link");
        assert_eq!(documents[0].name, "muak-dummy0");
        assert_eq!(documents[0].spec["kind"], "dummy");
        assert_eq!(documents[0].spec["up"], true);
    }

    #[tokio::test]
    async fn apply_creates_a_link_that_can_be_read_back() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();

        // ACT
        let counts = apply::send(&client, vec![link("muak-dummy0", true)])
            .await
            .unwrap();
        let link = client.get("links", "muak-dummy0").await.unwrap();

        // ASSERT
        assert_eq!(counts.created, 1);
        assert_eq!(counts.updated, 0);
        assert_eq!(link.name, "muak-dummy0");
        assert_eq!(link.kind, "Link");
    }

    #[tokio::test]
    async fn get_renders_a_table_and_a_json_document() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();
        apply::send(&client, vec![link("muak-dummy0", true)])
            .await
            .unwrap();
        client
            .update_status(
                "links",
                "muak-dummy0",
                &StatusUpdateJson {
                    observed_generation: 1,
                    status: serde_json::json!({ "ready": true, "admin": true, "mtu": 1500_u32 }),
                },
            )
            .await
            .unwrap();
        let definition = lookup("links").unwrap();
        let resources = get::load(&client, definition, None).await.unwrap();

        // ACT
        let table = get::render(definition, &resources, OutputFormat::Table, false).unwrap();
        let single = get::load(&client, definition, Some("muak-dummy0"))
            .await
            .unwrap();
        let json = get::render(definition, &single, OutputFormat::Json, true).unwrap();
        let list = get::render(definition, &resources, OutputFormat::Json, false).unwrap();

        // ASSERT
        let table = table_view(table);
        let mut screen = Ansi::new(Vec::new(), Size::default());
        table.render(&mut screen, Theme::plain()).unwrap();
        let rendered = String::from_utf8(screen.into_inner()).unwrap();
        assert!(rendered.contains("NAME"), "{rendered}");
        assert!(rendered.contains("Ready"), "{rendered}");
        assert!(rendered.contains("muak-dummy0"), "{rendered}");
        assert!(rendered.contains("true"), "{rendered}");

        let json = json_view(json);
        assert!(json.contains("\"name\": \"muak-dummy0\""), "{json}");
        assert!(json.contains("\"kind\": \"Link\""), "{json}");

        let list = json_view(list);
        assert!(list.starts_with('['), "{list}");
        assert!(list.contains("\"name\": \"muak-dummy0\""), "{list}");
    }

    #[tokio::test]
    async fn get_renders_an_empty_list_as_an_empty_json_array() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();
        let definition = lookup("link").unwrap();
        let resources = get::load(&client, definition, None).await.unwrap();

        // ACT
        let rendered = get::render(definition, &resources, OutputFormat::Json, false).unwrap();

        // ASSERT
        assert_eq!(json_view(rendered), "[]\n");
    }

    #[tokio::test]
    async fn get_renders_an_empty_table_as_a_message() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();
        let definition = lookup("links").unwrap();
        let resources = get::load(&client, definition, None).await.unwrap();

        // ACT
        let rendered = get::render(definition, &resources, OutputFormat::Table, false).unwrap();

        // ASSERT
        assert_eq!(empty_view(rendered), "No links found");
    }

    #[tokio::test]
    async fn watch_streams_an_update_event() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();
        apply::send(&client, vec![link("muak-dummy0", true)])
            .await
            .unwrap();
        let mut events = client.watch("links", 0).await.unwrap();
        let _added = watch::next(&mut events).await.unwrap().unwrap();
        let _bookmark = watch::next(&mut events).await.unwrap().unwrap();

        // ACT
        apply::send(&client, vec![link("muak-dummy0", false)])
            .await
            .unwrap();
        let event = tokio::time::timeout(WAIT, watch::next(&mut events))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let formatted = watch::format_event(&event, OutputFormat::Table).unwrap();

        // ASSERT
        assert!(matches!(event, WatchEventJson::Modified { .. }));
        assert!(formatted.starts_with("MODIFIED"), "{formatted}");
        assert!(formatted.contains("muak-dummy0"), "{formatted}");
    }

    #[test]
    fn format_event_renders_json() {
        // ARRANGE
        let event = WatchEventJson::Bookmark { version: 7 };

        // ACT
        let json = watch::format_event(&event, OutputFormat::Json).unwrap();

        // ASSERT
        assert!(json.contains("\"type\":\"bookmark\""));
        assert!(json.contains("\"version\":7"));
    }

    #[tokio::test]
    async fn describe_renders_conditions_and_journal() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();
        apply::send(&client, vec![link("muak-dummy0", true)])
            .await
            .unwrap();
        let mut conditions = Set::default();
        let condition = Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("DummyPresent"),
            message: Message::new("Dummy link present"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(10),
        };
        assert!(conditions.set(condition, Timestamp::new(10)));
        let status = LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions,
        };
        client
            .update_status(
                "links",
                "muak-dummy0",
                &StatusUpdateJson {
                    observed_generation: 1,
                    status: LINK_STATUS_JSON.encode(&status).unwrap(),
                },
            )
            .await
            .unwrap();
        let record = JournalRecordJson {
            reconcile_id: 7,
            controller: String::from("networkd"),
            key: KeyJson {
                namespace: String::from("default"),
                kind: String::from("Link"),
                name: String::from("muak-dummy0"),
            },
            generation: 1,
            observed_generation: 1,
            outcome: JournalOutcomeJson::Done,
            detail: None,
            duration_ms: 3,
            actions: vec![ActionSummaryJson {
                action: String::from("ensure"),
                value: String::from("muak-dummy0"),
            }],
            effects: vec![EffectSummaryJson {
                kind: String::from("link"),
            }],
        };
        client.record_journal(&record).await.unwrap();
        let definition = lookup("links").unwrap();

        // ACT
        let description = describe::load(&client, definition, "muak-dummy0")
            .await
            .unwrap();
        let rendered = describe::render(&description).unwrap();

        // ASSERT
        assert!(rendered.contains("name: muak-dummy0"), "{rendered}");
        assert!(rendered.contains("TYPE"), "{rendered}");
        assert!(rendered.contains("Ready"), "{rendered}");
        assert!(rendered.contains("True"), "{rendered}");
        assert!(rendered.contains("DummyPresent"), "{rendered}");
        assert!(rendered.contains("reconcile_id: 7"), "{rendered}");
        assert!(rendered.contains("outcome: done"), "{rendered}");
        assert!(rendered.contains("detail: -"), "{rendered}");
        assert!(rendered.contains("ensure=muak-dummy0"), "{rendered}");
    }

    #[tokio::test]
    async fn delete_removes_the_link() {
        // ARRANGE
        let server = start().await.unwrap();
        let client = server.client().await.unwrap();
        apply::send(&client, vec![link("muak-dummy0", true)])
            .await
            .unwrap();
        let console = Console::detect(Flags::default());

        // ACT
        delete::handle(server.socket(), "link", "muak-dummy0", &console)
            .await
            .unwrap();
        let missing = client.get("links", "muak-dummy0").await;

        // ASSERT
        let error = missing.expect_err("the deleted link must be missing");
        assert!(error.to_string().contains("not-found"), "{error}");
    }
}
