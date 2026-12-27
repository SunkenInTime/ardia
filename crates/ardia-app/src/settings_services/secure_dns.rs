use super::{AppCoordinator, CallReply, refused, shown_error};
use ardia_ui::settings::data::DnsRequest;
use futures::channel::oneshot;
use serde_json::json;

impl AppCoordinator {
    pub(super) fn secure_dns(&self, request: &DnsRequest) -> CallReply {
        let Some(engine) = self.engine() else {
            return refused("no engine");
        };
        let args = match request {
            DnsRequest::Read => json!({}),
            DnsRequest::Off => json!({"mode": "off"}),
            DnsRequest::Automatic => json!({"mode": "automatic"}),
            DnsRequest::Secure(address) => json!({"mode": "secure", "address": address.0}),
        };
        let services = ardia_engine::Services::new(engine.as_ref(), "");
        let pending = services.call_secret("ac_secure_dns", args);
        let (answer, reply) = oneshot::channel();
        self.spawn(async move {
            let result = pending
                .await
                .map(|v| v.expose().clone())
                .map_err(shown_error);
            let _ = answer.send(result);
        });
        reply
    }
}

#[test]
fn secure_dns_is_global_and_keeps_custom_addresses_out_of_call_logs() {
    use ardia_engine::mock::MockCall;
    use ardia_ui::settings::data::{Secret, SettingsCall};

    let (app, engine) = crate::coordinator::tests::plain_app();
    let call = |request| {
        let mut reply = app.run_settings_call(SettingsCall::SecureDns(request));
        app.poll_parked();
        reply.try_recv().unwrap().unwrap().unwrap()
    };
    let address = "https://dns.example/user-123";
    assert_eq!(call(DnsRequest::Read)["mode"], "automatic");
    call(DnsRequest::Secure(Secret(address.into())));
    assert_eq!(call(DnsRequest::Read)["address"], address);
    let invalid = call(DnsRequest::Secure(Secret("http://dns.example".into())));
    assert_eq!(invalid["invalid"], true);
    assert_eq!(invalid["address"], address);
    assert_eq!(call(DnsRequest::Off)["mode"], "off");
    assert_eq!(call(DnsRequest::Automatic)["address"], "");
    let mut count = 0;
    for entry in engine.take_calls() {
        if let MockCall::Service {
            name,
            profile_dir,
            args,
        } = entry
            && name == "ac_secure_dns"
        {
            assert!(profile_dir.is_empty());
            assert_eq!(args, "<secret>");
            count += 1;
        }
    }
    assert_eq!(count, 6);
}
