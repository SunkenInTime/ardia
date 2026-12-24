use super::{Bin, Places, bin_lock, os};

pub fn settle_bin(places: &Places) {
    if let Some(_held) = bin_lock(places)
        && let Ok(bin) = Bin::open(places, false)
    {
        let names: Vec<String> = bin
            .links_into_store(places)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        os::settle_runners(&bin.path, &bin.store, &names);
    }
    tell_terminals(places);
}

fn tell_terminals(places: &Places) {
    let Some(tell) = os::TELL_TERMINALS.filter(|_| places.confined.is_none() && !cfg!(test)) else {
        return;
    };
    let linked = Bin::open(places, false).is_ok_and(|bin| !bin.links_into_store(places).is_empty());
    if linked || places.bin_dir.is_dir() {
        tell(&places.bin_dir, linked);
    }
}
