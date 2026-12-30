use std::{collections::HashMap, time::Duration};

use anyhow::{Context as _, Result, anyhow};
use ashpd::{
    WindowIdentifier,
    desktop::{Response, file_chooser::SelectedFiles},
    zbus::{
        self, MatchRule, Message, MessageStream,
        fdo::{DBusProxy, NameOwnerChanged},
        message::{Flags, Type},
        zvariant::{Optional, OwnedObjectPath, Value},
    },
};
use futures::{
    Stream, StreamExt as _,
    future::{Either, select},
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
const STOPPED: &str = "The desktop service that shows it stopped before you chose. Try again.";

pub(super) async fn choose(
    method: &str,
    identifier: Option<WindowIdentifier>,
    title: &str,
    options: HashMap<&str, Value<'_>>,
) -> Result<Option<SelectedFiles>> {
    let bus = zbus::connection::Builder::session()?
        .method_timeout(Duration::from_secs(25))
        .build()
        .await?;
    choose_on(&bus, method, identifier, title, options).await
}

async fn choose_on(
    bus: &zbus::Connection,
    method: &str,
    identifier: Option<WindowIdentifier>,
    title: &str,
    mut options: HashMap<&str, Value<'_>>,
) -> Result<Option<SelectedFiles>> {
    let changes = DBusProxy::new(bus)
        .await?
        .receive_name_owner_changed_with_args(&[(0, PORTAL)])
        .await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(REQUEST)?
        .member("Response")?
        .path_namespace("/org/freedesktop/portal/desktop/request")?
        .build();
    let responses = MessageStream::for_match_rule(rule, bus, None).await?;
    options.insert("modal", true.into());
    options.insert(
        "handle_token",
        uuid::Uuid::new_v4().simple().to_string().into(),
    );
    let reply = bus
        .call_method(
            Some(PORTAL),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.FileChooser"),
            method,
            &(Optional::from(identifier.as_ref()), title, options),
        )
        .await
        .map_err(|error| super::platform::file_picker_problem(error.into()))?;
    let header = reply.header();
    let owner = header.sender().context(STOPPED)?;
    let path: OwnedObjectPath = reply.body().deserialize()?;
    let result = wait_for_choice(owner.as_str(), path.as_str(), responses, changes).await;
    if result.is_err() {
        let close = Message::method_call(path.as_str(), "Close")?
            .interface(REQUEST)?
            .destination(owner.as_str())?
            .with_flags(Flags::NoReplyExpected)?
            .build(&())?;
        let _ = bus.send(&close).await;
    }
    result
}

async fn wait_for_choice(
    owner: &str,
    path: &str,
    mut responses: impl Stream<Item = zbus::Result<Message>> + Unpin,
    mut changes: impl Stream<Item = NameOwnerChanged> + Unpin,
) -> Result<Option<SelectedFiles>> {
    let answer = async {
        while let Some(response) = responses.next().await {
            let response = response?;
            let header = response.header();
            if header
                .sender()
                .is_some_and(|sender| sender.as_str() == owner)
                && header.path().is_some_and(|handle| handle.as_str() == path)
            {
                return Ok(
                    match response.body().deserialize::<Response<SelectedFiles>>()? {
                        Response::Ok(files) => Some(files),
                        Response::Err(_) => None,
                    },
                );
            }
        }
        Err(anyhow!(STOPPED))
    };
    let stopped = async {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { break };
            if args
                .old_owner()
                .as_ref()
                .is_some_and(|old| old.as_str() == owner)
            {
                break;
            }
        }
    };
    match select(std::pin::pin!(answer), std::pin::pin!(stopped)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => Err(anyhow!(STOPPED)),
    }
}

#[cfg(test)]
mod tests;
