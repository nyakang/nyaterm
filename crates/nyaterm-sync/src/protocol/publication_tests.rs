use nyaterm_core::sync_schema::{SyncProjection, SyncScope, encryption};
use serde_json::json;
use uuid::Uuid;

use crate::engine::{SyncReplica, digest};
use crate::protocol::{MAX_PUBLICATION_BYTES, PublicationError, PublicationId, PublishedReplica};

const PASSWORD: &str = "publication-fixture-password";

fn publication(schema: u32) -> PublishedReplica {
    let writer = Uuid::from_u128(7);
    let mut replica = SyncReplica::new(writer);
    let mut projection = SyncProjection::default();
    projection.complete.insert("connection".into());
    projection.record("connection", "fixture", &if schema == 6 {
        json!({"name":"Console", "endpoint":{"type":"browser","url":"https://example.test/","open_mode":"embedded"}})
    } else {
        json!({"name":"Fixture"})
    }).unwrap();
    replica
        .capture(&Default::default(), &projection, &SyncScope::default())
        .unwrap();
    let publication = if schema == 4 {
        PublishedReplica {
            schema,
            writer,
            sequence: 3,
            replica: replica.snapshot(),
            secret_objects: Default::default(),
        }
    } else {
        PublishedReplica::fixed(writer, 3, &replica.snapshot()).unwrap()
    };
    assert_eq!(publication.schema, schema);
    publication
}

// Use the released writer's envelope directly, independently of the new readers.
fn seal_plain(writer: Uuid, sequence: u64, plain: &[u8]) -> (PublicationId, Vec<u8>) {
    let bytes = encryption::seal(
        PASSWORD,
        "publication",
        &format!("{writer}/{sequence}"),
        plain,
    )
    .unwrap();
    (
        PublicationId {
            writer,
            sequence,
            hash: digest(&bytes),
        },
        bytes,
    )
}

fn seal(publication: &PublishedReplica) -> (PublicationId, Vec<u8>) {
    seal_plain(
        publication.writer,
        publication.sequence,
        &serde_json::to_vec(publication).unwrap(),
    )
}

#[test]
fn released_schema_four_five_and_six_envelopes_keep_separate_read_contracts() {
    for schema in [4, 5, 6] {
        let expected = publication(schema);
        let (id, bytes) = seal(&expected);
        let decoded = if schema == 4 {
            assert!(matches!(
                PublishedReplica::open_fixed(&id, &bytes, PASSWORD),
                Err(PublicationError::Invalid)
            ));
            PublishedReplica::open_legacy(&id, &bytes, PASSWORD).unwrap()
        } else {
            assert!(matches!(
                PublishedReplica::open_legacy(&id, &bytes, PASSWORD),
                Err(PublicationError::Invalid)
            ));
            PublishedReplica::open_fixed(&id, &bytes, PASSWORD).unwrap()
        };
        assert_eq!(decoded.writer, expected.writer);
        assert_eq!(decoded.sequence, expected.sequence);
        assert_eq!(decoded.replica, expected.replica);
    }
}

#[test]
fn password_failures_stay_distinct_from_corrupted_or_oversized_publications() {
    let (id, bytes) = seal(&publication(5));
    assert!(matches!(
        PublishedReplica::open_fixed(&id, &bytes, "wrong"),
        Err(PublicationError::Encryption(_))
    ));
    let mut corrupted = bytes.clone();
    corrupted[0] ^= 1;
    assert!(matches!(
        PublishedReplica::open_fixed(&id, &corrupted, PASSWORD),
        Err(PublicationError::Invalid)
    ));
    let oversized = vec![0; MAX_PUBLICATION_BYTES + 1];
    assert!(matches!(
        PublishedReplica::open_fixed(&id, &oversized, PASSWORD),
        Err(PublicationError::Invalid)
    ));
    let mut swapped = id.clone();
    swapped.sequence += 1;
    assert!(matches!(
        PublishedReplica::open_fixed(&swapped, &bytes, PASSWORD),
        Err(PublicationError::Encryption(_))
    ));
}

#[test]
fn authenticated_bytes_must_contain_the_expected_identity_and_supported_replica() {
    let valid = publication(5);
    for change in ["writer", "sequence", "schema", "replica", "unknown"] {
        let mut value = serde_json::to_value(&valid).unwrap();
        match change {
            "writer" => value["writer"] = json!(Uuid::from_u128(8)),
            "sequence" => value["sequence"] = json!(99),
            "schema" => value["schema"] = json!(99),
            "replica" => value["replica"]["schema"] = json!(99),
            "unknown" => value["future"] = json!(true),
            _ => unreachable!(),
        }
        let (id, bytes) = seal_plain(
            valid.writer,
            valid.sequence,
            &serde_json::to_vec(&value).unwrap(),
        );
        assert!(
            matches!(
                PublishedReplica::open_fixed(&id, &bytes, PASSWORD),
                Err(PublicationError::Invalid)
            ),
            "{change}"
        );
    }
    let (id, bytes) = seal_plain(valid.writer, valid.sequence, b"not JSON");
    assert!(matches!(
        PublishedReplica::open_fixed(&id, &bytes, PASSWORD),
        Err(PublicationError::Invalid)
    ));
}
