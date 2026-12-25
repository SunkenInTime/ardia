#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Holder {
    Nobody,
    Ardia,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cause {
    KeysWanted,
    PointerCrossed { wants_keys: bool },
    FieldClosed,
    FocusLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Step {
    Leave,
    Take,
    GiveBack,
}

pub(crate) fn step(
    borrowed: bool,
    cause: Cause,
    holder: Holder,
    pointer_over: impl Fn() -> bool,
    manager_runs: impl Fn() -> bool,
) -> (bool, Step) {
    let gives_back = match cause {
        Cause::PointerCrossed { .. } => borrowed && holder == Holder::Ardia && !pointer_over(),
        Cause::FieldClosed => borrowed && holder == Holder::Ardia,
        Cause::KeysWanted | Cause::FocusLost => false,
    };
    let wants_keys = matches!(
        cause,
        Cause::KeysWanted | Cause::PointerCrossed { wants_keys: true }
    );
    if gives_back {
        (
            false,
            if manager_runs() {
                Step::Leave
            } else {
                Step::GiveBack
            },
        )
    } else if wants_keys && holder == Holder::Nobody && pointer_over() && !manager_runs() {
        (true, Step::Take)
    } else {
        (borrowed && holder == Holder::Ardia, Step::Leave)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct World {
        borrowed: bool,
        holder: Holder,
        pointer_over: bool,
        wants_keys: bool,
        manager: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Event {
        PointerEnters,
        PointerLeaves,
        FieldOpens,
        FieldCloses,
        PageOpens,
        PageClicked,
        PageHides,
        OtherTakes,
        OthersLetGo,
        OthersGiveArdia,
        ManagerStarts,
        ManagerEnds,
    }

    const EVENTS: [Event; 12] = [
        Event::PointerEnters,
        Event::PointerLeaves,
        Event::FieldOpens,
        Event::FieldCloses,
        Event::PageOpens,
        Event::PageClicked,
        Event::PageHides,
        Event::OtherTakes,
        Event::OthersLetGo,
        Event::OthersGiveArdia,
        Event::ManagerStarts,
        Event::ManagerEnds,
    ];

    fn react(world: World, cause: Cause) -> World {
        let (borrowed, step) = step(
            world.borrowed,
            cause,
            world.holder,
            || world.pointer_over,
            || world.manager,
        );
        let holder = match step {
            Step::Leave => world.holder,
            Step::Take => {
                assert_eq!(world.holder, Holder::Nobody, "takes what someone holds");
                assert!(world.pointer_over, "takes another app's keys: {world:?}");
                assert!(
                    !world.manager,
                    "takes keys from a window manager: {world:?}"
                );
                Holder::Ardia
            }
            Step::GiveBack => {
                assert_eq!(world.holder, Holder::Ardia, "gives away what others hold");
                assert!(world.borrowed, "gives away its own keys: {world:?}");
                assert!(!world.manager, "gives keys back under a manager: {world:?}");
                Holder::Nobody
            }
        };
        World {
            borrowed,
            holder,
            ..world
        }
    }

    fn after(world: World, event: Event) -> World {
        match event {
            Event::PointerEnters | Event::PointerLeaves => react(
                World {
                    pointer_over: event == Event::PointerEnters,
                    ..world
                },
                Cause::PointerCrossed {
                    wants_keys: world.wants_keys,
                },
            ),
            Event::FieldOpens | Event::PageOpens => {
                let opened = react(
                    World {
                        wants_keys: true,
                        ..world
                    },
                    Cause::KeysWanted,
                );
                let page_asks_itself = event == Event::PageOpens && world.manager;
                World {
                    holder: match opened.holder {
                        Holder::Nobody if page_asks_itself => Holder::Ardia,
                        holder => holder,
                    },
                    ..opened
                }
            }
            Event::PageClicked if world.pointer_over => {
                let clicked = react(world, Cause::KeysWanted);
                World {
                    wants_keys: world.wants_keys || clicked.holder == Holder::Ardia,
                    ..clicked
                }
            }
            Event::PageClicked => world,
            Event::FieldCloses => react(
                World {
                    wants_keys: false,
                    ..world
                },
                Cause::FieldClosed,
            ),
            Event::PageHides => World {
                wants_keys: false,
                ..world
            },
            Event::OtherTakes if world.holder == Holder::Ardia => react(
                World {
                    holder: Holder::Other,
                    ..world
                },
                Cause::FocusLost,
            ),
            Event::OtherTakes => World {
                holder: Holder::Other,
                ..world
            },
            Event::OthersLetGo if world.holder == Holder::Ardia => react(
                World {
                    holder: Holder::Nobody,
                    ..world
                },
                Cause::FocusLost,
            ),
            Event::OthersLetGo => World {
                holder: Holder::Nobody,
                ..world
            },
            Event::OthersGiveArdia => World {
                holder: Holder::Ardia,
                ..world
            },
            Event::ManagerStarts => World {
                manager: true,
                ..world
            },
            Event::ManagerEnds => World {
                manager: false,
                ..world
            },
        }
    }

    fn check(world: World, event: Event, next: World) {
        let told = format!("{world:?} {event:?} {next:?}");
        let others_act = matches!(
            event,
            Event::OtherTakes | Event::OthersLetGo | Event::OthersGiveArdia
        );
        assert!(
            !next.borrowed || next.holder == Holder::Ardia,
            "borrows keys it doesn't hold: {told}"
        );
        assert!(
            !next.borrowed || next.pointer_over,
            "borrowed keys stay behind the pointer: {told}"
        );
        if !others_act {
            assert!(
                next.holder == world.holder
                    || (world.holder != Holder::Other && !world.manager)
                    || (world.holder == Holder::Nobody && event == Event::PageOpens),
                "moves keys that others hold or give out: {told}"
            );
            assert!(
                world.holder != Holder::Ardia || world.borrowed || next.holder == Holder::Ardia,
                "gives away keys that others gave it: {told}"
            );
        }
        if event == Event::FieldCloses {
            assert!(!next.borrowed, "borrowed keys outlive the field: {told}");
        }
        let expects_keys = matches!(
            event,
            Event::PointerEnters | Event::FieldOpens | Event::PageOpens | Event::PageClicked
        ) && next.wants_keys;
        assert!(
            !(expects_keys && next.pointer_over && !next.manager) || next.holder != Holder::Nobody,
            "an open field or page has no keys: {told}"
        );
    }

    #[test]
    fn borrowed_keys_follow_the_pointer_in_every_order_of_events() {
        let mut open = vec![World {
            borrowed: false,
            holder: Holder::Nobody,
            pointer_over: false,
            wants_keys: false,
            manager: false,
        }];
        let mut seen: HashSet<World> = open.iter().copied().collect();
        while let Some(world) = open.pop() {
            for event in EVENTS {
                let next = after(world, event);
                check(world, event, next);
                if seen.insert(next) {
                    open.push(next);
                }
            }
        }
        let unborrowed = seen.iter().filter(|world| !world.borrowed).count();
        let borrowed = seen.len() - unborrowed;
        assert_eq!(
            (unborrowed, borrowed),
            (24, 4),
            "every state without a loan is reached, and a loan in each place it may exist"
        );
    }
}
