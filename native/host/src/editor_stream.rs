//! Single-controller GUI sessions. Linux displays are private to their editor and never listen on TCP.
use crate::{
    api::{Caller, Fut, RpcHandler},
    hub::Hub,
};
use serde_json::{json, Value};
use std::sync::Arc;

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod session;

pub(crate) mod relay;
mod video;

const METHODS: &[&str] = &[
    "editor.stream.caps",
    "editor.stream.video",
    "editor.stream.start",
    "editor.stream.frame",
    "editor.stream.input",
    "editor.stream.stop",
];

/// A client number is only meaningful in the hub that issued it.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) enum Controller {
    Local(u64),
    Peer {
        link: String,
        instance: String,
        client: u64,
    },
}

impl Controller {
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub(super) fn same_origin(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(_), Self::Local(_)) => true,
            (Self::Peer { link, .. }, Self::Peer { link: other, .. }) => link == other,
            _ => false,
        }
    }
}

#[derive(Default)]
pub(crate) struct EditorStream {
    instance: std::sync::OnceLock<String>,
    video: video::Streams,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    sessions: session::Sessions,
}

pub fn start(hub: &Arc<Hub>) {
    hub.register_rpc(hub.editor_stream.clone());
}

impl RpcHandler for EditorStream {
    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }

    fn call<'a>(
        &'a self,
        hub: &'a Arc<Hub>,
        who: &'a Caller,
        id: &'a Value,
        method: &'a str,
        p: &'a Value,
    ) -> Fut<'a, Vec<Value>> {
        Box::pin(async move {
            let result = if !p["link"].is_null() && p["link"] != "" {
                relay::forward(hub, who.client, method, p).await
            } else {
                self.execute(hub, Controller::Local(who.client), method, p)
                    .await
            };
            vec![reply(result, id)]
        })
    }
}

impl EditorStream {
    pub(super) async fn video_frame(
        &self,
        client: &Controller,
        token: &str,
        previous: Option<u64>,
    ) -> Result<Option<(u64, image::RgbImage)>, String> {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        return self.sessions.video_frame(client, token, previous).await;
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            let _ = (client, token, previous);
            Err("This hub cannot capture the editor".into())
        }
    }

    async fn execute(
        &self,
        hub: &Arc<Hub>,
        controller: Controller,
        method: &str,
        p: &Value,
    ) -> Result<Value, String> {
        if method == "editor.stream.video" {
            return self.video.signal(hub, controller, p).await;
        }
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        return self.sessions.call(hub, controller, method, p).await;
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            let _ = (hub, controller, p);
            if method == "editor.stream.caps" {
                Ok(json!({"available": false}))
            } else {
                Err("Editor streaming is unavailable on this hub".into())
            }
        }
    }
}

fn reply(result: Result<Value, String>, id: &Value) -> Value {
    let mut reply = match result {
        Ok(fields) => fields,
        Err(error) => json!({"ok": false, "error": error}),
    };
    reply["t"] = json!("reply");
    reply["id"] = id.clone();
    if reply["ok"].is_null() {
        reply["ok"] = json!(true);
    }
    reply
}
