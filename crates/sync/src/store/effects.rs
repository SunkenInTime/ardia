use super::model::{Effect, Listed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectOutcome {
    Done,
    Later,
}

pub trait Outside: Send + Sync {
    fn quitting(&self) -> bool;
    fn run(&self, effect: &Effect, at_launch: bool) -> EffectOutcome;
}

pub fn listing_of(id: &str) -> &str {
    id.rsplit_once('.').map_or(id, |(listing, _)| listing)
}

pub fn survives_new_setup(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::ForgetKey { .. }
            | Effect::DeleteChain { .. }
            | Effect::ForgetRetired { .. }
            | Effect::ForgetDrive { .. }
    )
}

fn chain_left(
    listed: &[Listed],
    device: &str,
    skip: &dyn Fn(&str) -> bool,
    done: &[String],
) -> bool {
    listed.iter().any(|item| {
        matches!(&item.effect, Effect::DeleteChain { device: chain, .. } if chain == device)
            && !skip(&item.id)
            && !done.contains(&item.id)
    })
}

pub struct Ran {
    pub done: Vec<String>,
    pub ran: usize,
}

pub fn run_listed(
    listed: &[Listed],
    skip: &dyn Fn(&str) -> bool,
    suppressed: &dyn Fn(&Listed) -> bool,
    held: &dyn Fn(&str) -> bool,
    outside: &dyn Outside,
    at_launch: bool,
) -> Ran {
    let mut out = Ran {
        done: Vec::new(),
        ran: 0,
    };
    let mut blocked: Option<String> = None;
    for item in listed {
        if skip(&item.id) {
            continue;
        }
        let listing = listing_of(&item.id);
        if blocked.as_deref() == Some(listing) {
            continue;
        }
        if suppressed(item) {
            out.done.push(item.id.clone());
            continue;
        }
        if let Effect::ForgetKey { device } = &item.effect
            && (chain_left(listed, device, skip, &out.done) || held(device))
        {
            blocked = Some(listing.to_owned());
            continue;
        }
        out.ran += 1;
        match outside.run(&item.effect, at_launch) {
            EffectOutcome::Done => out.done.push(item.id.clone()),
            EffectOutcome::Later => blocked = Some(listing.to_owned()),
        }
    }
    out
}
