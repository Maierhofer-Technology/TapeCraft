//! SNIA §9.2.13. Only the new subtree is emitted in a delta. Bundle
//! adjacent files on large imports to bound replay work independently of
//! the user's limit on consecutive Incremental Indexes.
use super::*;
use std::collections::BTreeSet;

pub(super) fn build(
    index: &mut Index,
    inputs: &Incoming,
    interval: usize,
    block: u64,
    bridge: Option<Index>,
    budget: &mut history::Budget,
) -> Result<(Vec<Vec<u8>>, usize)> {
    if interval == 0 {
        return Ok((Vec::new(), 0));
    }
    let group = inputs.files.len().div_ceil(32).max(1);
    let groups = inputs.files.len().div_ceil(group).max(1);
    let order: HashMap<_, _> = inputs
        .files
        .iter()
        .enumerate()
        .map(|(i, (_, e))| (e.path.as_str(), i / group))
        .collect();
    let mut result = Vec::new();
    let mut remaining = tapecraft_ltfs::MAX_INDEX_BYTES * 2;
    // Temporarily move the final tree out so cloning the header is cheap.
    let all = std::mem::take(&mut index.entries);
    let mut state = index.clone();
    let mut last_delta = None;
    let mut previous = index.previous;
    let mut generation = index.generation;
    let mut location = index.location;
    let mut checkpoint = |mut current: Index, full: &Index| -> Result<()> {
        current.location = location;
        current.previous = previous;
        current.previous_incremental = last_delta;
        current.generation = generation;
        let xml = write_index(&current)?;
        if current.incremental {
            // Reserve the complete logical state, including all omitted fields.
            let mut effective = full.clone();
            effective.generation = generation;
            effective.location = location;
            effective.previous = previous;
            effective.previous_incremental = last_delta;
            budget.charge(effective.entries.len(), write_index(&effective)?.len())?;
            last_delta = Some(location);
        } else {
            budget.charge(current.entries.len(), xml.len())?;
            previous = Some(location);
            last_delta = None;
        }
        remaining = remaining
            .checked_sub(xml.len())
            .ok_or("LTFS checkpoint history too large.")?;
        generation = generation.checked_add(1).ok_or("Generation exhausted.")?;
        location.block += 2 + (xml.len() as u64).div_ceil(block);
        result.push(xml);
        Ok(())
    };
    // A foreign IP may contain newer changes than the last DP Full.
    // First establish the actual base on DP, otherwise replay resurrects
    // removed files or loses renames that occurred only on IP.
    if let Some(mut full) = bridge {
        full.creator.clone_from(&index.creator);
        full.update_time.clone_from(&index.update_time);
        full.comment = None;
        checkpoint(full, &state)?;
    }
    state.comment = None;
    for batch in 0..groups {
        let mut delta = index.clone();
        delta.incremental = true;
        delta.policy = None;
        delta.allow_policy_update = None;
        delta.comment = None;
        let direct: BTreeSet<_> = inputs
            .files
            .iter()
            .skip(batch * group)
            .take(group)
            .map(|(_, e)| parent(&e.path))
            .collect();
        state.entries.clear();
        // Directories (including empty ones) and the existing parent's
        // new modification time are committed with the first group.
        let mut parents = BTreeSet::new();
        let mut highest = 0;
        for entry in &all {
            let at = order.get(entry.path.as_str()).copied();
            if at.is_some_and(|n| n > batch) {
                continue;
            }
            state.entries.push(entry.clone());
            highest = highest.max(entry.uid);
            if at == Some(batch)
                || (entry.directory && direct.contains(entry.path.as_str()))
                || (batch == 0
                    && entry.directory
                    && (entry.creation_time.is_empty() || entry.modify_time == index.update_time))
            {
                delta.entries.push(entry.clone());
                let mut path = entry.path.as_str();
                while !path.is_empty() {
                    path = parent(path);
                    if !parents.insert(path) {
                        break;
                    }
                }
            }
        }
        for entry in &delta.entries {
            parents.remove(entry.path.as_str());
        }
        for path in parents {
            delta.entries.push(Entry {
                path: path.into(),
                directory: true,
                delta: Some(Delta {
                    contents: true,
                    ..Delta::default()
                }),
                ..Entry::default()
            });
        }
        if index.highest_uid != 0 {
            delta.highest_uid = highest;
        }
        state.highest_uid = delta.highest_uid;
        checkpoint(delta, &state)?;
        if (batch + 1) % interval == 0 && batch + 1 < groups {
            checkpoint(state.clone(), &state)?;
        }
    }
    index.entries = all;
    index.location = location;
    index.generation = generation;
    index.previous = previous;
    index.previous_incremental = last_delta;
    Ok((result, groups))
}
