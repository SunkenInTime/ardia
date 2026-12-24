use ardia_state::engines::second_engine_is_edge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub label: &'static str,
    pub detail: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitGroup {
    pub title: &'static str,
    pub limits: &'static [Limit],
    pub only_while_blocking: bool,
}

pub const PASSKEYS: Limit = Limit {
    label: "Passkeys",
    detail: "No passkeys or security keys",
};

const WEBKIT_LIMITS: [LimitGroup; 3] = [
    LimitGroup {
        title: "WebKit Pages",
        limits: &[
            Limit {
                label: "Picture in Picture",
                detail: "Videos only",
            },
            PASSKEYS,
            Limit {
                label: "Client Hints",
                detail: "Sites see Safari's browser details",
            },
            Limit {
                label: "Web MIDI and Casting",
                detail: "Not supported",
            },
            Limit {
                label: "Offline Data",
                detail: "Kept per engine, so some apps sign out",
            },
        ],
        only_while_blocking: false,
    },
    LimitGroup {
        title: "WebKit Extensions",
        limits: &[Limit {
            label: "Extensions",
            detail: "Not supported",
        }],
        only_while_blocking: false,
    },
    LimitGroup {
        title: "WebKit Ad Blocking",
        limits: &[Limit {
            label: "uBlock Filters",
            detail: "No stand-ins, removeparam, headers",
        }],
        only_while_blocking: true,
    },
];

const EDGE_LIMITS: [LimitGroup; 3] = [
    LimitGroup {
        title: "Edge Pages",
        limits: &[
            Limit {
                label: "Client Hints",
                detail: "Sites see Microsoft Edge's browser details",
            },
            Limit {
                label: "Casting",
                detail: "Not supported",
            },
            Limit {
                label: "Offline Data",
                detail: "Kept per engine, so some apps sign out",
            },
            Limit {
                label: "Autoplay Rules",
                detail: "Not applied",
            },
            Limit {
                label: "Blocked Cookies",
                detail: "The site opens in Chromium instead",
            },
        ],
        only_while_blocking: false,
    },
    LimitGroup {
        title: "Edge Extensions",
        limits: &[Limit {
            label: "Extensions",
            detail: "Not supported",
        }],
        only_while_blocking: false,
    },
    LimitGroup {
        title: "Edge Ad Blocking",
        limits: &[Limit {
            label: "Private Windows",
            detail: "Blocks known ad sites only",
        }],
        only_while_blocking: true,
    },
];

pub const ENGINE_LIMITS: [LimitGroup; 3] = if second_engine_is_edge() {
    EDGE_LIMITS
} else {
    WEBKIT_LIMITS
};

pub fn shown_limits(passkeys_work: bool, blocking_off: bool) -> Vec<(&'static str, Vec<Limit>)> {
    ENGINE_LIMITS
        .iter()
        .filter(|group| !(group.only_while_blocking && blocking_off))
        .map(|group| {
            let limits = group
                .limits
                .iter()
                .copied()
                .filter(|limit| !(passkeys_work && *limit == PASSKEYS))
                .collect();
            (group.title, limits)
        })
        .collect()
}
