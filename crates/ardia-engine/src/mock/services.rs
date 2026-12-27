use super::{MockBrowserEngine, MockCall, MockProfile, Mutex};
use crate::error::{EngineError, EngineResult};
use crate::services::{ServiceArgs, ServiceName, parse_service_reply, wipe_value};
use crate::types::{EngineProfileId, EngineTabId};
use serde_json::{Value, json};
use std::path::Path;

impl MockProfile {
    pub(super) fn is_at(&self, path: &str) -> bool {
        Path::new(&self.info.path) == Path::new(path)
    }
}

impl MockBrowserEngine {
    pub(super) fn install_builtin_services(&self) {
        let dns = Mutex::new(json!({
            "mode": "automatic", "address": "", "managed": false,
            "providers": [{"name":"Example DNS","value":"https://resolver.example/dns-query"}]
        }));
        self.set_service_handler("ac_secure_dns", move |_, args| {
            let mut config = dns.lock();
            let address = args["address"].as_str().unwrap_or_default();
            let invalid = args["mode"] == "secure" && !address.starts_with("https://");
            if args["mode"].is_string() && !invalid {
                config["mode"] = args["mode"].clone();
                config["address"] = json!(address);
            }
            config["invalid"] = json!(invalid);
            Ok(config.clone())
        });
        let empty_folder = |title: &str| json!({ "id": title, "title": title, "children": [] });
        let tree = json!({ "bar": empty_folder("Bookmarks Bar"), "other": empty_folder("Other Bookmarks") });
        self.set_service_handler("ac_bookmarks_tree", move |_, _| Ok(tree.clone()));
        self.set_service_handler("ac_bookmarks_watch", |_, _| Ok(json!({ "ok": true })));
        self.set_service_handler("ac_history_query", |_, _| Ok(json!({ "entries": [] })));
        self.set_service_handler("ac_history_watch", |_, _| Ok(json!({ "ok": true })));
        self.set_service_handler("ac_downloads_list", |_, _| Ok(json!({ "downloads": [] })));
        self.set_service_handler("ac_extensions_list", |_, _| Ok(json!({ "extensions": [] })));
        self.set_service_handler("ac_search_engines_list", |_, _| {
            Ok(json!({ "engines": [] }))
        });
    }

    pub(super) fn run_service(
        &self,
        name: &str,
        profile_dir: &str,
        args_json: &str,
        secret: bool,
    ) -> EngineResult<Value> {
        let name = ServiceName::new(name)?;
        if !name.is_registered() {
            return Err(EngineError::MissingService(name.as_str().to_owned()));
        }
        if name.is_secret() && !secret {
            return Err(EngineError::bad_argument(format!(
                "{} carries secrets: use call_service_secret",
                name.as_str()
            )));
        }
        let args = ServiceArgs::json(args_json)?;
        let mut parsed: Value = serde_json::from_str(args.as_str())
            .map_err(|error| EngineError::bad_argument(error.to_string()))?;
        self.record(MockCall::Service {
            name: name.as_str().to_owned(),
            profile_dir: profile_dir.to_owned(),
            args: if secret {
                json!("<secret>")
            } else {
                parsed.clone()
            },
        });
        let handler = self.services.read().get(name.as_str()).cloned();
        let answer = match handler {
            Some(handler) => handler(profile_dir, &parsed)
                .and_then(|value| parse_service_reply(name.as_str(), Some(&value.to_string()))),
            None if name.as_str() == "ac_profile_data_delete" => self.delete_profile_data(&parsed),
            None if name.as_str() == "ac_extension_grants_get" => {
                Ok(self.extension_grants(profile_dir, &parsed))
            }
            None => Err(EngineError::MissingService(name.as_str().to_owned())),
        };
        if secret {
            wipe_value(&mut parsed);
        }
        answer
    }

    pub(super) fn answer_container_delete(
        &self,
        profile: EngineProfileId,
        container: &str,
    ) -> EngineResult<()> {
        let path = self.state.lock().profile(profile)?.info.path.clone();
        self.record(MockCall::ContainerDelete(profile, container.to_owned()));
        let handler = self.services.read().get("container_delete").cloned();
        handler.map_or(Ok(()), |handler| {
            handler(&path, &json!({ "container": container })).map(drop)
        })
    }

    fn extension_grants(&self, profile_dir: &str, args: &Value) -> Value {
        let state = self.state.lock();
        let entry = state.profiles.values().find(|p| {
            !p.info.off_the_record
                && !p.info.destroyed
                && (p.is_at(profile_dir) || p.info.name == profile_dir)
        });
        let ids = args["ids"].as_array().into_iter().flatten();
        let grants: Vec<Value> = ids
            .filter_map(Value::as_str)
            .filter(|id| entry.is_some_and(|entry| entry.extensions.contains_key(*id)))
            .map(|id| json!({ "id": id }))
            .collect();
        json!({ "grants": grants })
    }

    fn delete_profile_data(&self, args: &Value) -> EngineResult<Value> {
        let mut events = Vec::new();
        {
            let mut state = self.state.lock();
            let found = state
                .profiles
                .iter()
                .find(|(_, p)| {
                    args["folder"] == *p.info.name && !p.info.off_the_record && !p.info.destroyed
                })
                .map(|(id, _)| *id);
            if found.is_none() || found == state.default_profile {
                return Err(EngineError::bad_argument(
                    "this profile's data can't be deleted",
                ));
            }
            let tabs: Vec<EngineTabId> = state
                .tabs
                .iter()
                .filter(|(_, t)| !t.info.closed && t.info.profile == found)
                .map(|(id, _)| *id)
                .collect();
            for tab in tabs {
                state.remove_tab(tab, &mut events);
            }
            if let Some(entry) = found.and_then(|id| state.profiles.get_mut(&id)) {
                entry.info.destroyed = true;
            }
        }
        self.publish_all(events);
        Ok(json!({ "deleted": true }))
    }
}
