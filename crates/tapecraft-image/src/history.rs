//! LTFS §§4.1.4, 5.4 and 9.2. Validate physical ordering before following
//! any pointer. Never choose a head solely from a generation counter.
use super::*;
use std::collections::{BTreeMap, HashSet};

fn same_generation(a: &Index, b: &Index) -> bool {
    fn canonical(x: &Index) -> Index {
        let mut x = x.clone();
        x.location = Position::default();
        x.previous = None;
        x.previous_incremental = None;
        x.uuid.make_ascii_lowercase();
        x.entries.sort_by(|a, b| a.path.cmp(&b.path));
        for e in &mut x.entries {
            e.access_time.clear();
        }
        x
    }
    canonical(a) == canonical(b)
}

pub(super) fn overlay(mut base: Index, delta: &Index) -> Result<Index> {
    let mut tree: BTreeMap<_, _> = std::mem::take(&mut base.entries)
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let mut changes = delta.entries.iter().collect::<Vec<_>>();
    changes.sort_by_key(|e| &e.path);
    for e in changes {
        if let Some(old) = tree.get_mut(&e.path) {
            if !e.deleted && (e.uid == 0 || e.uid == old.uid) {
                old.apply_delta(e)?;
                continue;
            }
            if e.deleted && old.directory != e.directory {
                return Err("LTFS deletion type mismatch.".into());
            }
            if old.directory {
                let prefix = format!("{}/", e.path);
                while let Some((name, _)) = tree.range(prefix.clone()..).next() {
                    if !name.starts_with(&prefix) {
                        break;
                    }
                    tree.remove(&name.clone());
                }
            }
            tree.remove(&e.path);
        }
        if !e.deleted {
            if !e.is_complete() {
                return Err("Incomplete new entry in LTFS delta.".into());
            }
            let mut item = e.clone();
            item.delta = None;
            tree.insert(item.path.clone(), item);
        }
    }
    if !delta.extensions.is_empty() && base.extensions != delta.extensions {
        return Err("Cannot safely apply unknown incremental index extensions.".into());
    }
    base.entries = tree.into_values().collect();
    base.version.clone_from(&delta.version);
    base.generation = delta.generation;
    base.update_time.clone_from(&delta.update_time);
    base.volume_name.clone_from(&delta.volume_name);
    base.highest_uid = delta.highest_uid;
    base.locked = delta.locked;
    base.permanently_locked = delta.permanently_locked;
    base.creator.clone_from(&delta.creator);
    base.comment.clone_from(&delta.comment);
    base.location = delta.location;
    base.previous = delta.previous;
    base.previous_incremental = delta.previous_incremental;
    // Revalidate the combined tree, including UID uniqueness, parentage and
    // file lengths after applying the complete set of moves and deletions.
    write_index(&base)?;
    Ok(base)
}

/// Account for reconstructed trees as well as serialized XML. A small
/// delta can require retaining a very large independent generation.
#[derive(Clone, Copy)]
pub(super) struct Budget {
    pub constructs: usize,
    pub entries: usize,
    pub bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            constructs: 4096,
            entries: 500_000,
            bytes: 256 * 1024 * 1024,
        }
    }
}

impl Budget {
    pub fn charge(&mut self, entries: usize, bytes: usize) -> Result<()> {
        self.constructs = self
            .constructs
            .checked_sub(1)
            .ok_or("Too many LTFS index constructs.")?;
        self.entries = self
            .entries
            .checked_sub(entries)
            .ok_or("LTFS history has too many entries.")?;
        self.bytes = self
            .bytes
            .checked_sub(bytes)
            .ok_or("LTFS history exceeds the metadata limit.")?;
        Ok(())
    }
}

pub(crate) struct Volume {
    pub parts: [Partition; 2],
    pub consistent: bool,
    pub remaining: Budget,
    pub data_tip: u64,
    pub states: BTreeMap<u64, Index>,
    pub increments: BTreeMap<u64, usize>,
    pub id: String,
    pub root: PathBuf,
}

impl Volume {
    pub fn open(root: &Path) -> Result<Self> {
        let root = archive::canonical_directory(root)?;
        let mut parts = [
            Partition::open(&root.join(NAMES[0]))?,
            Partition::open(&root.join(NAMES[1]))?,
        ];
        let a = &parts[0].label;
        let mut b = parts[1].label.clone();
        if a.partition != a.index_partition || b.partition != b.data_partition {
            return Err("Wrong LTFS partition roles.".into());
        }
        b.partition = a.partition;
        if b.uuid.eq_ignore_ascii_case(&a.uuid) {
            b.uuid.clone_from(&a.uuid);
        }
        if *a != b || parts[0].vol1 != parts[1].vol1 {
            return Err("LTFS partition labels disagree.".into());
        }
        let id = String::from_utf8(parts[0].vol1[4..10].to_vec()).map_err(error)?;
        let [ip, dp] = &mut parts;
        let data = std::mem::take(&mut dp.indexes);
        let index = std::mem::take(&mut ip.indexes);
        if data.is_empty() || index.is_empty() || data.len() + index.len() > 4096 {
            return Err("Missing LTFS index pair or excessive history.".into());
        }
        let mut states = BTreeMap::<u64, Index>::new();
        let mut fulls = Vec::new();
        let mut increments = BTreeMap::new();
        let mut streak = 0;
        let mut last_delta = None;
        let mut remaining = Budget::default();
        let mut confirmed = None;
        let mut data_tip = 0;
        for (is_data, chain) in [(true, data), (false, index)] {
            let mut last_generation = 0;
            let mut last_version = None;
            for x in chain {
                check_index_version(&parts[0].label.version, last_version.as_deref(), &x.version)?;
                last_version = Some(x.version.clone());
                let n = x.generation;
                if n < last_generation || (!is_data && x.incremental) {
                    return Err(
                        "Reversed LTFS generations or incremental index on index partition.".into(),
                    );
                }
                last_generation = n;
                if is_data {
                    if x.previous != fulls.last().map(|&(_, p)| p)
                        || x.previous_incremental != last_delta
                    {
                        return Err("Broken LTFS data partition back pointer.".into());
                    }
                    if x.incremental {
                        streak += 1;
                        increments.insert(n, streak);
                        last_delta = Some(x.location);
                    } else {
                        streak = 0;
                        last_delta = None;
                        fulls.push((n, x.location));
                    }
                    data_tip = n;
                } else {
                    let end = fulls.partition_point(|&(g, _)| g <= n);
                    let latest = end.checked_sub(1).map(|k| fulls[k]);
                    let prior = fulls
                        .partition_point(|&(g, _)| g < n)
                        .checked_sub(1)
                        .map(|k| fulls[k].1);
                    if (x.previous != latest.map(|(_, p)| p) && x.previous != prior)
                        || x.previous_incremental.is_some()
                    {
                        return Err("Broken LTFS index partition back pointer.".into());
                    }
                    if x.previous.is_some() && x.previous == latest.map(|(_, p)| p) {
                        confirmed = Some(n);
                    }
                }
                // Keep the IP copy at the head. Its back pointer identifies
                // the last Full Index on the data partition.
                if let Some(same) = states.get(&n)
                    && !same_generation(same, &x)
                {
                    return Err("Conflicting copies of an LTFS generation.".into());
                }
                let composed = if x.incremental {
                    let base = states.last_key_value().ok_or("Missing LTFS delta base.")?.1;
                    overlay(base.clone(), &x)?
                } else {
                    x
                };
                remaining.charge(composed.entries.len(), write_index(&composed)?.len())?;
                for e in &composed.entries {
                    check_hashes(e)?;
                    for extent in &e.extents {
                        let p = partition(&mut parts, extent.start.partition)?;
                        let before = if composed.location.partition == p.label.partition {
                            composed.location.block
                        } else if !is_data {
                            // A cross-partition reference must not reach
                            // uncommitted payload past the confirmed DP tail.
                            composed.previous.map_or(0, |p| p.block)
                        } else {
                            p.count()
                        };
                        p.extent(extent, before, None)?;
                    }
                }
                states.insert(n, composed);
            }
        }
        if states.first_key_value().map(|(&n, _)| n) != Some(1) {
            return Err("Missing first LTFS generation.".into());
        }
        let confirmed = confirmed
            .ok_or("No confirmed LTFS generation pair. Preserve both partitions for recovery.")?;
        let head = states.last_key_value().unwrap().1;
        let consistent = parts.iter().all(|p| p.complete)
            && last_delta.is_none()
            && confirmed == head.generation
            && confirmed >= data_tip
            && head.previous == fulls.last().map(|&(_, p)| p)
            && head.location.partition == parts[0].label.partition;
        if !consistent {
            // Do not publish a data-only commit, even if it is newer.
            states.retain(|n, _| *n <= confirmed);
        }
        let mut prior: Option<&Index> = None;
        for current in states.values() {
            check_index_version(
                &parts[0].label.version,
                prior.map(|p| p.version.as_str()),
                &current.version,
            )?;
            if let Some(prev) = prior
                && ((prev.allow_policy_update == Some(false)
                    && (current.allow_policy_update != Some(false)
                        || current.policy != prev.policy))
                    || prev.permanently_locked
                    || (prev.locked
                        && (current.entries != prev.entries
                            || current.volume_name != prev.volume_name
                            || current.highest_uid != prev.highest_uid
                            || current.policy != prev.policy
                            || current.allow_policy_update != prev.allow_policy_update
                            || current.extensions != prev.extensions)))
            {
                return Err("Conflicting LTFS policy or permanent lock history.".into());
            }
            prior = Some(current);
        }
        Ok(Self {
            parts,
            consistent,
            remaining,
            data_tip,
            states,
            increments,
            id,
            root,
        })
    }

    pub fn head(&self) -> &Index {
        self.states.last_key_value().unwrap().1
    }
    pub fn selected(&self, generation: Option<u64>) -> Result<&Index> {
        match generation {
            None => Ok(self.head()),
            Some(n) => self
                .states
                .get(&n)
                .ok_or("No such confirmed LTFS generation.".into()),
        }
    }

    pub fn describe(&self, index: &Index) -> Result<Value> {
        let mut files = 0;
        let mut dirs = 0;
        let mut bytes = 0u64;
        let mut links = 0;
        let mut warnings = Vec::new();
        for e in &index.entries {
            if e.directory {
                dirs += usize::from(!e.path.is_empty());
            } else {
                if e.symlink.is_some() {
                    links += 1;
                }
                files += 1;
                bytes = bytes.checked_add(e.length).ok_or("LTFS length overflow.")?;
            }
        }
        if !self.consistent {
            warnings.push("Incomplete update. Only previously confirmed generations are shown. Preserve both partitions. Updates are disabled.");
        }
        if index.permanently_locked {
            warnings.push("Permanent LTFS advisory lock. This volume cannot be updated.");
        } else if index.locked {
            warnings.push(
                "LTFS advisory lock. Only a separate lock change can enable updates on a new copy.",
            );
        }
        if links > 0 {
            warnings.push("Links are metadata only. Restore regular files separately.");
        }
        if index.entries.iter().any(|e| e.open_for_write) {
            warnings.push("Some files were open for writing. Their contents may be incomplete.");
        }
        Ok(
            json!({"volume_id":self.id,"volume_name":index.volume_name,"volume_uuid":index.uuid,
            "version":index.version,"generation":index.generation,"creator":index.creator,
            "generations":self.states.keys().collect::<Vec<_>>(),"consistent":self.consistent,
            "file_count":files,"directory_count":dirs,"total_bytes":bytes,"link_count":links,
            "lock_state":if index.permanently_locked {"permlocked"} else if index.locked {"locked"} else {"unlocked"},
            "locked":index.locked,"block_bytes":self.parts[0].label.block_size,"compression":self.parts[0].label.compression,
            "index_partition":self.parts[0].label.partition,"data_partition":self.parts[1].label.partition,
            "warning":warnings.join(" "),"physical_io":false}),
        )
    }
}

pub(crate) fn partition(parts: &mut [Partition; 2], id: char) -> Result<&mut Partition> {
    parts
        .iter_mut()
        .find(|p| p.label.partition == id)
        .ok_or("Unknown LTFS extent partition.".into())
}

pub(crate) fn unique_paths(index: &Index) -> Result<()> {
    let mut names = HashSet::new();
    for e in &index.entries {
        if !names.insert(e.path.to_lowercase()) {
            return Err("Path collision on a case-insensitive filesystem.".into());
        }
    }
    Ok(())
}
