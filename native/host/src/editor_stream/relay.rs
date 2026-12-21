//! Carry editor stream operations over a signed owner-machine link.
use super::{Controller, METHODS, reply};
use crate::hub::Hub;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) fn allows(method: &str) -> bool {
    METHODS.contains(&method)
}

fn outbound<'a>(
    p: &'a Value,
    method: &str,
    client: u64,
    instance: &str,
) -> Result<(&'a str, Value), String> {
    let link = p["link"]
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains('~'))
        .ok_or("Select a linked machine")?;
    let mut args = p.as_object().ok_or("Missing stream parameters")?.clone();
    args.remove("link");
    if method == "editor.stream.start" {
        let project = p["project"]
            .as_str()
            .and_then(|id| id.split_once('~'))
            .filter(|(owner, id)| *owner == link && !id.is_empty() && !id.contains('~'))
            .map(|(_, id)| id)
            .ok_or("Select a project on the linked machine")?;
        args.insert("project".into(), json!(project));
    }
    Ok((
        link,
        json!({"client": client, "instance": instance, "args": args}),
    ))
}

pub(super) async fn forward(
    hub: &Arc<Hub>,
    client: u64,
    method: &str,
    p: &Value,
) -> Result<Value, String> {
    if !allows(method) {
        return Err("Unknown editor stream operation".into());
    }
    let instance = hub
        .editor_stream
        .instance
        .get_or_init(|| hex::encode(crate::net::pairing::urandom(16)));
    let (link, envelope) = outbound(p, method, client, instance)?;
    let (code, body) = hub.far_raw(link, method, &envelope).await;
    match code {
        200 => {
            let response: Value = serde_json::from_str(&body)
                .map_err(|_| "Invalid editor stream reply from the linked machine")?;
            if response["ok"].is_boolean() {
                Ok(response)
            } else {
                Err("Invalid editor stream reply from the linked machine".into())
            }
        }
        0 | 502 | 503 | 504 => Err("The linked machine is unavailable".into()),
        403 | 404 | 501 if method == "editor.stream.caps" => Ok(json!({"available": false})),
        _ => Err("The linked machine refused the editor stream".into()),
    }
}

/// The caller must already have authenticated this link as the owner's machine.
pub(crate) async fn serve(hub: &Arc<Hub>, link: &str, method: &str, p: &Value) -> Value {
    let instance = p["instance"]
        .as_str()
        .filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    let client = p["client"].as_u64().filter(|_| {
        allows(method)
            && p["args"].is_object()
            && p["args"].get("link").is_none()
            && (method != "editor.stream.start"
                || p["args"]["project"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty() && !id.contains('~')))
    });
    let result = match instance.zip(client) {
        Some((instance, client)) => {
            let controller = Controller::Peer {
                link: link.to_owned(),
                instance: instance.to_owned(),
                client,
            };
            hub.editor_stream
                .execute(hub, controller, method, &p["args"])
                .await
        }
        None => Err("Invalid editor stream request".into()),
    };
    reply(result, &Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sending_hub_binds_the_client_and_removes_the_project_qualifier() {
        let p = json!({
            "link": "machine", "project": "machine~project", "file": "board.kicad_pcb", "client": 9
        });
        let (link, envelope) = outbound(&p, "editor.stream.start", 42, "test").unwrap();
        assert_eq!(link, "machine");
        assert_eq!(envelope["client"], 42);
        assert_eq!(envelope["instance"], "test");
        assert_eq!(envelope["args"]["project"], "project");
        assert!(envelope["args"].get("link").is_none());
    }

    #[test]
    fn a_stream_cannot_be_routed_to_another_projects_link() {
        for project in [
            "",
            "machine~",
            "project",
            "other~project",
            "machine~other~project",
        ] {
            let p = json!({"link": "machine", "project": project});
            assert!(
                outbound(&p, "editor.stream.start", 1, "test").is_err(),
                "{project}"
            );
        }
        assert!(!allows("editor.kicad.open"));
        assert!(!allows("editor.stream.shell"));
    }
}
