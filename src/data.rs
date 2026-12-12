//! Research data on storage parts (`RackPartItem.storedKb`, `RackBlockEntity.addData`, `GridNetwork.insertData`):
//! the KB a drive or tape holds is the `juicetersgrid:stored_kb` component on its stack, so a part pulled from a
//! rack takes its data with it. A network's data is what its racks' storage parts hold; writes fill the parent
//! rack first and drives before tapes, erases empty the last rack's last part first.

use mod_api::{Compound, HostTransaction, ItemStack, LevelRef, ServerHost, Tag};

use crate::content::{self, PartStats, PartType};
use crate::server_rack::{self, Racked, get, put};
use crate::{grid, util};

pub const STORED_KB: &str = "juicetersgrid:stored_kb";

/// The component, as a typed descriptor.
struct StoredKb;

impl mod_api::Component for StoredKb {
    type Value = i32;

    fn id(&self) -> &str {
        STORED_KB
    }

    fn decode(&self, value: &Tag) -> Option<i32> {
        match value {
            Tag::Int(n) => Some(*n),
            Tag::Long(n) => Some(*n as i32),
            _ => None,
        }
    }

    fn encode(&self, value: i32) -> Tag {
        Tag::Int(value)
    }
}

/// KB the stack says it holds (not capped at its capacity).
pub fn stored_on(stack: &ItemStack) -> i64 {
    stack.get(&StoredKb).unwrap_or(0).max(0) as i64
}

/// The stack holding `kb` (none: the component goes).
pub fn with_stored(mut stack: ItemStack, kb: i64) -> ItemStack {
    if kb <= 0 {
        stack.remove(&StoredKb);
    } else {
        let _ = stack.set(&StoredKb, kb.min(i32::MAX as i64) as i32);
    }
    stack
}

/// KB a part's saved stack (a module's part) holds.
fn stored_in_nbt(part: &Compound) -> i64 {
    match get(part, "components").and_then(|c| match c {
        Tag::Compound(c) => get(c, STORED_KB),
        _ => None,
    }) {
        Some(Tag::Int(n)) => (*n).max(0) as i64,
        Some(Tag::Long(n)) => (*n).max(0),
        _ => 0,
    }
}

fn set_stored_in_nbt(part: &mut Compound, kb: i64) {
    let mut components = match server_rack::take(part, "components") {
        Some(Tag::Compound(c)) => c,
        _ => Compound::new(),
    };
    server_rack::take(&mut components, STORED_KB);
    if kb > 0 {
        put(&mut components, STORED_KB, Tag::Int(kb.min(i32::MAX as i64) as i32));
    }
    if !components.is_empty() {
        put(part, "components", Tag::Compound(components));
    }
}

/// Holds data: a drive or a tape.
pub fn holds_data(stats: &PartStats) -> bool {
    matches!(stats.kind, PartType::Storage | PartType::Tape) && stats.storage_kb > 0
}

/// KB one storage part counts as holding: what it says, up to what it can.
fn counted(stats: &PartStats, stored: i64) -> i64 {
    if holds_data(stats) { stored.clamp(0, stats.storage_kb) } else { 0 }
}

/// A rack's research data and storage: (stored, capacity), from its parts.
pub fn totals<'a>(parts: impl Iterator<Item = (Option<PartStats>, i64)> + 'a) -> (i64, i64) {
    parts.fold((0, 0), |(s, c), (stats, stored)| match stats.filter(holds_data) {
        Some(p) => (s + counted(&p, stored), c + p.storage_kb),
        None => (s, c),
    })
}

/// A Terminal Cabinet's parts, with what each holds.
pub fn cabinet_parts(host: &dyn mod_api::Host, items: &[Option<ItemStack>]) -> Vec<(Option<PartStats>, i64)> {
    items
        .iter()
        .map(|s| match s {
            Some(s) => (content::part(&s.item().id(host)), stored_on(s)),
            None => (None, 0),
        })
        .collect()
}

/// A Server Rack's parts (every module's, bottom U first), with what each holds.
pub fn rack_parts(modules: &[Racked]) -> Vec<(Option<PartStats>, i64)> {
    modules
        .iter()
        .flat_map(|m| m.parts.iter().zip(m.stats()).map(|(nbt, stats)| (stats, nbt.as_ref().map_or(0, stored_in_nbt))))
        .collect()
}

// --- writing and erasing ---------------------------------------------------------------------------

/// One rack's storage, read to be changed and written back.
enum Rack {
    Cabinet { pos: [i32; 3], items: Vec<Option<ItemStack>>, changed: Vec<bool> },
    Server { pos: [i32; 3], modules: Vec<Racked>, changed: bool },
}

const CABINET_SLOTS: u32 = 8;

impl Rack {
    fn read(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Rack> {
        let block = level.block(&*host, pos)?.id(&*host);
        if block == format!("{}:{}", util::MOD, server_rack::BLOCK) {
            let (lower, nbt) = server_rack::rack_data(host, pos)?;
            return Some(Rack::Server { pos: lower, modules: server_rack::load_modules(&nbt), changed: false });
        }
        if block != format!("{}:{}", util::MOD, crate::rack::BLOCK) {
            return None;
        }
        let entity = host.block_entity(level, pos)?;
        let items: Vec<Option<ItemStack>> =
            (0..CABINET_SLOTS).map(|i| entity.item_slot(&*host, i).ok().flatten()).collect();
        Some(Rack::Cabinet { pos, changed: vec![false; items.len()], items })
    }

    /// Each storage part as (stats, stored), in slot order.
    fn slots(&self, host: &dyn mod_api::Host) -> Vec<(Option<PartStats>, i64)> {
        match self {
            Rack::Cabinet { items, .. } => cabinet_parts(host, items),
            Rack::Server { modules, .. } => rack_parts(modules),
        }
    }

    fn set(&mut self, index: usize, kb: i64) {
        match self {
            Rack::Cabinet { items, changed, .. } => {
                if let Some(stack) = items.get_mut(index).and_then(Option::take) {
                    items[index] = Some(with_stored(stack, kb));
                    changed[index] = true;
                }
            }
            Rack::Server { modules, changed, .. } => {
                let mut i = index;
                for m in modules.iter_mut() {
                    if i < m.parts.len() {
                        if let Some(part) = m.parts[i].as_mut() {
                            set_stored_in_nbt(part, kb);
                            *changed = true;
                        }
                        return;
                    }
                    i -= m.parts.len();
                }
            }
        }
    }

    fn write(self, host: &mut dyn ServerHost, level: LevelRef) {
        match self {
            Rack::Cabinet { pos, items, changed } => {
                let Some(entity) = host.block_entity(level, pos) else {
                    return;
                };
                let _: Result<(), ()> = host.transaction(|host, tx| {
                    for (i, stack) in items.into_iter().enumerate() {
                        if changed[i] {
                            entity.set_item_slot(host, tx, i as u32, stack).map_err(|_| ())?;
                        }
                    }
                    Ok(())
                });
            }
            Rack::Server { pos, modules, changed } => {
                if changed {
                    let mut c = Compound::new();
                    put(&mut c, server_rack::keys_modules(), server_rack::modules_tag(&modules));
                    server_rack::write_rack(host, pos, c);
                }
            }
        }
    }

    /// Writes up to `kb` onto its drives, or its tapes, first slot first. What fit.
    fn add(&mut self, host: &dyn mod_api::Host, kb: i64, tape: bool) -> i64 {
        let mut left = kb;
        for (i, (stats, stored)) in self.slots(host).into_iter().enumerate() {
            if left <= 0 {
                break;
            }
            let Some(p) = stats.filter(holds_data) else {
                continue;
            };
            if (p.kind == PartType::Tape) != tape {
                continue;
            }
            let here = counted(&p, stored);
            let fit = left.min(p.storage_kb - here);
            if fit > 0 {
                self.set(i, here + fit);
                left -= fit;
            }
        }
        kb - left
    }

    /// Erases up to `kb`, last slot first. What was erased.
    fn remove(&mut self, host: &dyn mod_api::Host, kb: i64) -> i64 {
        let mut left = kb;
        for (i, (stats, stored)) in self.slots(host).into_iter().enumerate().rev() {
            if left <= 0 {
                break;
            }
            let here = stats.map_or(0, |p| counted(&p, stored));
            if here <= 0 {
                continue;
            }
            let taken = left.min(here);
            self.set(i, here - taken);
            left -= taken;
        }
        kb - left
    }
}

/// The racks of the network `pos` is in, parent first, as the last tick found them.
fn network_racks(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<(LevelRef, Vec<[i32; 3]>)> {
    let level = util::level_now(host)?;
    let racks = grid::network_racks(level, pos).unwrap_or_else(|| vec![pos]);
    Some((level, racks))
}

/// The data and storage of the network `pos` is in: (stored, capacity) KB.
pub fn network_totals(host: &mut dyn ServerHost, pos: [i32; 3]) -> (i64, i64) {
    let Some((level, racks)) = network_racks(host, pos) else {
        return (0, 0);
    };
    let all: Vec<Rack> = racks.into_iter().filter_map(|p| Rack::read(host, level, p)).collect();
    all.iter().map(|r| totals(r.slots(&*host).into_iter())).fold((0, 0), |(s, c), (a, b)| (s + a, c + b))
}

/// Writes up to `kb` into the network's storage: the parent rack first, drives before tapes. What fit.
pub fn insert(host: &mut dyn ServerHost, pos: [i32; 3], kb: i64) -> i64 {
    let Some((level, racks)) = network_racks(host, pos) else {
        return 0;
    };
    let mut all: Vec<Rack> = racks.into_iter().filter_map(|p| Rack::read(host, level, p)).collect();
    let mut left = kb;
    for tape in [false, true] {
        for r in all.iter_mut() {
            if left <= 0 {
                break;
            }
            left -= r.add(&*host, left, tape);
        }
    }
    for r in all {
        r.write(host, level);
    }
    kb - left
}

/// Erases exactly `kb` from the network's storage, last rack first, if it holds that much (else nothing).
pub fn take(host: &mut dyn ServerHost, pos: [i32; 3], kb: i64) -> bool {
    if kb <= 0 {
        return true;
    }
    let Some((level, racks)) = network_racks(host, pos) else {
        return false;
    };
    let mut all: Vec<Rack> = racks.into_iter().filter_map(|p| Rack::read(host, level, p)).collect();
    let stored: i64 = all.iter().map(|r| totals(r.slots(&*host).into_iter()).0).sum();
    if stored < kb {
        return false;
    }
    let mut left = kb;
    for r in all.iter_mut().rev() {
        if left <= 0 {
            break;
        }
        left -= r.remove(&*host, left);
    }
    for r in all {
        r.write(host, level);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_parts_keep_their_data() {
        let mut part = server_rack::part_nbt("juicetersgrid:hard_drive");
        assert_eq!(stored_in_nbt(&part), 0);
        set_stored_in_nbt(&mut part, 48);
        assert_eq!(stored_in_nbt(&part), 48);
        set_stored_in_nbt(&mut part, 0);
        assert_eq!(stored_in_nbt(&part), 0);
        assert!(get(&part, "components").is_none());
    }

    #[test]
    fn only_drives_and_tapes_count() {
        let drive = content::part("juicetersgrid:hard_drive").unwrap();
        let cpu = content::part("juicetersgrid:cpu_8bit").unwrap();
        let (stored, cap) = totals([(Some(drive), drive.storage_kb + 50), (Some(cpu), 10), (None, 0)].into_iter());
        assert_eq!((stored, cap), (drive.storage_kb, drive.storage_kb));
    }
}
