use granola_api::service::{Snapshot, State};
use tokio::sync::watch;
use tonic::{Request, Response, Status};

use crate::proto::service::service_state_service_server::{
    ServiceStateService, ServiceStateServiceServer,
};
use crate::proto::service::{
    ListServiceStatesRequest, ListServiceStatesResponse, ServiceState as ProtoState,
};

pub(crate) struct Adapter {
    rx: watch::Receiver<Snapshot>,
}

#[tonic::async_trait]
impl ServiceStateService for Adapter {
    async fn list_service_states(
        &self,
        _request: Request<ListServiceStatesRequest>,
    ) -> Result<Response<ListServiceStatesResponse>, Status> {
        let snapshot = self.rx.borrow().clone();
        let states = snapshot.into_iter().map(to_proto).collect();

        Ok(Response::new(ListServiceStatesResponse { states }))
    }
}

pub(crate) fn service(rx: watch::Receiver<Snapshot>) -> ServiceStateServiceServer<Adapter> {
    ServiceStateServiceServer::new(Adapter { rx })
}

fn to_proto(state: State) -> ProtoState {
    ProtoState {
        name: state.name,
        status: state.status.to_string(),
        restarts: state.restarts,
        pid: state.pid,
        health: state.health.map(|health| health.as_str().to_owned()),
        last_message: state.last_message,
    }
}

#[cfg(test)]
mod tests {
    use granola_api::Health;
    use granola_api::service::Status;
    use tonic::Request;

    use super::*;

    #[tokio::test]
    async fn list_service_states_reports_snapshot() {
        // ARRANGE
        let (_tx, rx) = watch::channel(vec![
            State {
                name: "alpha".to_owned(),
                status: Status::Ready,
                restarts: 2,
                pid: Some(42_i32),
                health: Some(Health::Healthy),
                last_message: Some("ready to serve".to_owned()),
            },
            State {
                name: "beta".to_owned(),
                status: Status::Failed,
                restarts: 0,
                pid: None,
                health: None,
                last_message: None,
            },
        ]);
        let adapter = Adapter { rx };

        // ACT
        let response = adapter
            .list_service_states(Request::new(ListServiceStatesRequest {}))
            .await
            .expect("list_service_states failed");

        // ASSERT
        let states = response.into_inner().states;
        assert_eq!(states.len(), 2);
        assert_eq!(
            states.first().map(|state| state.name.as_str()),
            Some("alpha")
        );
        assert_eq!(
            states.first().map(|state| state.status.as_str()),
            Some("ready")
        );
        assert_eq!(states.first().map(|state| state.restarts), Some(2));
        assert_eq!(states.get(1).map(|state| state.name.as_str()), Some("beta"));
        assert_eq!(
            states.get(1).map(|state| state.status.as_str()),
            Some("failed")
        );
        assert_eq!(states.get(1).map(|state| state.restarts), Some(0));
        assert_eq!(states.first().and_then(|state| state.pid), Some(42_i32));
        assert_eq!(
            states.first().and_then(|state| state.health.as_deref()),
            Some("healthy")
        );
        assert_eq!(
            states
                .first()
                .and_then(|state| state.last_message.as_deref()),
            Some("ready to serve")
        );
        assert_eq!(states.get(1).and_then(|state| state.pid), None);
        assert_eq!(
            states.get(1).and_then(|state| state.health.as_deref()),
            None
        );
        assert_eq!(
            states
                .get(1)
                .and_then(|state| state.last_message.as_deref()),
            None
        );
    }

    #[tokio::test]
    async fn list_service_states_preserves_a_present_empty_last_message() {
        // ARRANGE
        let (_tx, rx) = watch::channel(vec![
            State {
                name: "alpha".to_owned(),
                status: Status::Ready,
                restarts: 0,
                pid: None,
                health: Some(Health::Healthy),
                last_message: Some(String::new()),
            },
            State {
                name: "beta".to_owned(),
                status: Status::Ready,
                restarts: 0,
                pid: None,
                health: Some(Health::Healthy),
                last_message: None,
            },
        ]);
        let adapter = Adapter { rx };

        // ACT
        let response = adapter
            .list_service_states(Request::new(ListServiceStatesRequest {}))
            .await
            .expect("list_service_states failed");

        // ASSERT
        let states = response.into_inner().states;
        assert_eq!(
            states.first().map(|state| state.last_message.as_deref()),
            Some(Some(""))
        );
        assert_eq!(
            states.get(1).map(|state| state.last_message.as_deref()),
            Some(None)
        );
    }

    #[tokio::test]
    async fn list_service_states_returns_empty_for_empty_snapshot() {
        // ARRANGE
        let (_tx, rx) = watch::channel(Snapshot::new());
        let adapter = Adapter { rx };

        // ACT
        let response = adapter
            .list_service_states(Request::new(ListServiceStatesRequest {}))
            .await
            .expect("list_service_states failed");

        // ASSERT
        assert_eq!(response.into_inner().states, Vec::<ProtoState>::new());
    }
}
