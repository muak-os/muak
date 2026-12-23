//! Classification of received route netlink message payloads.

use std::io;

use netlink_packet_core::{NetlinkMessage, NetlinkPayload};

use crate::Message;

/// The actionable meaning of a received route netlink message.
#[derive(Debug)]
pub enum Outcome {
    /// Kernel acknowledgment with no error code.
    Ack,
    /// Kernel rejection carrying the reported operating system error.
    Reject(io::Error),
    /// Event buffer overrun that may have dropped notifications.
    Overrun,
    /// Route netlink reply or notification payload.
    Reply(Message),
    /// Payload that requires no action, such as a done or noop marker.
    Other,
}

/// Classifies a received route netlink message.
#[must_use = "the classification must be handled or dropped intentionally"]
pub fn classify(message: Message) -> Outcome {
    let (header, payload) = message.into_parts();

    match payload {
        NetlinkPayload::Error(error) => {
            if error.code.is_some() {
                Outcome::Reject(error.to_io())
            } else {
                Outcome::Ack
            }
        }
        NetlinkPayload::Overrun(_) => Outcome::Overrun,
        NetlinkPayload::InnerMessage(inner) => Outcome::Reply(NetlinkMessage::new(
            header,
            NetlinkPayload::InnerMessage(inner),
        )),
        NetlinkPayload::Done(_) | NetlinkPayload::Noop | _ => Outcome::Other,
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroI32;

    use netlink_packet_core::{
        ErrorBuffer, ErrorMessage, NLM_F_REQUEST, NetlinkHeader, NetlinkPayload, Parseable as _,
    };
    use netlink_packet_route::RouteNetlinkMessage;
    use netlink_packet_route::link::LinkMessage;

    use super::*;

    fn message(payload: NetlinkPayload<RouteNetlinkMessage>) -> Message {
        NetlinkMessage::new(NetlinkHeader::default(), payload)
    }

    fn nack(code: i32) -> ErrorMessage {
        let bytes = code.to_le_bytes();
        let buffer = ErrorBuffer::new_checked(&bytes).expect("error buffer");

        ErrorMessage::parse(&buffer).expect("parsed error message")
    }

    #[test]
    fn acknowledgment_is_classified_as_ack() {
        // ARRANGE
        let message = message(NetlinkPayload::Error(ErrorMessage::default()));

        // ACT
        let outcome = classify(message);

        // ASSERT
        assert!(matches!(outcome, Outcome::Ack));
    }

    #[test]
    fn rejection_is_classified_with_its_raw_errno() {
        // ARRANGE
        let code = NonZeroI32::new(-17_i32).expect("nonzero errno");
        let message = message(NetlinkPayload::Error(nack(code.get())));

        // ACT
        let outcome = classify(message);

        // ASSERT
        assert!(matches!(
            outcome,
            Outcome::Reject(error) if error.raw_os_error() == Some(17_i32)
        ));
    }

    #[test]
    fn rejection_preserves_the_os_error_kind() {
        // ARRANGE
        let message = message(NetlinkPayload::Error(nack(-17_i32)));

        // ACT
        let outcome = classify(message);

        // ASSERT
        assert!(matches!(
            outcome,
            Outcome::Reject(error) if error.kind() == io::ErrorKind::AlreadyExists
        ));
    }

    #[test]
    fn overrun_is_classified_as_overrun() {
        // ARRANGE
        let message = message(NetlinkPayload::Overrun(Vec::new()));

        // ACT
        let outcome = classify(message);

        // ASSERT
        assert!(matches!(outcome, Outcome::Overrun));
    }

    #[test]
    fn inner_message_is_classified_as_a_reply() {
        // ARRANGE
        let payload = RouteNetlinkMessage::GetLink(LinkMessage::default());
        let message = message(NetlinkPayload::InnerMessage(payload));

        // ACT
        let outcome = classify(message);

        // ASSERT
        let Outcome::Reply(reply) = outcome else {
            panic!("expected a reply");
        };
        assert!(matches!(
            reply.payload,
            NetlinkPayload::InnerMessage(RouteNetlinkMessage::GetLink(_))
        ));
        assert_eq!(reply.header.flags, 0);
    }

    #[test]
    fn reply_keeps_the_original_header() {
        // ARRANGE
        let mut header = NetlinkHeader::default();
        header.flags = NLM_F_REQUEST;
        let payload = RouteNetlinkMessage::GetLink(LinkMessage::default());
        let message = NetlinkMessage::new(header, NetlinkPayload::InnerMessage(payload));

        // ACT
        let outcome = classify(message);

        // ASSERT
        let Outcome::Reply(reply) = outcome else {
            panic!("expected a reply");
        };
        assert_eq!(reply.header.flags, NLM_F_REQUEST);
    }

    #[test]
    fn noop_is_classified_as_other() {
        // ARRANGE
        let message = message(NetlinkPayload::Noop);

        // ACT
        let outcome = classify(message);

        // ASSERT
        assert!(matches!(outcome, Outcome::Other));
    }
}
