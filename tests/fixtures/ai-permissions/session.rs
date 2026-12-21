//! Independent public-API test for the pinned #1129 candidate only.
use nodes::ai_session::{Error, Permissions, Session};
use nodes::graph_api;
use nodes::persistence::History;

const SET: &[u8] =
    br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":9}]}"#;
const DELETE: &[u8] = br#"{"api_version":1,"edits":[{"op":"remove","node":"0"}]}"#;
const DISCONNECT: &[u8] =
    br#"{"api_version":1,"edits":[{"op":"disconnect","to":"2","input":"a"}]}"#;
const REPLACE: &[u8] =
    br#"{"api_version":1,"edits":[{"op":"connect","from":"1","to":"2","input":"a"}]}"#;

fn session() -> Session {
    let request =
        graph_api::parse_request(include_bytes!("../examples/interop/ai-add.json")).unwrap();
    Session::new(graph_api::build(&request).unwrap(), History::default()).unwrap()
}

fn bytes(doc: &Session) -> Vec<u8> {
    serde_json::to_vec(doc.host_project()).unwrap()
}

#[test]
fn exhaustive_grant_matrix_and_denied_operations_leave_project_unchanged() {
    for mask in 0..8 {
        let mut doc = session();
        let before = bytes(&doc);
        let read = mask & 1 != 0;
        let edit = mask & 2 != 0;
        let export = mask & 4 != 0;
        let grant = doc.grant(Permissions { read, edit, export }).unwrap();

        if read {
            assert_eq!(doc.inspect(&grant).unwrap().nodes.len(), 3);
        } else {
            assert_eq!(doc.inspect(&grant).unwrap_err(), Error::Forbidden);
        }
        if read && export {
            assert!(doc.export_snapshot(&grant, 0).is_ok());
        } else {
            assert_eq!(doc.export_snapshot(&grant, 0).unwrap_err(), Error::Forbidden);
        }

        for operation in [SET, DELETE, DISCONNECT, REPLACE] {
            let result = doc.preview(&grant, 0, operation, &|| false);
            if read && edit {
                let plan = result.unwrap();
                if operation == SET {
                    assert!(!plan.requires_approval());
                    doc.discard(&grant, plan).unwrap();
                } else {
                    assert!(plan.requires_approval());
                    assert_eq!(
                        doc.commit(&grant, plan, None, &|| false).unwrap_err(),
                        Error::ApprovalRequired
                    );
                }
            } else {
                assert_eq!(result.unwrap_err(), Error::Forbidden);
            }
            assert_eq!(bytes(&doc), before, "mask={mask}");
            assert_eq!(doc.revision(), 0);
        }
        assert!(!doc.host_undo().unwrap());
        assert!(!doc.host_redo().unwrap());
    }
}

#[test]
fn discarded_and_unapproved_destructive_previews_preserve_redo() {
    let mut doc = session();
    let grant = doc.grant(Permissions { read: true, edit: true, export: false }).unwrap();
    let original = bytes(&doc);
    let plan = doc.preview(&grant, 0, SET, &|| false).unwrap();
    assert!(doc.commit(&grant, plan, None, &|| false).unwrap().changed);
    let edited = bytes(&doc);
    assert_ne!(edited, original);
    assert!(doc.host_undo().unwrap());
    let rev = doc.revision();
    assert_eq!(bytes(&doc), original);

    for operation in [DELETE, DISCONNECT, REPLACE] {
        let plan = doc.preview(&grant, rev, operation, &|| false).unwrap();
        doc.discard(&grant, plan).unwrap();
        let plan = doc.preview(&grant, rev, operation, &|| false).unwrap();
        assert_eq!(
            doc.commit(&grant, plan, None, &|| false).unwrap_err(),
            Error::ApprovalRequired
        );
        assert_eq!(bytes(&doc), original);
        assert_eq!(doc.revision(), rev);
    }
    assert!(doc.host_redo().unwrap());
    assert_eq!(bytes(&doc), edited);
    assert!(!doc.host_redo().unwrap());
}
