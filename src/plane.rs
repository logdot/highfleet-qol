use std::{collections::HashMap, hash::Hash};

use highfleet::general::{CVec, EscadraString, TllContainer};
use serde::Serialize;

use crate::{
    config::{ConfigLoadout, ConfigPlane},
    structs::{loadout::GameLoadout, plane::Plane},
};

fn get_plane_tll_addr() -> u64 {
    if cfg!(feature = "1_151") {
        0x143942740
    } else if cfg!(feature = "1_163") {
        0x143a13c50
    } else {
        // Default to 1.163
        0x143a13c50
    }
}

fn get_loadout_tll_addr() -> u64 {
    if cfg!(feature = "1_151") {
        0x143944528
    } else if cfg!(feature = "1_163") {
        0x143a15a60
    } else {
        // Default to 1.163
        0x143a15a60
    }
}

pub fn get_planes() -> HashMap<EscadraString, ConfigPlane> {
    let loadout_tll_addr = get_plane_tll_addr();
    let tll_container_ptr = loadout_tll_addr as *const TllContainer<EscadraString, Plane>
        as *mut TllContainer<EscadraString, Plane>;

    unsafe {
        let tll_container = &mut *tll_container_ptr;

        tll_container
            .get_map()
            .into_iter()
            .map(|(k, v)| {
                let loadouts = v
                    .loadouts
                    .items()
                    .into_iter()
                    .map(|&ptr| ConfigLoadout::from(&*ptr))
                    .collect::<Vec<_>>();
                (k.clone(), ConfigPlane::from(loadouts))
            })
            .collect()
    }
}

pub unsafe fn patch_planes(planes: &HashMap<EscadraString, ConfigPlane>) {
    crate::plane_health::install_plane_health(
        planes
            .iter()
            .map(|(plane_name, plane)| (plane_name.get_string().to_owned(), plane.health))
            .collect(),
    );

    #[cfg(not(feature = "1_151"))]
    crate::plane_agility::install_plane_agility(
        planes
            .iter()
            .filter_map(|(plane_name, plane)| {
                plane
                    .agility
                    .map(|agility| (plane_name.get_string().to_owned(), agility))
            })
            .collect(),
    );
    #[cfg(feature = "1_151")]
    if planes.values().any(|plane| plane.agility.is_some()) {
        log::warn!("Aircraft agility is not available on 1.151, leaving it vanilla");
    }

    // Load all loadouts from config and keep the custom gun selection outside the game ABI.
    let mut new_loadouts = TllContainer::<EscadraString, GameLoadout>::new();
    let mut gun_ammo_by_oid = HashMap::<String, Option<String>>::new();

    for plane in planes.values() {
        for loadout in &plane.loadouts {
            let oid = loadout.oid.get_string().to_owned();
            let gun_ammo = loadout
                .gun_ammo
                .as_ref()
                .map(|ammo| ammo.get_string().to_owned());

            if let Some(previous) = gun_ammo_by_oid.insert(oid.clone(), gun_ammo.clone()) {
                if previous != gun_ammo {
                    log::warn!(
                        "Loadout '{oid}' has conflicting gun_ammo definitions; the last definition will be used"
                    );
                }
            }

            new_loadouts.insert(loadout.oid.clone(), GameLoadout::from(loadout));
        }
    }

    crate::plane_guns::install_loadout_guns(
        gun_ammo_by_oid
            .into_iter()
            .filter_map(|(oid, ammo)| ammo.map(|ammo| (oid, ammo)))
            .collect(),
    );

    // Load planes and set loadouts
    let mut new_planes = TllContainer::<EscadraString, Plane>::new();
    for (plane_name, plane_config) in planes.iter() {
        let mut plane = Plane {
            _padding: [0; 8],
            loadouts: CVec::empty(),
        };

        let new_loadout_map = new_loadouts.get_map();

        for loadout in &plane_config.loadouts {
            plane
                .loadouts
                .insert(*new_loadout_map.get(&loadout.oid).unwrap() as *const GameLoadout);
        }

        new_planes.insert(plane_name.clone(), plane);
    }

    // Transfer ownership of the headers without dropping the new containers.
    // Do not reclaim the previous game-owned trees through Rust's libc cleanup.
    // Write loadouts to game's loadout TLL
    let loadout_tll_ptr: *mut TllContainer<EscadraString, GameLoadout> =
        get_loadout_tll_addr() as *mut TllContainer<EscadraString, GameLoadout>;
    std::ptr::write(loadout_tll_ptr, new_loadouts);

    // Write planes to game's plane TLL
    let plane_tll_ptr: *mut TllContainer<EscadraString, Plane> =
        get_plane_tll_addr() as *mut TllContainer<EscadraString, Plane>;
    std::ptr::write(plane_tll_ptr, new_planes);

    read_tll(loadout_tll_ptr);
    read_tll(plane_tll_ptr);
}

unsafe fn read_tll<T: Eq + Hash + Serialize, U: Serialize>(tll_ptr: *mut TllContainer<T, U>) {
    let tll_container = &mut *tll_ptr;
    if tll_container.is_empty() {
        log::warn!("Loadout TLL container is empty.");
        return;
    }

    let sentinel_ptr = tll_container.sentinel();
    if sentinel_ptr.is_null() {
        log::warn!("Loadout TLL sentinel is null.");
        return;
    }

    let items = tll_container.get_map();
    let items_str = serde_json::to_string_pretty(&items).unwrap();
    log::info!("{}", items_str);
}
